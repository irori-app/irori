//! Linux in-game input on the reader's existing evdev queue. The router
//! changes the request and wakes gilrs. Only this thread touches the files.

use super::{Button, GamepadId, Gilrs, GrabDevice, HashMap, Message, PadButton, Reader, probe};
use crate::grab::{
    RELEASE_WAIT,
    guide_file::{GuideFile, Node},
};
use gilrs::LinuxGamepadExt as _;
use std::io;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Instant, SystemTime};

const LOCAL: u64 = 1;
const OVERLAY: u64 = 2;

#[derive(Default)]
pub(crate) struct Request(Arc<AtomicU64>);

impl Request {
    fn set(&self, flag: u64, on: bool) {
        // First acquire / final release only. Drawer <-> OSK transfers
        // keep the generation, including when every pad has disconnected.
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                let next = if on { old | flag } else { old & !flag };
                (next != old).then_some(next.wrapping_add(4))
            })
            .ok();
    }

    pub(crate) fn set_local(&self, on: bool) {
        self.set(LOCAL, on);
    }

    pub(crate) fn set_overlay(&self, on: bool) {
        self.set(OVERLAY, on);
    }

    pub(crate) fn change_owner(&self) {
        self.0.fetch_add(4, Ordering::AcqRel);
    }

    pub(crate) fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub(crate) fn guard(&self, source: Weak<()>, epoch: u64, message: Message) -> Message {
        Message::Routed(Routed {
            source,
            session: self.0.clone(),
            epoch,
            message: Box::new(message),
        })
    }
}

pub struct Routed {
    source: Weak<()>,
    session: Arc<AtomicU64>,
    epoch: u64,
    message: Box<Message>,
}

impl Routed {
    /// The UI can lag behind a disconnect or the end of an overlay.
    pub fn current(self) -> Option<Message> {
        (self.source.upgrade().is_some() && self.epoch == self.session.load(Ordering::Acquire))
            .then_some(*self.message)
    }
}

#[derive(Default)]
pub(super) struct Pad {
    // This strong reference lives only for this gilrs connection. Neither a
    // slot, a USB identity nor a recycled event path can revive old actions.
    pub token: Arc<()>,
    pub node: Option<Node>,
    external: Arc<std::sync::atomic::AtomicBool>,
    retry: Arc<std::sync::atomic::AtomicBool>,
    hold: Hold<GuideFile>,
    through: Option<Cutoff>,
    dirty: bool,
}

/// Ignore the already-queued part of an evdev report across a handoff.
/// The monotonic limit prevents a clock correction from silencing a pad.
pub(crate) struct Cutoff {
    through: SystemTime,
    until: Instant,
}

impl Cutoff {
    pub(crate) fn now() -> Self {
        Self {
            through: SystemTime::now(),
            until: Instant::now() + RELEASE_WAIT,
        }
    }

    pub(crate) fn queued(&self, time: SystemTime) -> bool {
        time <= self.through && Instant::now() < self.until
    }
}

#[derive(Default)]
enum Hold<F> {
    #[default]
    Free,
    Waiting(Option<F>),
    Held(F),
    Draining(F, Instant),
    Partial,
}

impl<F> Hold<F> {
    fn deadline(&self) -> Option<Instant> {
        match self {
            Self::Draining(_, until) => Some(*until),
            _ => None,
        }
    }

    fn blocks(&self) -> bool {
        matches!(self, Self::Waiting(_) | Self::Draining(..))
    }

    fn clear_ungrabbed_wait(&mut self) -> bool {
        if matches!(self, Self::Waiting(_)) {
            *self = Self::Free;
            true
        } else {
            false
        }
    }

    fn release(&mut self, now: Instant, neutral: impl FnOnce(&F) -> io::Result<bool>) {
        let (file, until) = match std::mem::take(self) {
            Self::Held(file) | Self::Waiting(Some(file)) => (file, now + RELEASE_WAIT),
            Self::Draining(file, until) => (file, until),
            _ => return,
        };
        if now < until && matches!(neutral(&file), Ok(false)) {
            *self = Self::Draining(file, until);
        }
    }

    fn arm(
        &mut self,
        local: bool,
        open: impl FnOnce() -> io::Result<F>,
        neutral: impl FnOnce(&mut F) -> io::Result<bool>,
        grab: impl FnOnce(&mut F) -> io::Result<bool>,
    ) -> io::Result<()> {
        // Keep public releases public. A pad that comes back with A,
        // Guide, a hat or a stick held cannot drive the panel yet.
        // If observation fails we have no proof of neutral. Stay gated
        // until the next possible release, even on permission loss.
        let mut file = match std::mem::replace(self, Self::Waiting(None)) {
            Self::Draining(file, _) | Self::Held(file) | Self::Waiting(Some(file)) => file,
            _ => open()?,
        };
        if !neutral(&mut file)? {
            *self = Self::Waiting(Some(file));
        } else if !local {
            *self = Self::Free;
        } else {
            *self = Self::Partial;
            *self = if grab(&mut file)? {
                Self::Held(file)
            } else {
                // A public edge raced the neutral snapshot.
                Self::Waiting(None)
            };
        }
        Ok(())
    }
}

pub(super) fn dropped_hat_center(axis: gilrs::Axis, value: f32) -> bool {
    matches!(axis, gilrs::Axis::DPadX | gilrs::Axis::DPadY) && value == 0.0
}

fn may_be_neutral(event: gilrs::EventType) -> bool {
    use gilrs::EventType::*;
    matches!(
        event,
        ButtonReleased(..)
            | AxisChanged(_, -0.25..=0.25, _)
            | AxisChanged(gilrs::Axis::LeftZ | gilrs::Axis::RightZ, ..=-0.5, _)
            | ButtonChanged(_, ..=0.25, _)
    )
}

impl Pad {
    fn blocks(&self, time: SystemTime) -> bool {
        self.hold.blocks()
            || self.external.load(Ordering::Acquire)
            || self.through.as_ref().is_some_and(|cut| cut.queued(time))
    }
}

impl Reader {
    pub(super) fn local_capture(&self) -> bool {
        self.capture_seen & LOCAL != 0
    }

    pub(super) fn capture_deadline(&self) -> Option<Instant> {
        self.sources
            .values()
            .filter_map(|s| s.hold.deadline())
            .min()
    }

    pub(super) fn settle_capture(&mut self, gilrs: &Gilrs, now: Instant) {
        let epoch = self.shared.capture.current();
        let changed = self.capture_seen != epoch;
        self.capture_seen = epoch;
        let local = epoch & LOCAL != 0;
        let mut publish = false;
        for (id, pad) in gilrs.gamepads() {
            if self.devices.get(&id).is_none_or(|d| d.ignored) {
                self.sources.remove(&id);
                continue;
            }
            let new = !self.sources.contains_key(&id);
            let adopted = self.grabs.contains(id);
            if changed && (!adopted || !local) {
                self.cancel_device_input(id);
            }
            let source = self.sources.entry(id).or_insert_with(|| Pad {
                node: pad.event_fd().and_then(|fd| Node::of(fd).ok()),
                ..Default::default()
            });
            if adopted {
                continue;
            }
            let request = source.retry.swap(false, Ordering::AcqRel);
            let dirty = std::mem::take(&mut source.dirty);
            let draining = matches!(source.hold, Hold::Held(_) | Hold::Draining(..))
                || matches!(&source.hold, Hold::Waiting(Some(file)) if file.grabbed());
            if !local && draining {
                if changed || dirty || source.hold.deadline().is_some_and(|d| now >= d) {
                    let blocked = source.hold.blocks();
                    source.hold.release(now, GuideFile::neutral);
                    publish |= blocked && !source.hold.blocks();
                    source.through = Some(Cutoff::now());
                }
                continue;
            }
            let retry = matches!(source.hold, Hold::Waiting(_));
            // If no overlay or virtual pad is waiting on this controller and we
            // do not hold an EVIOCGRAB (grabbed waits were handled in `draining`
            // above), stop blocking immediately so in-game Guide presses work
            // even while the player is holding a stick or button.
            if retry && !local && epoch & OVERLAY == 0 && !self.shared.uinput.watching() {
                if source.hold.clear_ungrabbed_wait() {
                    publish = true;
                }
                continue;
            }
            let attaching = new && (epoch & OVERLAY != 0 || self.shared.uinput.watching());
            let acquire = local && (changed || matches!(source.hold, Hold::Free));
            if !(acquire || attaching || request || (retry && (dirty || changed))) {
                continue;
            }
            let result = source.hold.arm(
                local,
                || GuideFile::observe(&pad),
                |file| {
                    if !file.neutral()? {
                        return Ok(false);
                    }
                    if retry && !file.grabbed() {
                        // Its old observer may have queued deflected axes.
                        // Start the public boundary at this neutral snapshot.
                        *file = GuideFile::observe(&pad)?;
                        return file.neutral();
                    }
                    Ok(true)
                },
                GuideFile::resume,
            );
            if let Err(error) = result {
                tracing::warn!(path = ?pad.devpath(), %error, "controller capture unavailable, partial isolation");
            }
            if self.shared.capture.current() != epoch {
                // The session ended while opening or grabbing the file.
                source.hold = Hold::Free;
            }
            // gilrs may already have buffered the entire press and release.
            source.through = Some(Cutoff::now());
            publish |= request || (retry && !source.hold.blocks());
        }
        if publish {
            self.publish_paths(gilrs);
        }
    }

    pub(super) fn filter_capture(&mut self, ev: &gilrs::Event, gilrs: &Gilrs) -> bool {
        if self.shared.capture.current() != self.capture_seen {
            self.settle_capture(gilrs, Instant::now());
        }
        self.sources.get_mut(&ev.id).is_some_and(|source| {
            if source.hold.blocks() && may_be_neutral(ev.event) {
                source.dirty = true;
            }
            source.blocks(ev.time)
        })
    }

    pub(super) fn route(&self, id: GamepadId, message: Message) -> Message {
        if let Some(source) = self.sources.get(&id) {
            self.shared
                .capture
                .guard(Arc::downgrade(&source.token), self.capture_seen, message)
        } else {
            message
        }
    }
}

impl Reader {
    /// Keep the public device list and publish only rearmed sources
    /// to the uinput owner, with SDL mapping and calibration intact.
    pub(super) fn publish_paths(&self, gilrs: &Gilrs) {
        let mut paths = Vec::new();
        let mut targets = Vec::new();
        for (id, pad) in gilrs.gamepads() {
            let Some(device) = self.devices.get(&id).filter(|d| !d.ignored) else {
                continue;
            };
            let mut key_map = HashMap::new();
            let mut raw_key_map = HashMap::new();
            for (gilrs_btn, pad_btn) in [
                (Button::South, PadButton::South),
                (Button::East, PadButton::East),
                (Button::North, PadButton::North),
                (Button::West, PadButton::West),
                (Button::LeftTrigger, PadButton::LeftShoulder),
                (Button::RightTrigger, PadButton::RightShoulder),
                (Button::LeftTrigger2, PadButton::LeftTrigger),
                (Button::RightTrigger2, PadButton::RightTrigger),
                (Button::LeftThumb, PadButton::LeftStickClick),
                (Button::RightThumb, PadButton::RightStickClick),
                (Button::Select, PadButton::Select),
                (Button::Start, PadButton::Start),
                (Button::Mode, PadButton::Guide),
                (Button::DPadUp, PadButton::DPadUp),
                (Button::DPadDown, PadButton::DPadDown),
                (Button::DPadLeft, PadButton::DPadLeft),
                (Button::DPadRight, PadButton::DPadRight),
            ] {
                if let Some(code) = pad.button_code(gilrs_btn) {
                    let raw = code.into_u32();
                    let ev_type = (raw >> 16) as u16;
                    let ev_code = (raw & 0xffff) as u16;
                    if ev_type == crate::evdev::EV_KEY && ev_code != 0 {
                        let fixed = probe::face_fix(pad_btn, device.swap_north_west);
                        raw_key_map.insert(ev_code, fixed);
                        let physical = crate::bindings::translate_physical(fixed, &device.identity);
                        key_map.insert(ev_code, physical);
                    }
                }
            }
            let device = GrabDevice {
                path: pad.devpath().to_path_buf(),
                kind: device.kind,
                profile_key: device.identity.profile_key(),
                key_map,
                raw_key_map,
            };
            if let Some(source) = self.sources.get(&id)
                && !source.hold.blocks()
                && let Some(node) = source.node
            {
                targets.push(crate::uinput_linux::Target {
                    node,
                    token: Arc::downgrade(&source.token),
                    external: source.external.clone(),
                    retry: source.retry.clone(),
                    triggers: GuideFile::triggers(&pad),
                    id: usize::from(id),
                    device: device.clone(),
                });
            }
            paths.push(device);
        }
        *self.shared.devices.lock() = paths;
        self.shared.uinput.publish(targets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Chords, GamepadInput, InGameInputRouter, InputOwner, SharedConfig};
    use std::sync::atomic::AtomicU8;
    use std::time::Duration;

    fn current(message: Message) -> Option<Message> {
        let Message::Routed(routed) = message else {
            panic!("missing connection guard")
        };
        routed.current()
    }

    #[test]
    fn queued_actions_expire_on_replacement_or_final_release_but_not_osk_transfer() {
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        ));
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let router = InGameInputRouter::new(shared.clone(), tx);
        let mut lease = router.acquire(InputOwner::OverlayDrawer);
        let generation = shared.capture.current();
        let first = Pad::default();
        let second = Pad::default();
        let queue = |pad: &Pad, action| {
            shared
                .capture
                .guard(Arc::downgrade(&pad.token), generation, action)
        };
        let confirm = queue(
            &first,
            Message::Input {
                input: GamepadInput::Confirm,
                kind: Default::default(),
            },
        );
        let guide = queue(
            &first,
            Message::Input {
                input: GamepadInput::Guide,
                kind: Default::default(),
            },
        );
        let other = queue(&second, Message::BackStart);
        drop(first);
        let replacement = Pad::default();
        lease.transfer_to(InputOwner::LiveOsk);
        assert!(current(confirm).is_none());
        assert!(current(guide).is_none());
        assert!(matches!(current(other), Some(Message::BackStart)));
        let old = queue(&replacement, Message::BackStart);
        drop(lease);
        let _new = router.acquire(InputOwner::OverlayDrawer);
        assert!(
            current(old).is_none(),
            "old shortcut must not reopen the drawer"
        );
        assert_ne!(shared.capture.current(), generation);
    }

    #[test]
    fn held_reconnect_waits_for_whole_pad_then_only_fresh_input() {
        let mut hold = Hold::Free;
        for down in [
            [true, true, true],
            [false, true, true],
            [false, false, true],
        ] {
            hold.arm(
                true,
                || Ok(()),
                |_| Ok(!down.contains(&true)),
                |_| panic!("stole a public release"),
            )
            .unwrap();
            assert!(hold.blocks());
            assert_eq!(hold.deadline(), None, "wait for an event, never poll");
        }
        hold.arm(true, || Ok(()), |_| Ok(true), |_| Ok(true))
            .unwrap();
        assert!(matches!(hold, Hold::Held(())));
        let pad = Pad {
            through: Some(Cutoff::now()),
            ..Pad::default()
        };
        let boundary = pad.through.as_ref().unwrap().through;
        assert!(pad.blocks(boundary - Duration::from_millis(1)));
        assert!(pad.blocks(boundary));
        assert!(!pad.blocks(boundary + Duration::from_millis(1)));
        pad.external.store(true, Ordering::Release);
        assert!(
            pad.blocks(boundary + Duration::from_secs(1)),
            "uinput is the sole source"
        );
    }

    #[test]
    fn failed_observation_stays_gated_but_failed_grab_preserves_neutral_input() {
        let mut hold: Hold<()> = Hold::Free;
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(
            hold.arm(
                true,
                || Err(denied()),
                |_| unreachable!(),
                |_| unreachable!()
            )
            .is_err()
        );
        assert!(hold.blocks());
        assert!(
            hold.arm(true, || Ok(()), |_| Err(denied()), |_| unreachable!())
                .is_err()
        );
        assert!(hold.blocks());
        hold.arm(true, || Ok(()), |_| Ok(true), |_| Ok(false))
            .unwrap();
        assert!(hold.blocks(), "a public press raced the grab");
        assert!(
            hold.arm(true, || Ok(()), |_| Ok(true), |_| Err(denied()))
                .is_err()
        );
        assert!(!hold.blocks());
        assert!(matches!(hold, Hold::Partial));
    }

    #[test]
    fn dropped_hat_center_rearms_before_the_next_confirm() {
        use gilrs::Axis::{DPadX, DPadY, LeftStickX};
        for axis in [DPadX, DPadY] {
            let mut hold = Hold::Waiting(Some(()));
            for value in [-1.0, 1.0, 0.0] {
                // gilrs has no previous button-down for a hat held at
                // connect. Its dropped centre is the only release hint.
                if dropped_hat_center(axis, value) {
                    hold.arm(true, || unreachable!(), |_| Ok(true), |_| Ok(true))
                        .unwrap();
                }
                assert_eq!(hold.blocks(), value != 0.0);
            }
            assert!(matches!(hold, Hold::Held(())));
        }
        assert!(!dropped_hat_center(LeftStickX, 0.0));
    }

    #[test]
    fn closing_overlay_clears_ungrabbed_waiting_hold_even_while_pad_is_deflected() {
        let mut hold = Hold::Free;
        // Overlay opens while a stick/button is held -> enters Waiting (ungrabbed).
        hold.arm(
            true,
            || Ok(()),
            |_| Ok(false),
            |_| panic!("must not grab non-neutral pad"),
        )
        .unwrap();
        assert!(hold.blocks());
        // Overlay closes with no uinput watcher -> ungrabbed wait clears immediately
        // without blocking subsequent in-game Guide presses until neutral.
        assert!(hold.clear_ungrabbed_wait());
        assert!(!hold.blocks());
        assert!(matches!(hold, Hold::Free));
        assert!(!hold.clear_ungrabbed_wait());
    }

    #[test]
    fn rapid_reopen_reuses_owned_file_and_still_bounds_final_drain() {
        let now = Instant::now();
        let mut hold = Hold::Held(42);
        hold.release(now, |_| Ok(false));
        assert_eq!(hold.deadline(), Some(now + RELEASE_WAIT));
        hold.arm(
            true,
            || panic!("no second owner"),
            |_| Ok(false),
            |_| unreachable!(),
        )
        .unwrap();
        assert!(hold.blocks());
        hold.arm(true, || unreachable!(), |_| Ok(true), |_| Ok(true))
            .unwrap();
        assert!(matches!(hold, Hold::Held(42)));
        hold.release(now, |_| Ok(false));
        hold.release(now + RELEASE_WAIT, |_| panic!("expired"));
        assert!(matches!(hold, Hold::Free));
    }
}
