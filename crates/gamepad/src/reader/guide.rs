//! Linux Guide interception on the same gilrs queue, including its already
//! buffered events. All file operations and timeouts run on the reader thread.

use crate::telemetry::button_bit;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Instant, UNIX_EPOCH};

use gilrs::{Event, EventType, GamepadId, Gilrs, LinuxGamepadExt as _};

use super::{Chord, ControllerKind, GuideTap, Message, PadButton, Reader, SharedConfig};
use crate::grab::{RELEASE_WAIT, guide::GuideReservation, guide_file::GuideFile};

impl SharedConfig {
    /// Called on session/focus changes, including a change of the running game.
    pub fn set_guide_in_game(&self, wanted: bool) {
        self.guide_in_game.store(wanted, Ordering::Release);
        self.focus_changes.fetch_add(1, Ordering::AcqRel);
        self.telemetry.wake_reader();
    }

    pub(crate) fn guide_enabled(&self) -> bool {
        self.guide_in_game.load(Ordering::Acquire)
            && !self.disabled.load(Ordering::Acquire)
            && self.capturing.load(Ordering::Acquire) == crate::CAPTURE_NONE
    }
}

#[derive(Default)]
pub(super) struct GuideGrabs {
    active: HashMap<GamepadId, Capture>,
    echoes: HashMap<GamepadId, Echo>,
}

struct Echo {
    code: u16,
    down: bool,
    until: Instant,
}

impl Echo {
    fn consume(&mut self, code: u16, down: bool, now: Instant) -> bool {
        if code != self.code || self.down != down || now > self.until {
            return false;
        }
        self.down = !down;
        true
    }
}

struct Capture {
    file: GuideFile,
    reservation: GuideReservation,
    dropped: u64,
    gesture: Gesture,
}

struct Gesture {
    held: u32,
    deadline: Option<Instant>,
    draining: bool,
}

impl Gesture {
    fn pressed(now: Instant) -> Self {
        Self {
            held: button_bit(PadButton::Guide),
            deadline: Some(now + GuideTap::STALE),
            draining: false,
        }
    }

    fn edge(&mut self, button: PadButton, down: bool) -> bool {
        let bit = button_bit(button);
        let was_held = self.held & bit != 0;
        if down {
            self.held |= bit;
            !was_held && !self.draining
        } else {
            self.held &= !bit;
            was_held
        }
    }

    /// True when all private buttons are up or the bounded drain expired.
    fn finished(&mut self, now: Instant, adopted: bool, cancelled: bool, pending: bool) -> bool {
        if adopted && !cancelled {
            self.deadline = None;
            self.draining = false;
            return false;
        }
        if !self.draining {
            if !cancelled
                && (pending || self.held & button_bit(PadButton::Guide) != 0)
                && self.deadline.is_some_and(|d| now < d)
            {
                return false;
            }
            self.draining = true;
            self.deadline = Some(now + RELEASE_WAIT);
        }
        self.held == 0 || self.deadline.is_some_and(|d| now >= d)
    }
}

impl GuideGrabs {
    pub(super) fn forget(&mut self, id: GamepadId) {
        self.active.remove(&id);
        self.echoes.remove(&id);
    }

    pub(super) fn contains(&self, id: GamepadId) -> bool {
        self.active.contains_key(&id)
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.active
            .values()
            .filter_map(|c| c.gesture.deadline)
            .min()
    }
}

fn forget_direction<T: Eq>(
    held: &mut Vec<(T, super::Source, super::GamepadInput)>,
    repeat: &mut super::Repeater,
    id: T,
    now: Instant,
) {
    let active = held.last().is_some_and(|(source, ..)| *source == id);
    held.retain(|(source, ..)| *source != id);
    if active && repeat.held().is_some() {
        if let Some((_, _, direction)) = held.last() {
            // Keep a still-held direction on the other pad, without
            // synthesizing another press at the disconnect boundary.
            repeat.press(*direction, now);
        } else {
            repeat.reset();
        }
    }
}

impl Reader {
    pub(super) fn grab_guide(
        &mut self,
        id: GamepadId,
        (gilrs, code): (&Gilrs, gilrs::ev::Code),
        now: Instant,
    ) {
        if !self.shared.guide_enabled() || self.grabs.active.contains_key(&id) {
            return;
        }
        let raw = code.into_u32();
        if raw >> 16 != u32::from(crate::evdev::EV_KEY) {
            return;
        }
        let Some(pad) = gilrs.connected_gamepad(id) else {
            return;
        };
        let Some(router) =
            crate::input_router().filter(|r| std::sync::Arc::ptr_eq(r.shared(), &self.shared))
        else {
            return;
        };
        let path = pad.devpath();
        let prepared = GuideFile::prepare(&pad, raw as u16);
        let mut file = match prepared {
            Ok(Some(file)) => file,
            Ok(None) => {
                tracing::debug!(
                    ?path,
                    "Guide up or another public button held, partial isolation"
                );
                return;
            }
            Err(error) => {
                tracing::warn!(?path, %error, "Guide capture unavailable");
                return;
            }
        };
        let reservation = match router.grab_guide(path, self.focus_seen, || file.grab()) {
            Ok(Some(reservation)) => reservation,
            Ok(None) => {
                tracing::debug!(?path, latency = ?now.elapsed(), "unconfirmed Guide grab or public input at boundary, partial isolation");
                Self::finish_guide_file(&mut self.grabs.echoes, id, &mut file, now, false);
                return;
            }
            Err(error) => {
                if error.raw_os_error() == Some(libc::EBUSY) {
                    self.guide.forget(usize::from(id));
                }
                Self::finish_guide_file(&mut self.grabs.echoes, id, &mut file, now, false);
                tracing::warn!(?path, %error, "Guide grab failed, partial isolation");
                return;
            }
        };
        tracing::debug!(?path, latency = ?now.elapsed(), "Guide captured");
        let gesture = Gesture::pressed(now);
        self.grabs.active.insert(
            id,
            Capture {
                file,
                reservation,
                dropped: pad.dropped_reports(),
                gesture,
            },
        );
        self.settle_mirror(gilrs, now);
    }

    pub(super) fn guide_edge(&mut self, id: GamepadId, button: PadButton, down: bool) -> bool {
        self.grabs
            .active
            .get_mut(&id)
            .is_none_or(|c| c.gesture.edge(button, down))
    }

    pub(super) fn guide_chord(
        &mut self,
        id: GamepadId,
        kind: ControllerKind,
        chord: Chord,
        now: Instant,
    ) -> bool {
        if let Some(capture) = self.grabs.active.get_mut(&id) {
            capture.gesture.deadline = Some(now + GuideTap::STALE);
        }
        self.dispatch_guide(id, kind, Some(chord))
    }

    pub(super) fn dispatch_guide(
        &mut self,
        id: GamepadId,
        kind: ControllerKind,
        chord: Option<Chord>,
    ) -> bool {
        let capture = self.grabs.active.get(&id);
        if !self.shared.guide_enabled()
            || capture.is_some_and(|c| c.reservation.claim.adopted.load(Ordering::Acquire))
        {
            return false;
        }
        let dispatch = match (capture, chord) {
            (Some(c), None | Some(Chord::Osk)) => {
                let Some(dispatch) = c.reservation.dispatch() else {
                    return true;
                };
                Some(dispatch)
            }
            _ => None,
        };
        self.send_for(
            id,
            Message::InGameGuide {
                kind,
                chord,
                focus: self.focus_seen,
                dispatch,
            },
        );
        true
    }

    pub(super) fn cancel_device_input(&mut self, id: GamepadId) {
        let slot = usize::from(id);
        self.guide.forget(slot);
        // A closed Guide can have just queued its synthetic release.
        // Only a lost report or connection invalidates that echo.
        self.select_start.remove(&id);
        self.right_scroll.forget_device(slot);
        if self.hold.cancel_device(slot) {
            self.holding = None;
            self.send_hold(super::HoldEvent::Cancelled);
        }
        forget_direction(&mut self.held, &mut self.repeater, id, Instant::now());
        if let Some(pad) = self.devices.get_mut(&id) {
            pad.stick_x = Default::default();
            pad.stick_y = Default::default();
            pad.right_stick_x = 0.;
            pad.right_stick_y = 0.;
            pad.left_trigger = Default::default();
            pad.right_trigger = Default::default();
        }
    }

    pub(super) fn filter_guide_event(&mut self, ev: &Event, gilrs: &Gilrs) -> bool {
        let id = ev.id;
        if matches!(ev.event, EventType::Connected | EventType::Disconnected) {
            self.grabs.forget(id);
            self.cancel_device_input(id);
            self.sources.remove(&id);
            self.devices.remove(&id);
            return false;
        }
        if let Some(capture) = self.grabs.active.get_mut(&id)
            && let Some(pad) = gilrs.connected_gamepad(id)
            && capture.dropped != pad.dropped_reports()
        {
            capture.dropped = pad.dropped_reports();
            capture.gesture.held = 0;
            if !capture.reservation.claim.adopted.load(Ordering::Acquire) {
                capture
                    .reservation
                    .router
                    .begin_guide_close(&capture.reservation.claim);
            }
            self.cancel_device_input(id);
        }
        // gilrs marks state recovered after SYN_DROPPED with an epoch
        // timestamp. A recovered down isn't a new press or chord.
        if ev.time == UNIX_EPOCH {
            self.grabs.echoes.remove(&id);
            self.cancel_device_input(id);
            return true;
        }
        let Some(echo) = self.grabs.echoes.get_mut(&id) else {
            return false;
        };
        let (code, down) = match ev.event {
            // Triggers are consumed via ButtonChanged, including a
            // physical trigger calibrated to act as Guide.
            EventType::ButtonPressed(
                gilrs::Button::LeftTrigger2 | gilrs::Button::RightTrigger2,
                _,
            )
            | EventType::ButtonReleased(
                gilrs::Button::LeftTrigger2 | gilrs::Button::RightTrigger2,
                _,
            ) => return false,
            EventType::ButtonChanged(
                gilrs::Button::LeftTrigger2 | gilrs::Button::RightTrigger2,
                value,
                code,
            ) => (code, value > 0.),
            EventType::ButtonPressed(_, code) => (code, true),
            EventType::ButtonReleased(_, code) => (code, false),
            _ => return false,
        };
        if echo.consume(code.into_u32() as u16, down, Instant::now()) {
            if !down {
                self.grabs.echoes.remove(&id);
            }
            return true;
        }
        false
    }

    fn finish_guide_file(
        echoes: &mut HashMap<GamepadId, Echo>,
        id: GamepadId,
        file: &mut GuideFile,
        now: Instant,
        keep: bool,
    ) {
        if file.finish(keep) {
            echoes.insert(
                id,
                Echo {
                    code: file.code,
                    down: true,
                    until: now + RELEASE_WAIT,
                },
            );
        }
    }

    pub(super) fn settle_guides(&mut self, gilrs: &Gilrs, now: Instant) {
        self.grabs.active.retain(|&id, capture| {
            let claim = &capture.reservation.claim;
            let adopted = claim.adopted.load(Ordering::Acquire);
            let cancelled = claim.closed.load(Ordering::Acquire)
                || (!adopted && !claim.current(&self.shared))
                || (!adopted
                    && gilrs
                        .connected_gamepad(id)
                        .is_none_or(|pad| pad.dropped_reports() != capture.dropped));
            let finished = capture
                .gesture
                .finished(now, adopted, cancelled, claim.pending());
            if finished && !capture.reservation.router.begin_guide_close(claim) {
                capture.gesture.draining = false;
                capture.gesture.deadline = None;
                return true;
            }
            if capture.gesture.draining {
                self.guide.forget(usize::from(id));
            }
            // Return the public release promptly even when the new panel will
            // stay open indefinitely. A chord without a panel drains first.
            if finished
                || (adopted
                    && capture.file.owed()
                    && capture.gesture.held & button_bit(PadButton::Guide) == 0)
            {
                Self::finish_guide_file(
                    &mut self.grabs.echoes,
                    id,
                    &mut capture.file,
                    now,
                    !finished,
                );
                if finished {
                    return false;
                }
                match capture.file.resume() {
                    Ok(true) => {}
                    result => {
                        tracing::warn!(
                            ?result,
                            "public input or failed re-grab after Guide release, partial isolation"
                        );
                        Self::finish_guide_file(
                            &mut self.grabs.echoes,
                            id,
                            &mut capture.file,
                            now,
                            false,
                        );
                        return false;
                    }
                }
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Chords;
    use std::time::Duration;

    #[test]
    fn disconnect_repeats_only_the_direction_still_held_on_the_other_pad() {
        use super::super::Source;
        use crate::{
            GamepadInput::{Down, Up},
            Repeater,
        };
        let now = Instant::now();
        let delay = Duration::from_millis(300);
        let mut held = vec![(1, Source::DPad, Up), (2, Source::Stick, Down)];
        let mut repeat = Repeater::new(delay, delay);
        repeat.press(Down, now);
        forget_direction(&mut held, &mut repeat, 2, now);
        assert_eq!(repeat.poll(now), None);
        assert_eq!(repeat.poll(now + delay), Some(Up));
        forget_direction(&mut held, &mut repeat, 1, now);
        assert_eq!(repeat.deadline(), None);
    }

    #[test]
    fn one_screenshot_without_a_tap_and_drain_both_release_orders() {
        for first in [PadButton::Guide, PadButton::RightShoulder] {
            let now = Instant::now();
            let mut gesture = Gesture::pressed(now);
            let mut guide = GuideTap::default();
            let binding = Chords {
                screenshot: Some(PadButton::RightShoulder),
                ..Chords::default()
            };
            guide.press(9, now);
            assert!(!guide.chord(10, now), "no cross-controller chord");
            let rb = PadButton::RightShoulder;
            let mut actions = Vec::new();
            for _ in 0..2 {
                if gesture.edge(rb, true) && guide.chord(9, now) {
                    actions.push(Chord::of(rb, binding));
                }
            }
            assert_eq!(actions, [Some(Chord::Screenshot)]);
            assert!(gesture.edge(first, false));
            assert!(!gesture.finished(now, false, false, false));
            assert!(gesture.edge(if first == rb { PadButton::Guide } else { rb }, false));
            assert!(!guide.release(9, now));
            assert!(gesture.finished(now, false, false, false));
        }
    }

    #[test]
    fn pending_tap_transfers_to_overlay_or_cleans_up_after_failure() {
        let now = Instant::now();
        let mut tap = Gesture::pressed(now);
        tap.edge(PadButton::Guide, false);
        assert!(!tap.finished(now, false, false, true));
        assert!(!tap.finished(now, true, false, false));
        assert_eq!(tap.deadline, None, "no idle wakeup while panel owns it");
        tap.edge(PadButton::South, true);
        assert!(!tap.finished(now, true, true, false));
        assert!(!tap.edge(PadButton::South, true), "no duplicate close");
        tap.edge(PadButton::South, false);
        assert!(tap.finished(now, true, true, false));
        let mut failed = Gesture::pressed(now);
        failed.edge(PadButton::Guide, false);
        assert!(failed.finished(now, false, false, false));
    }

    #[test]
    fn focus_loss_and_lost_guide_release_have_bounded_deadlines() {
        let now = Instant::now();
        for (cancel, when) in [(true, now), (false, now + GuideTap::STALE)] {
            let mut hold = Gesture::pressed(now);
            assert_eq!(hold.deadline, Some(now + GuideTap::STALE));
            assert!(!hold.finished(when, false, cancel, false));
            assert!(hold.draining);
            assert_eq!(hold.deadline, Some(when + RELEASE_WAIT));
            assert!(!hold.edge(PadButton::RightShoulder, true));
            assert!(hold.finished(when + RELEASE_WAIT, false, cancel, false));
        }
    }

    #[test]
    fn consume_only_the_synthetic_guide_pair() {
        let now = Instant::now();
        let mut echo = Echo {
            code: 172,
            down: true,
            until: now + RELEASE_WAIT,
        };
        assert!(!echo.consume(0x137, true, now));
        assert!(!echo.consume(172, false, now));
        assert!(echo.consume(172, true, now));
        assert!(!echo.consume(0x130, false, now));
        assert!(echo.consume(172, false, now));
        assert!(!echo.consume(172, true, now + Duration::from_secs(1)));
    }
}
