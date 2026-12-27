//! Steam Input can expose one physical pad twice. Only the physical pad
//! navigates and feeds uinput. Hold its evdev copy on the reader's existing
//! queue, even when the physical fd belongs to a different input owner.

use super::{GamepadId, Gilrs, Reader, Route, SharedConfig};
use crate::grab::{
    RELEASE_WAIT,
    guide_file::{GuideFile, Node},
};
use crate::telemetry::TelemetryBridge;
use gilrs::LinuxGamepadExt as _;
use parking_lot::Mutex;
use std::io;
use std::os::fd::AsFd;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Role {
    Physical,
    Steam,
    Other,
}

fn role(vendor: Option<u16>, product: Option<u16>, name: &str, virtual_node: Option<bool>) -> Role {
    match (vendor, product, virtual_node) {
        (Some(0x28de), Some(0x11ff), Some(true))
            if name.eq_ignore_ascii_case("Steam Virtual Gamepad") =>
        {
            Role::Steam
        }
        (Some(0x28de), ..) => Role::Other, // Deck and real Valve controllers
        (Some(_), _, Some(false))
            if !name.eq_ignore_ascii_case("Steam Virtual Gamepad")
                && !name.to_ascii_lowercase().contains("remote play") =>
        {
            Role::Physical
        }
        _ => Role::Other,
    }
}

fn virtual_node(path: &Path) -> Option<bool> {
    let node = Path::new("/sys/class/input").join(path.file_name()?);
    let path = std::fs::canonicalize(node).ok()?;
    path.starts_with("/sys/devices")
        .then(|| path.starts_with("/sys/devices/virtual/input"))
}

// Linux uinput doesn't supply a link to the backing controller. This is a
// conservative desktop inference, not a hardware identifier. Never pair by
// name, event order or slot number. An extra pad (even one hidden by SDL)
// makes the association ambiguous.
fn pair<T: Copy>(nodes: &[(T, Role)], game_mode: bool) -> Option<(T, T)> {
    if game_mode {
        return None;
    }
    match nodes {
        [(source, Role::Physical), (copy, Role::Steam)]
        | [(copy, Role::Steam), (source, Role::Physical)] => Some((*source, *copy)),
        _ => None,
    }
}

impl Reader {
    pub(super) fn classify_steam(&mut self, gilrs: &Gilrs, has_source: bool) {
        let mut nodes = Vec::new();
        if has_source && self.devices.values().any(|d| d.route == Route::Steam) {
            for (id, pad) in gilrs.gamepads() {
                let (vid, pid, name) = (pad.vendor_id(), pad.product_id(), pad.os_name());
                let Some(device) = self.devices.get(&id) else {
                    continue;
                };
                let role = match device.route {
                    Route::Excluded => continue,
                    Route::Hidden => Role::Other,
                    Route::Source | Route::Steam => {
                        role(vid, pid, name, virtual_node(pad.devpath()))
                    }
                };
                nodes.push((id, role));
                if device.route == Route::Steam {
                    // A virtual-only source may still have a direction or
                    // Guide held when a physical pad appears.
                    self.grabs.forget(id);
                    self.cancel_device_input(id);
                }
            }
        }
        let paired = if nodes.is_empty() {
            None
        } else {
            pair(&nodes, irori_core::platform::in_steam_game_mode())
        };
        if self.mirror.as_ref().map(|m| (m.source, m.target)) != paired {
            if let Some(old) = self.mirror.take() {
                let id = old.target;
                drop(old); // may queue an owed Guide release
                self.retired_mirror = Some(Retired {
                    id,
                    through: SystemTime::now(),
                    until: Instant::now() + RELEASE_WAIT,
                });
            }
            self.mirror = paired.and_then(|(source, target)| {
                let pad = gilrs.connected_gamepad(source)?;
                let node = Node::of(pad.event_fd()?).ok()?;
                Some(Mirror {
                    source,
                    target,
                    signal: Arc::new(Signal {
                        node,
                        guide: Mutex::new(None),
                    }),
                    hold: Hold::Idle,
                })
            });
            *self.shared.steam.source.lock() = self.mirror.as_ref().map(|m| m.signal.clone());
        }
        if !nodes.is_empty() && self.mirror.is_none() {
            tracing::warn!("ambiguous Steam mirror, partial input isolation");
        }
    }

    pub(super) fn filter_mirror_event(&mut self, event: &gilrs::Event) -> bool {
        use gilrs::EventType::*;
        if let Some(old) = &self.retired_mirror
            && old.id == event.id
        {
            if !matches!(event.event, Connected | Disconnected)
                && old.queued(event.time, Instant::now())
            {
                return true;
            }
            self.retired_mirror = None;
        }
        let Some(mirror) = self.mirror.as_mut().filter(|m| m.target == event.id) else {
            return false;
        };
        match event.event {
            Connected | Disconnected => return false,
            ButtonReleased(..) | AxisChanged(_, -0.1..=0.1, _) | ButtonChanged(_, ..=0.1, _) => {
                if matches!(mirror.hold, Hold::AwaitNeutral) {
                    mirror.hold = Hold::Idle;
                }
            }
            _ => {}
        }
        // Including Guide releases and any synthetic release compensation.
        true
    }

    pub(super) fn settle_mirror(&mut self, gilrs: &Gilrs, now: Instant) {
        let Some(mirror) = &mut self.mirror else {
            return;
        };
        let wanted = mirror.signal.active(&self.shared, now)
            || self.shared.steam.overlay.load(Ordering::Acquire)
            || self.grabs.contains(mirror.source);
        if wanted
            && let Hold::Active(file) = &mut mirror.hold
            && file.owed()
            && file.finish(true)
            && !matches!(file.resume(), Ok(true))
        {
            tracing::warn!("returning mirrored Guide release, partial input isolation");
            mirror.hold = Hold::Partial;
        }
        mirror.hold.update(
            wanted,
            now,
            || {
                let Some(pad) = gilrs.connected_gamepad(mirror.target) else {
                    return Ok(None);
                };
                let Some(fd) = pad.event_fd() else {
                    return Ok(None);
                };
                GuideFile::mirror(fd, pad.devpath())
            },
            GuideFile::neutral,
        );
    }
}

/// evdev keeps the original event time even for buffered reports. When a
/// mirror becomes the only source, don't interpret private input or our
/// own Guide compensation as fresh presses. Bound clock adjustments.
pub(super) struct Retired<Id> {
    id: Id,
    through: SystemTime,
    until: Instant,
}

impl<Id> Retired<Id> {
    fn queued(&self, time: SystemTime, now: Instant) -> bool {
        time <= self.through && now < self.until
    }
}

pub(super) struct Mirror {
    source: GamepadId,
    target: GamepadId,
    signal: Arc<Signal>,
    hold: Hold<GuideFile>,
}

impl Mirror {
    pub(super) fn deadline(&self) -> Option<Instant> {
        match self.hold {
            Hold::Draining(_, until) => Some(until),
            _ => self.signal.guide.lock().map(|(_, until)| until),
        }
    }
}

#[derive(Default)]
pub(crate) struct Requests {
    overlay: AtomicBool,
    source: Mutex<Option<Arc<Signal>>>,
}

struct Signal {
    node: Node,
    guide: Mutex<Option<(u64, Instant)>>,
}

impl Signal {
    fn active(&self, shared: &SharedConfig, now: Instant) -> bool {
        let mut guide = self.guide.lock();
        guide.take_if(|(focus, until)| {
            !shared.guide_enabled()
                || shared.focus_changes.load(Ordering::Acquire) != *focus
                || now >= *until
        });
        guide.is_some()
    }
}

impl SharedConfig {
    pub(crate) fn set_mirror_overlay(&self, active: bool) {
        self.steam.overlay.store(active, Ordering::Release);
        if self.steam.source.lock().is_some() {
            self.telemetry.wake_reader();
        }
    }

    pub(crate) fn mirror_guide(&self, source: &impl AsFd) -> Option<ExternalGuide> {
        let signal = self.steam.source.lock().clone()?;
        if signal.node != Node::of(source.as_fd()).ok()? {
            return None;
        }
        Some(ExternalGuide {
            signal,
            telemetry: self.telemetry.clone(),
        })
    }
}

/// Only the owner of the matching physical pad can request its mirror.
pub(crate) struct ExternalGuide {
    signal: Arc<Signal>,
    telemetry: Arc<TelemetryBridge>,
}

impl ExternalGuide {
    pub(crate) fn set(&self, next: Option<(u64, Instant)>) {
        let mut guide = self.signal.guide.lock();
        if *guide != next {
            *guide = next;
            self.telemetry.wake_reader();
        }
    }
}

impl Drop for ExternalGuide {
    fn drop(&mut self) {
        self.set(None);
    }
}

enum Hold<F> {
    Idle,
    Partial,
    AwaitNeutral,
    Active(F),
    Draining(F, Instant),
}

impl<F> Hold<F> {
    fn update(
        &mut self,
        wanted: bool,
        now: Instant,
        grab: impl FnOnce() -> io::Result<Option<F>>,
        neutral: impl FnOnce(&F) -> io::Result<bool>,
    ) {
        use Hold::*;
        let released = |file: &F| {
            neutral(file).unwrap_or_else(|error| {
                tracing::warn!(%error, "checking Steam mirror before release");
                true
            })
        };
        *self = match (wanted, std::mem::replace(self, Idle)) {
            (true, Idle) => match grab() {
                Ok(Some(file)) => Active(file),
                Ok(None) => {
                    tracing::debug!("public input on Steam mirror, partial input isolation");
                    AwaitNeutral
                }
                Err(error) => {
                    tracing::warn!(%error, "Steam mirror unavailable, partial input isolation");
                    Partial
                }
            },
            (true, Draining(file, _)) => Active(file),
            (true, state) => state,
            (false, Active(file)) => {
                if released(&file) {
                    Idle
                } else {
                    Draining(file, now + RELEASE_WAIT)
                }
            }
            (false, Draining(file, until)) if now < until && !released(&file) => {
                Draining(file, until)
            }
            _ => Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Chords, ExternalGrabOwner, GuideTap, InGameInputRouter, InputOwner};
    use std::sync::atomic::AtomicU8;

    #[test]
    fn reader_and_virtual_xbox_get_one_stream_and_keep_steam_only_sessions() {
        use crate::{SteamIgnoreList, VIRTUAL_XBOX_PAD_NAME};
        let list = SteamIgnoreList::default();
        let steam = Route::classify(
            Some(0x28de),
            Some(0x11ff),
            ["Steam Virtual Gamepad"; 2],
            &list,
        );
        let xbox = |name, ignores: &SteamIgnoreList| {
            Route::classify(Some(0x045e), Some(0x028e), ["Xbox", name], ignores)
        };
        let source = xbox("Xbox", &list);
        let own = xbox(VIRTUAL_XBOX_PAD_NAME, &list);
        let hidden = xbox("Xbox", &SteamIgnoreList::parse(Some("045e/028e"), None));
        let sources = |routes: &[Route]| {
            let has_source = routes.contains(&Route::Source);
            routes
                .iter()
                .copied()
                .filter(|r| !r.ignored(has_source))
                .collect::<Vec<_>>()
        };
        assert_eq!(sources(&[source, own]), [source]);
        assert_eq!(sources(&[source, steam, own]), [source]);
        assert_eq!(sources(&[steam, own]), [steam]);
        assert_eq!(sources(&[steam, hidden]), [steam]);
        assert_eq!(sources(&[source, source, steam]), [source, source]);
        assert_eq!(
            sources(&[source, xbox("Steam Virtual Gamepad", &list)]),
            [source]
        );
    }

    #[test]
    fn sole_virtual_source_rejects_private_buttons_and_compensating_guide_pair() {
        use std::time::Duration;
        let now = Instant::now();
        let through = SystemTime::now();
        let retired = Retired {
            id: 5,
            through,
            until: now + RELEASE_WAIT,
        };
        let tick = Duration::from_micros(1);
        for old in [through - tick * 2, through - tick, through] {
            assert!(retired.queued(old, now));
        }
        assert!(!retired.queued(through + tick, now));
        assert!(!retired.queued(through - tick, now + RELEASE_WAIT));
    }

    #[test]
    fn only_one_desktop_physical_and_one_verified_copy_are_eligible() {
        use Role::*;
        let name = "Steam Virtual Gamepad";
        let physical = role(Some(0x045e), Some(0x028e), "Xbox", Some(false));
        let steam = role(Some(0x28de), Some(0x11ff), name, Some(true));
        assert_eq!(physical, Physical);
        assert_eq!(steam, Steam);
        assert_eq!(pair(&[(9, physical), (2, steam)], false), Some((9, 2)));
        assert_eq!(pair(&[(2, steam), (9, physical)], false), Some((9, 2)));
        assert_eq!(pair(&[(2, steam), (9, physical)], true), None);
        for nodes in [
            vec![(1, physical)],
            vec![(2, steam)],
            vec![(1, physical), (3, physical)],
            vec![(1, physical), (2, steam), (3, physical)],
            vec![(1, physical), (2, steam), (3, steam)],
            vec![(1, physical), (2, steam), (3, Other)],
        ] {
            assert_eq!(pair(&nodes, false), None);
        }
        for candidate in [
            role(Some(0x28de), Some(0x11ff), name, None),
            role(Some(0x28de), Some(0x11ff), name, Some(false)),
            role(Some(0x28de), Some(0x11ff), "Steam Remote Play", Some(true)),
            role(Some(0x045e), Some(0x028e), name, Some(true)),
            role(Some(0x28de), Some(0x1205), "Steam Deck", Some(false)),
            role(Some(0x28de), Some(0x1102), "Valve Controller", Some(false)),
            role(Some(0x045e), Some(0x028e), "Remote Play", Some(false)),
        ] {
            assert_eq!(candidate, Other);
        }
    }

    #[test]
    fn guide_and_panel_share_one_capture_until_private_release_or_timeout() {
        use std::cell::Cell;
        struct Fake<'a>(&'a Cell<usize>);
        impl Drop for Fake<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let now = Instant::now();
        let drops = Cell::new(0);
        let mut hold = Hold::Idle;
        let open = || Ok(Some(Fake(&drops)));
        for (i, timeout) in [false, true].into_iter().enumerate() {
            hold.update(true, now, open, |_| unreachable!());
            hold.update(
                true,
                now,
                || panic!("re-grab on handoff"),
                |_| unreachable!(),
            );
            hold.update(false, now, || unreachable!(), |_| Ok(false));
            assert_eq!(drops.get(), i);
            hold.update(
                true,
                now,
                || panic!("re-grab while draining"),
                |_| unreachable!(),
            );
            hold.update(false, now, || unreachable!(), |_| Ok(false));
            hold.update(
                false,
                if timeout { now + RELEASE_WAIT } else { now },
                || unreachable!(),
                |_| Ok(!timeout),
            );
            assert!(matches!(hold, Hold::Idle));
            assert_eq!(drops.get(), i + 1);
        }
    }

    #[test]
    fn unavailable_mirror_fails_open_without_retrying_until_next_lease() {
        let now = Instant::now();
        let mut hold = Hold::Idle;
        hold.update(
            true,
            now,
            || Err(io::ErrorKind::PermissionDenied.into()),
            |_| unreachable!(),
        );
        assert!(matches!(hold, Hold::Partial));
        hold.update(true, now, || panic!("retry spin"), |_| unreachable!());
        hold.update(false, now, || unreachable!(), |_| unreachable!());
        hold.update(true, now, || Ok(Some(())), |_| unreachable!());
        assert!(matches!(hold, Hold::Active(())));
    }

    #[test]
    fn external_owner_uses_the_physical_connection_and_only_requests_its_copy() {
        struct External;
        impl ExternalGrabOwner for External {
            fn set_overlay_diversion(&self, _: bool) {}
        }
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        ));
        shared.set_guide_in_game(true);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let router = InGameInputRouter::new(shared.clone(), tx);
        router.register_external_owner(Arc::new(External));
        let source = tempfile::tempfile().unwrap();
        let signal = Arc::new(Signal {
            node: Node::of(source.as_fd()).unwrap(),
            guide: Mutex::new(None),
        });
        *shared.steam.source.lock() = Some(signal.clone());
        assert!(
            shared
                .mirror_guide(&tempfile::tempfile().unwrap())
                .is_none()
        );
        let guard = shared.mirror_guide(&source).unwrap();
        let now = Instant::now();
        let focus = shared.focus_changes.load(Ordering::Acquire);
        guard.set(Some((focus, now + GuideTap::STALE)));
        assert!(signal.active(&shared, now));
        assert!(!signal.active(&shared, now + GuideTap::STALE));
        guard.set(Some((focus, now + GuideTap::STALE)));
        let mut panel = router.acquire(InputOwner::OverlayDrawer);
        drop(guard);
        assert!(!signal.active(&shared, now));
        panel.transfer_to(InputOwner::LiveOsk);
        let nested = router.acquire(InputOwner::OverlayDrawer);
        drop(panel);
        assert!(shared.steam.overlay.load(Ordering::Acquire));
        drop(nested);
        assert!(!shared.steam.overlay.load(Ordering::Acquire));
        assert!(rx.try_recv().is_err(), "mirror must never dispatch");
    }
}
