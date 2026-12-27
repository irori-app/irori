//! Single-ownership coordinator for in-game Linux `evdev` grabbing (`EVIOCGRAB`).
//!
//! Ensures at most one component holds exclusive ownership of physical
//! controller devices at any time so the in-game overlay, on-screen keyboard,
//! Big Picture foreground view, and future virtual pad (`uinput`) never
//! contend with `EBUSY`:
//! - Without an external virtual-pad owner, the first active [`InputLease`]
//!   adopts any confirmed Guide grabs, then starts [`Grab`] for the other
//!   controllers. Dropping the last lease starts the bounded release.
//! - Transferring a lease (e.g. `OverlayDrawer` -> `LiveOsk` -> `OverlayDrawer`)
//!   updates the logical owner atomically without dropping `EVIOCGRAB`, so no
//!   events leak to the running game during transitions.
//! - With an [`ExternalGrabOwner`] registered (such as a virtual pad owning
//!   the physical device), acquiring a lease diverts events to the overlay and
//!   pauses virtual-pad emission instead of opening a competing grab.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use parking_lot::Mutex;

use super::Grab;
#[cfg(target_os = "linux")]
use super::guide::{GuideClaim, GuideReservation};
use crate::reader::{GrabDevice, Message, SharedConfig};
#[cfg(target_os = "linux")]
use std::sync::atomic::Ordering;

/// Logical consumer currently receiving exclusively grabbed in-game input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputOwner {
    /// Fullscreen Big Picture sitting in front of a minimized/background game.
    BigPicture,
    /// Interactive in-game LayerShell quick-access drawer over a live game.
    OverlayDrawer,
    /// On-screen keyboard opened from the in-game overlay.
    LiveOsk,
}

/// External holder of physical controller `EVIOCGRAB` (e.g. Linux `uinput`
/// virtual controller backend). When registered on [`InGameInputRouter`], the
/// router diverts events through this owner instead of opening a competing grab.
pub trait ExternalGrabOwner: Send + Sync {
    /// Pause virtual-pad forwarding to the game (`diverted == true`) and route
    /// events to the overlay channel, or restore normal game forwarding (`false`).
    fn set_overlay_diversion(&self, diverted: bool);
}

type GrabFactory = Arc<
    dyn Fn(Vec<GrabDevice>, Arc<SharedConfig>, UnboundedSender<Message>) -> Option<Box<dyn Send>>
        + Send
        + Sync,
>;

struct RouterState {
    next_id: u64,
    #[cfg(target_os = "linux")]
    guides: Vec<Arc<GuideClaim>>,
    leases: Vec<(u64, InputOwner)>,
    active_grab: Option<Box<dyn Send>>,
    external_owner: Option<Arc<dyn ExternalGrabOwner>>,
    external_diverted: bool,
}

/// Shared single-owner router for exclusive in-game controller input.
pub struct InGameInputRouter {
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    starter: GrabFactory,
    state: Mutex<RouterState>,
}

impl InGameInputRouter {
    /// Create a router backed by the platform [`Grab`] implementation.
    pub fn new(shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) -> Arc<Self> {
        Self::with_starter(
            shared,
            tx,
            Arc::new(|devices, shared, tx| {
                Grab::start(devices, shared, tx).map(|grab| Box::new(grab) as Box<dyn Send>)
            }),
        )
    }

    fn with_starter(
        shared: Arc<SharedConfig>,
        tx: UnboundedSender<Message>,
        starter: GrabFactory,
    ) -> Arc<Self> {
        Arc::new(Self {
            shared,
            tx,
            starter,
            state: Mutex::new(RouterState {
                next_id: 1,
                #[cfg(target_os = "linux")]
                guides: Vec::new(),
                leases: Vec::new(),
                active_grab: None,
                external_owner: None,
                external_diverted: false,
            }),
        })
    }

    /// Shared gamepad reader configuration (device list, chords, repeat timing).
    pub fn shared(&self) -> &Arc<SharedConfig> {
        &self.shared
    }

    /// Channel delivering grabbed overlay inputs back to the UI.
    pub fn tx(&self) -> UnboundedSender<Message> {
        self.tx.clone()
    }

    // Never wait for the kernel with the UI's lock held. Recheck the
    // session and owner after the ioctl before publishing a real grab.
    #[cfg(target_os = "linux")]
    pub(crate) fn grab_guide(
        self: &Arc<Self>,
        path: &std::path::Path,
        focus: u64,
        grab: impl FnOnce() -> std::io::Result<bool>,
    ) -> std::io::Result<Option<GuideReservation>> {
        let eligible = |state: &RouterState| {
            state.external_owner.is_none()
                && state.leases.is_empty()
                && !state.guides.iter().any(|g| g.path == path)
                && self.shared.guide_enabled()
                && self.shared.focus_changes.load(Ordering::Acquire) == focus
        };
        let generation = {
            let state = self.state.lock();
            if !eligible(&state) {
                return Ok(None);
            }
            state.next_id
        };
        if !grab()? {
            return Ok(None);
        }
        let mut state = self.state.lock();
        if !eligible(&state) || state.next_id != generation {
            return Ok(None);
        }
        let claim = Arc::new(GuideClaim::new(path.to_owned(), focus));
        state.guides.push(claim.clone());
        Ok(Some(GuideReservation {
            router: self.clone(),
            claim,
        }))
    }

    // Compete with acquire under the same lock. A successful adoption
    // always wins over a stale reader snapshot taken before dispatch.
    #[cfg(target_os = "linux")]
    pub(crate) fn begin_guide_close(&self, claim: &GuideClaim) -> bool {
        let _state = self.state.lock();
        if claim.adopted.load(Ordering::Acquire) && !claim.closed.load(Ordering::Acquire) {
            return false;
        }
        claim.closed.store(true, Ordering::Release);
        true
    }

    #[cfg(target_os = "linux")]
    pub(super) fn finish_guide(&self, claim: &Arc<GuideClaim>) {
        let mut state = self.state.lock();
        claim.closed.store(true, Ordering::Release);
        state.guides.retain(|g| !Arc::ptr_eq(g, claim));
    }

    #[cfg(target_os = "linux")]
    fn close_guides(&self, state: &mut RouterState) {
        if !state.guides.is_empty() {
            for guide in &state.guides {
                guide.closed.store(true, Ordering::Release);
            }
            self.shared.telemetry.wake_reader();
        }
    }

    /// Register an external owner (such as a virtual controller backend) that
    /// already holds `EVIOCGRAB` on physical devices. If overlay leases are
    /// active, local grabbing is released and diversion is enabled atomically.
    pub fn register_external_owner(&self, owner: Arc<dyn ExternalGrabOwner>) {
        let mut state = self.state.lock();
        let should_divert = !state.leases.is_empty();
        #[cfg(target_os = "linux")]
        {
            self.shared.capture.change_owner();
            self.shared.telemetry.wake_reader();
            self.close_guides(&mut state);
        }
        // Release any previous external diversion or local grab before switching ownership.
        if let Some(prev) = state.external_owner.take()
            && state.external_diverted
        {
            prev.set_overlay_diversion(false);
        }
        drop(state.active_grab.take());
        if should_divert {
            owner.set_overlay_diversion(true);
        }
        state.external_diverted = should_divert;
        state.external_owner = Some(owner);
    }

    /// Unregister the external owner unconditionally. If overlay leases are still
    /// active, local grabbing resumes automatically without dropping any lease.
    pub fn unregister_external_owner(&self) {
        self.unregister_external_owner_inner(None);
    }

    /// Unregister the external owner only if `owner` is still the currently
    /// registered owner (prevents a late teardown from clearing a newer session).
    pub fn unregister_external_owner_if(&self, owner: &Arc<dyn ExternalGrabOwner>) {
        self.unregister_external_owner_inner(Some(owner));
    }

    fn unregister_external_owner_inner(&self, expected: Option<&Arc<dyn ExternalGrabOwner>>) {
        let mut state = self.state.lock();
        if let Some(target) = expected {
            let matches = state
                .external_owner
                .as_ref()
                .is_some_and(|cur| Arc::ptr_eq(cur, target));
            if !matches {
                return;
            }
        }
        if let Some(prev) = state.external_owner.take() {
            #[cfg(target_os = "linux")]
            {
                self.shared.capture.change_owner();
                self.shared.telemetry.wake_reader();
            }
            if state.external_diverted {
                prev.set_overlay_diversion(false);
            }
        }
        state.external_diverted = false;
        if !state.leases.is_empty() && state.active_grab.is_none() {
            let devices = self.shared.devices.lock().clone();
            state.active_grab = (self.starter)(devices, Arc::clone(&self.shared), self.tx.clone());
        }
    }

    /// Acquire exclusive in-game controller input for `owner`.
    ///
    /// Dropping the returned [`InputLease`] releases the lease; the underlying
    /// `EVIOCGRAB` (or external diversion) stays active until the final lease
    /// drops.
    pub fn acquire(self: &Arc<Self>, owner: InputOwner) -> InputLease {
        let mut state = self.state.lock();
        let id = state.next_id;
        state.next_id = state.next_id.wrapping_add(1).max(1);
        let was_empty = state.leases.is_empty();
        state.leases.push((id, owner));
        if was_empty {
            #[cfg(target_os = "linux")]
            {
                self.shared.capture.set_overlay(true);
                self.shared.set_mirror_overlay(true);
            }
            if let Some(ext) = state.external_owner.as_ref() {
                ext.set_overlay_diversion(true);
                state.external_diverted = true;
            } else {
                let devices = self.shared.devices.lock().clone();
                // Adopt confirmed Guide files before waking the reader
                // to hold the other connections on their own queues.
                #[cfg(target_os = "linux")]
                let devices = {
                    let mut devices = devices;
                    for guide in &state.guides {
                        if !guide.closed.load(Ordering::Acquire) {
                            guide.adopted.store(true, Ordering::Release);
                            devices.retain(|d| d.path != guide.path);
                        }
                    }
                    devices
                };
                state.active_grab =
                    (self.starter)(devices, Arc::clone(&self.shared), self.tx.clone());
            }
        }
        InputLease {
            router: Arc::clone(self),
            id,
        }
    }

    /// Atomically transfer an existing [`InputLease`] to `next_owner` without
    /// releasing `EVIOCGRAB` or letting events leak to the game.
    pub fn transfer(&self, lease: &mut InputLease, next_owner: InputOwner) {
        self.transfer_id(lease.id, next_owner);
    }

    fn transfer_id(&self, id: u64, next_owner: InputOwner) {
        let mut state = self.state.lock();
        if let Some(entry) = state
            .leases
            .iter_mut()
            .find(|(lease_id, _)| *lease_id == id)
        {
            entry.1 = next_owner;
        }
    }

    /// Current top-most logical owner, or `None` when the game receives input directly.
    pub fn active_owner(&self) -> Option<InputOwner> {
        self.state.lock().leases.last().map(|(_, owner)| *owner)
    }

    /// Whether any exclusive in-game input lease is currently held.
    pub fn is_active(&self) -> bool {
        !self.state.lock().leases.is_empty()
    }

    /// Number of currently active leases (useful for diagnostics and tests).
    pub fn lease_count(&self) -> usize {
        self.state.lock().leases.len()
    }

    fn release(&self, id: u64) {
        let mut state = self.state.lock();
        state.leases.retain(|(lease_id, _)| *lease_id != id);
        if state.leases.is_empty() {
            #[cfg(target_os = "linux")]
            {
                self.shared.capture.set_overlay(false);
                self.shared.set_mirror_overlay(false);
                self.close_guides(&mut state);
            }
            if let Some(ext) = state.external_owner.as_ref()
                && state.external_diverted
            {
                ext.set_overlay_diversion(false);
                state.external_diverted = false;
            }
            drop(state.active_grab.take());
        }
    }
}

/// RAII lease granting exclusive in-game controller input to one [`InputOwner`].
pub struct InputLease {
    router: Arc<InGameInputRouter>,
    id: u64,
}

impl InputLease {
    /// Atomically transfer this lease to another [`InputOwner`] without dropping `EVIOCGRAB`.
    pub fn transfer_to(&mut self, next_owner: InputOwner) {
        self.router.transfer_id(self.id, next_owner);
    }

    /// Current logical owner recorded for this lease.
    pub fn owner(&self) -> Option<InputOwner> {
        self.router
            .state
            .lock()
            .leases
            .iter()
            .find(|(id, _)| *id == self.id)
            .map(|(_, owner)| *owner)
    }
}

impl Drop for InputLease {
    fn drop(&mut self) {
        self.router.release(self.id);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use crate::Chords;

    struct FakeGrab {
        drops: Arc<AtomicUsize>,
    }

    impl Drop for FakeGrab {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct FakeExternal {
        diverted: AtomicBool,
        transitions: AtomicUsize,
    }

    impl FakeExternal {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                diverted: AtomicBool::new(false),
                transitions: AtomicUsize::new(0),
            })
        }
    }

    impl ExternalGrabOwner for FakeExternal {
        fn set_overlay_diversion(&self, diverted: bool) {
            self.diverted.store(diverted, Ordering::SeqCst);
            self.transitions.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn test_router() -> (Arc<InGameInputRouter>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let starts = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(std::sync::atomic::AtomicU8::new(0)),
        ));
        let starts_c = Arc::clone(&starts);
        let drops_c = Arc::clone(&drops);
        let router = InGameInputRouter::with_starter(
            shared,
            tx,
            Arc::new(move |_, _, _| {
                starts_c.fetch_add(1, Ordering::SeqCst);
                Some(Box::new(FakeGrab {
                    drops: Arc::clone(&drops_c),
                }))
            }),
        );
        (router, starts, drops)
    }

    #[test]
    fn atomic_transfer_between_drawer_and_osk_never_drops_grab() {
        let (router, starts, drops) = test_router();
        assert!(!router.is_active());
        assert_eq!(router.active_owner(), None);

        let mut lease = router.acquire(InputOwner::OverlayDrawer);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(router.active_owner(), Some(InputOwner::OverlayDrawer));

        // Transferring Drawer -> LiveOsk -> Drawer keeps the single grab alive continuously.
        lease.transfer_to(InputOwner::LiveOsk);
        assert_eq!(lease.owner(), Some(InputOwner::LiveOsk));
        assert_eq!(router.active_owner(), Some(InputOwner::LiveOsk));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        lease.transfer_to(InputOwner::OverlayDrawer);
        assert_eq!(router.active_owner(), Some(InputOwner::OverlayDrawer));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        drop(lease);
        assert!(!router.is_active());
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn overlapping_leases_keep_single_grab_until_all_drop() {
        let (router, starts, drops) = test_router();
        let drawer = router.acquire(InputOwner::OverlayDrawer);
        let bp = router.acquire(InputOwner::BigPicture);
        assert_eq!(router.lease_count(), 2);
        assert_eq!(router.active_owner(), Some(InputOwner::BigPicture));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        drop(drawer);
        assert_eq!(router.lease_count(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        drop(bp);
        assert_eq!(router.lease_count(), 0);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn external_virtual_pad_owner_diverts_without_competing_eviocgrab() {
        let (router, starts, drops) = test_router();
        let ext = FakeExternal::new();
        router.register_external_owner(ext.clone());

        let mut lease = router.acquire(InputOwner::OverlayDrawer);
        assert_eq!(
            starts.load(Ordering::SeqCst),
            0,
            "must not open second grab"
        );
        assert!(ext.diverted.load(Ordering::SeqCst));
        assert_eq!(ext.transitions.load(Ordering::SeqCst), 1);

        lease.transfer_to(InputOwner::LiveOsk);
        assert!(ext.diverted.load(Ordering::SeqCst));
        assert_eq!(ext.transitions.load(Ordering::SeqCst), 1);

        // Unregistering while leased falls back seamlessly to local Grab.
        router.unregister_external_owner();
        assert!(!ext.diverted.load(Ordering::SeqCst));
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);

        drop(lease);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn replacing_diverted_external_owner_clears_previous_diversion() {
        let (router, starts, _drops) = test_router();
        let first = FakeExternal::new();
        let second = FakeExternal::new();
        router.register_external_owner(first.clone());

        let lease = router.acquire(InputOwner::OverlayDrawer);
        assert!(first.diverted.load(Ordering::SeqCst));
        assert_eq!(starts.load(Ordering::SeqCst), 0);

        router.register_external_owner(second.clone());
        assert!(
            !first.diverted.load(Ordering::SeqCst),
            "replaced owner must have diversion cleared"
        );
        assert!(
            second.diverted.load(Ordering::SeqCst),
            "new owner must immediately take over diversion"
        );
        assert_eq!(starts.load(Ordering::SeqCst), 0);

        drop(lease);
        assert!(!second.diverted.load(Ordering::SeqCst));
    }

    #[test]
    fn stale_external_owner_cannot_unregister_newer_owner() {
        let (router, starts, _drops) = test_router();
        let first: Arc<dyn ExternalGrabOwner> = FakeExternal::new();
        let second = FakeExternal::new();
        let second_dyn: Arc<dyn ExternalGrabOwner> = second.clone();

        router.register_external_owner(Arc::clone(&first));
        router.register_external_owner(Arc::clone(&second_dyn));
        let lease = router.acquire(InputOwner::OverlayDrawer);
        assert!(second.diverted.load(Ordering::SeqCst));

        // Stale session dropping must not disturb the active newer session.
        router.unregister_external_owner_if(&first);
        assert!(second.diverted.load(Ordering::SeqCst));
        assert_eq!(starts.load(Ordering::SeqCst), 0);

        // Matching owner unregisters cleanly and resumes local Grab.
        router.unregister_external_owner_if(&second_dyn);
        assert!(!second.diverted.load(Ordering::SeqCst));
        assert_eq!(starts.load(Ordering::SeqCst), 1);

        drop(lease);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod guide_tests {
    use super::*;
    use crate::{CAPTURE_NONE, CAPTURE_RAW, Chords};
    use std::path::Path;
    use std::sync::atomic::AtomicU8;

    fn router() -> Arc<InGameInputRouter> {
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(CAPTURE_NONE)),
        ));
        shared.set_guide_in_game(true);
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        // A live kernel grab must never be attempted in this fixture.
        InGameInputRouter::with_starter(
            shared,
            tx,
            Arc::new(|devices, _, _| {
                assert!(
                    devices.is_empty(),
                    "the existing connection must stay on gilrs"
                );
                None
            }),
        )
    }

    #[test]
    fn rejected_busy_or_late_grabs_never_become_reservations() {
        let router = router();
        let path = Path::new("fixture");
        let focus = router.shared.focus_changes.load(Ordering::Acquire);
        for errno in [libc::EBUSY, libc::EACCES] {
            let result = router.grab_guide(path, focus, || {
                Err(std::io::Error::from_raw_os_error(errno))
            });
            assert_eq!(result.err().and_then(|e| e.raw_os_error()), Some(errno));
            assert!(router.state.lock().guides.is_empty());
        }
        assert!(
            router
                .grab_guide(path, focus, || Ok(false))
                .unwrap()
                .is_none()
        );
        let late = router
            .grab_guide(path, focus, || {
                drop(router.acquire(InputOwner::OverlayDrawer));
                Ok(true)
            })
            .unwrap();
        assert!(late.is_none());
        let stale = router
            .grab_guide(path, focus, || {
                router.shared.set_guide_in_game(false);
                Ok(true)
            })
            .unwrap();
        assert!(stale.is_none());
        assert!(router.state.lock().guides.is_empty());
    }

    #[test]
    fn guide_reservation_survives_drawer_osk_and_rejects_previous_dispatch() {
        let router = router();
        let path = Path::new("fixture");
        let focus = router.shared.focus_changes.load(Ordering::Acquire);
        router.shared.devices.lock().push(GrabDevice {
            path: path.into(),
            kind: Default::default(),
            profile_key: String::new(),
            key_map: Default::default(),
            raw_key_map: Default::default(),
        });
        let claim = router
            .grab_guide(path, focus, || Ok(true))
            .unwrap()
            .unwrap();
        let dispatch = claim.dispatch().unwrap();
        assert!(dispatch.is_current());
        assert!(!claim.claim.adopted.load(Ordering::Acquire));
        let mut panel = router.acquire(InputOwner::OverlayDrawer);
        assert!(
            !router.begin_guide_close(&claim.claim),
            "stale reader cannot close an adopted grab"
        );
        assert!(claim.claim.adopted.load(Ordering::Acquire));
        panel.transfer_to(InputOwner::LiveOsk);
        panel.transfer_to(InputOwner::OverlayDrawer);
        assert!(!claim.claim.closed.load(Ordering::Acquire));
        drop(panel);
        assert!(!dispatch.is_current());
        drop(claim);
        let next = router
            .grab_guide(path, focus, || Ok(true))
            .unwrap()
            .unwrap();
        let current = next.dispatch().unwrap();
        drop(dispatch);
        assert!(current.is_current() && next.claim.pending());
        drop(current);
        assert!(!next.claim.pending());
        assert!(router.begin_guide_close(&next.claim));
        router.shared.devices.lock().clear();
        let _new = router.acquire(InputOwner::OverlayDrawer);
        assert!(
            !next.claim.adopted.load(Ordering::Acquire),
            "a closing grab cannot be adopted"
        );
    }

    #[test]
    fn disabled_remapping_and_external_owner_never_attempt_an_ioctl() {
        struct External;
        impl ExternalGrabOwner for External {
            fn set_overlay_diversion(&self, _: bool) {}
        }
        let router = router();
        let skip = || {
            let focus = router.shared.focus_changes.load(Ordering::Acquire);
            assert!(
                router
                    .grab_guide(Path::new("fixture"), focus, || panic!("unexpected grab"))
                    .unwrap()
                    .is_none()
            );
        };
        router.shared.disabled.store(true, Ordering::Release);
        skip();
        router.shared.disabled.store(false, Ordering::Release);
        router
            .shared
            .capturing
            .store(CAPTURE_RAW, Ordering::Release);
        skip();
        router
            .shared
            .capturing
            .store(CAPTURE_NONE, Ordering::Release);
        router.register_external_owner(Arc::new(External));
        skip();
    }
}
