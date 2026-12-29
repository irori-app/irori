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
    /// Update whether in-game Guide interception is enabled. Only bumps
    /// `focus_changes` and wakes the reader when the enabled state actually
    /// changes, so unrelated settings writes never invalidate an in-flight
    /// Guide tap or dispatch.
    pub fn set_guide_in_game(&self, wanted: bool) {
        if self.guide_in_game.swap(wanted, Ordering::AcqRel) != wanted {
            self.focus_changes.fetch_add(1, Ordering::AcqRel);
            self.telemetry.wake_reader();
        }
    }

    /// Record an actual window-focus or running-game change, updating
    /// `guide_in_game` and advancing `focus_changes` exactly once.
    pub fn notify_focus_change(&self, wanted: bool) {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EchoAction {
    /// Synthetic down consumed; keep waiting for the matching release.
    ConsumedKeep,
    /// Synthetic pair completed; remove the echo tracker.
    ConsumedDone,
    /// Unrelated event or real release before synthetic down; pass through and keep.
    PassKeep,
    /// Tracker expired or superseded by a fresh real press; remove and pass through.
    PassDrop,
}

impl Echo {
    fn observe(&mut self, code: u16, down: bool, now: Instant) -> EchoAction {
        if now > self.until {
            return EchoAction::PassDrop;
        }
        if code != self.code {
            return EchoAction::PassKeep;
        }
        if self.down == down {
            if down {
                self.down = false;
                EchoAction::ConsumedKeep
            } else {
                EchoAction::ConsumedDone
            }
        } else if down {
            // A fresh real press arrived while only waiting for a synthetic
            // release that was already coalesced or lost. Clear the stale
            // echo so it cannot swallow this new press's release.
            EchoAction::PassDrop
        } else {
            EchoAction::PassKeep
        }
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

/// Coordinate closing a drained gesture with `router.begin_guide_close`.
/// Returns `true` only when the claim is closed and safe to remove/ungrab.
/// If a concurrent `acquire()` adopted the claim first (`begin_close` returns
/// `false`), clears `draining` and `deadline` so the adopted capture stays
/// alive and accepts the incoming Guide press normally.
fn try_close_drained(gesture: &mut Gesture, begin_close: impl FnOnce() -> bool) -> bool {
    if !gesture.draining || gesture.held != 0 {
        return false;
    }
    if begin_close() {
        true
    } else {
        gesture.draining = false;
        gesture.deadline = None;
        false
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
        if !self.shared.guide_enabled()
            || self.local_capture()
            || self.grabs.active.contains_key(&id)
        {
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
        // A draining capture whose buttons are all up has already finished;
        // gate removal on `begin_guide_close` so a concurrent `acquire()` that
        // adopted the claim keeps its grab intact.
        if down
            && button == PadButton::Guide
            && self.grabs.active.get_mut(&id).is_some_and(|c| {
                try_close_drained(&mut c.gesture, || {
                    c.reservation.router.begin_guide_close(&c.reservation.claim)
                })
            })
            && let Some(mut capture) = self.grabs.active.remove(&id)
        {
            Self::finish_guide_file(
                &mut self.grabs.echoes,
                id,
                &mut capture.file,
                Instant::now(),
                false,
            );
            return true;
        }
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
            pad.navigation = Default::default();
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
        match echo.observe(code.into_u32() as u16, down, Instant::now()) {
            EchoAction::ConsumedKeep => true,
            EchoAction::ConsumedDone => {
                self.grabs.echoes.remove(&id);
                true
            }
            EchoAction::PassKeep => false,
            EchoAction::PassDrop => {
                self.grabs.echoes.remove(&id);
                false
            }
        }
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
            let mut finished = capture
                .gesture
                .finished(now, adopted, cancelled, claim.pending());
            // If a release edge was lost or a trigger latch was reset while
            // draining, verify physical neutrality so the pad never stays
            // trapped in `draining` for the full `RELEASE_WAIT` (800ms).
            if !finished
                && capture.gesture.draining
                && capture.gesture.held != 0
                && matches!(capture.file.neutral(), Ok(true))
            {
                capture.gesture.held = 0;
                finished = true;
            }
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
        assert_eq!(echo.observe(0x137, true, now), EchoAction::PassKeep);
        assert_eq!(echo.observe(172, false, now), EchoAction::PassKeep);
        assert_eq!(echo.observe(172, true, now), EchoAction::ConsumedKeep);
        assert_eq!(echo.observe(0x130, false, now), EchoAction::PassKeep);
        assert_eq!(echo.observe(172, false, now), EchoAction::ConsumedDone);
        assert_eq!(
            echo.observe(172, true, now + Duration::from_secs(1)),
            EchoAction::PassDrop
        );
    }

    #[test]
    fn fresh_guide_press_clears_stale_echo_waiting_for_lost_synthetic_up() {
        let now = Instant::now();
        let mut echo = Echo {
            code: 172,
            down: true,
            until: now + RELEASE_WAIT,
        };
        // Synthetic down arrived, but synthetic up was coalesced/lost by kernel.
        assert_eq!(echo.observe(172, true, now), EchoAction::ConsumedKeep);
        // Next real Guide press arrives: must clear the stale echo so the real
        // release right after is never swallowed.
        assert_eq!(
            echo.observe(172, true, now + Duration::from_millis(120)),
            EchoAction::PassDrop
        );
    }

    #[test]
    fn noop_set_guide_in_game_preserves_focus_generation() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicU8;
        let shared = SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        );
        let f0 = shared.focus_changes.load(Ordering::Acquire);
        shared.set_guide_in_game(true);
        let f1 = shared.focus_changes.load(Ordering::Acquire);
        assert_eq!(f1, f0 + 1);
        // Repeating the same state (e.g. from an unrelated settings save) must
        // not bump `focus_changes` and invalidate an in-flight Guide tap.
        shared.set_guide_in_game(true);
        assert_eq!(shared.focus_changes.load(Ordering::Acquire), f1);
        // Genuine focus transition always advances the generation once.
        shared.notify_focus_change(true);
        assert_eq!(shared.focus_changes.load(Ordering::Acquire), f1 + 1);
        shared.set_guide_in_game(false);
        assert_eq!(shared.focus_changes.load(Ordering::Acquire), f1 + 2);
    }

    #[test]
    fn drained_guide_edge_gates_removal_on_begin_guide_close() {
        use crate::{InGameInputRouter, InputOwner};
        use std::path::Path;
        use std::sync::Arc;
        use std::sync::atomic::AtomicU8;

        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        ));
        shared.set_guide_in_game(true);
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let router = InGameInputRouter::new(shared.clone(), tx);
        let focus = shared.focus_changes.load(Ordering::Acquire);
        let now = Instant::now();

        // 1. Concurrently adopted claim: begin_guide_close returns false, so
        //    the capture must NOT be removed, draining/deadline clear, and the
        //    incoming Guide press is accepted on the adopted gesture.
        let adopted_res = router
            .grab_guide(Path::new("pad-adopted"), focus, || Ok(true))
            .unwrap()
            .unwrap();
        let mut gesture = Gesture {
            held: 0,
            deadline: Some(now + RELEASE_WAIT),
            draining: true,
        };
        let panel = router.acquire(InputOwner::OverlayDrawer);
        assert!(adopted_res.claim.adopted.load(Ordering::Acquire));
        assert!(
            !try_close_drained(&mut gesture, || {
                router.begin_guide_close(&adopted_res.claim)
            }),
            "adopted claim must not be removed/ungrabbed"
        );
        assert!(!gesture.draining);
        assert_eq!(gesture.deadline, None);
        assert!(!adopted_res.claim.closed.load(Ordering::Acquire));
        assert!(gesture.edge(PadButton::Guide, true));
        drop(panel);
        drop(adopted_res);

        // 2. Unadopted drained claim: begin_guide_close returns true and marks
        //    the claim closed so removal/ungrab is safe and no late acquire can
        //    adopt it.
        let free_res = router
            .grab_guide(Path::new("pad-free"), focus, || Ok(true))
            .unwrap()
            .unwrap();
        let mut draining = Gesture {
            held: 0,
            deadline: Some(now + RELEASE_WAIT),
            draining: true,
        };
        assert!(try_close_drained(&mut draining, || {
            router.begin_guide_close(&free_res.claim)
        }));
        assert!(free_res.claim.closed.load(Ordering::Acquire));
        let late_panel = router.acquire(InputOwner::OverlayDrawer);
        assert!(!free_res.claim.adopted.load(Ordering::Acquire));
        drop(late_panel);
        drop(free_res);
    }
}
