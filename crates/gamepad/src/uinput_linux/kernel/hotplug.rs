//! Coalesce gilrs inventory changes on the virtual pad's existing wake pipe.
//! A weak token names one connection, including a slot/path reused at once.

use super::ff::PhysicalFf;
use super::*;
use crate::grab::guide_file::{GuideFile, Node};
use crate::reader::capture::Cutoff;
use parking_lot::Mutex;
use std::os::fd::AsFd as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::sync::{Arc, Weak, atomic::AtomicBool};
use std::time::UNIX_EPOCH;

#[derive(Clone)]
pub(crate) struct Target {
    pub node: Node,
    pub id: usize,
    pub token: Weak<()>,
    pub external: Arc<AtomicBool>,
    pub retry: Arc<AtomicBool>,
    pub triggers: [u16; 2],
    pub device: GrabDevice,
}

#[derive(Default)]
struct Inventory {
    owner: Weak<DiversionControl>,
    targets: Vec<Target>,
}

#[derive(Default)]
pub(crate) struct Hotplug(Mutex<Inventory>);

impl Hotplug {
    pub(crate) fn publish(&self, targets: Vec<Target>) {
        let mut inventory = self.0.lock();
        if let Some(owner) = inventory.owner.upgrade() {
            for old in &inventory.targets {
                if !targets.iter().any(|target| target.token.ptr_eq(&old.token)) {
                    old.external.store(false, Ordering::Release);
                }
            }
            for target in &targets {
                if !inventory
                    .targets
                    .iter()
                    .any(|old| old.token.ptr_eq(&target.token))
                {
                    target.external.store(true, Ordering::Release);
                }
            }
            owner.wake();
        }
        inventory.targets = targets;
    }

    pub(crate) fn watching(&self) -> bool {
        self.0.lock().owner.strong_count() != 0
    }

    pub(super) fn subscribe(&self, owner: &Arc<DiversionControl>) -> Vec<Target> {
        let mut inventory = self.0.lock();
        if let Some(previous) = inventory.owner.upgrade() {
            previous.wake();
        }
        inventory.owner = Arc::downgrade(owner);
        for target in &inventory.targets {
            target.external.store(true, Ordering::Release);
        }
        inventory.targets.clone()
    }

    pub(super) fn unsubscribe(&self, owner: &Arc<DiversionControl>) {
        let mut inventory = self.0.lock();
        if inventory.owner.ptr_eq(&Arc::downgrade(owner)) {
            inventory.owner = Weak::new();
            for target in &inventory.targets {
                target.external.store(false, Ordering::Release);
            }
        }
    }

    pub(super) fn current(&self, owner: &Arc<DiversionControl>) -> Option<Vec<Target>> {
        let inventory = self.0.lock();
        inventory
            .owner
            .ptr_eq(&Arc::downgrade(owner))
            .then(|| inventory.targets.clone())
    }
}

pub(super) type Remaps = BTreeMap<String, BTreeMap<String, String>>;

pub(super) struct PhysicalDevice {
    pub(super) token: Weak<()>,
    pub(super) fd: OwnedFd,
    pub(super) ff: PhysicalFf,
    pub(super) state: GameDeviceState,
    pub(super) repeat: Repeater,
    guide: GuideTap,
    mirror: Option<crate::reader::steam::ExternalGuide>,
    id: usize,
    resync: bool,
    through: Cutoff,
}

fn open_grabbed(target: &Target, initial: bool) -> std::io::Result<Option<OwnedFd>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(&target.device.path)?;
    if Node::of(file.as_fd())? != target.node {
        return Err(std::io::ErrorKind::NotConnected.into());
    }
    let deadline = Instant::now() + RELEASE_WAIT + Duration::from_millis(200);
    loop {
        if target.token.strong_count() == 0 {
            return Err(std::io::ErrorKind::NotConnected.into());
        }
        let err = match GuideFile::transfer(file.as_fd(), &target.device.path, target.triggers) {
            Ok(held) => return Ok(held.then(|| file.into())),
            Err(error) => error,
        };
        // Retry the initial handoff only. A hotplug must never stall the
        // active worker or delay shutdown for another pad.
        if !initial || err.raw_os_error() != Some(libc::EBUSY) || Instant::now() >= deadline {
            return Err(err);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn reconcile(
    held: &mut Vec<PhysicalDevice>,
    targets: Vec<Target>,
    remaps: &Remaps,
    shared: &SharedConfig,
    virtual_pad: &VirtualXboxPad,
    initial: bool,
) -> bool {
    let mut pending = false;
    held.retain_mut(|device| {
        let keep = targets
            .iter()
            .any(|target| target.token.ptr_eq(&device.token));
        if !keep {
            device.cleanup_ff();
            virtual_pad.emit(&device.state.mapper.neutralize_events());
        }
        keep
    });
    for target in targets {
        if !target.external.load(Ordering::Acquire)
            || held.iter().any(|device| device.token.ptr_eq(&target.token))
        {
            continue;
        }
        match open_grabbed(&target, initial) {
            Ok(Some(fd)) if target.token.strong_count() != 0 => {
                held.push(PhysicalDevice::new(target, fd, remaps, shared));
            }
            Ok(None) => {
                // The game may have seen a down since publication. Have
                // gilrs wait for its up and publish this connection again.
                pending = true;
                target.retry.store(true, Ordering::Release);
                shared.telemetry.wake_reader();
            }
            Ok(Some(_)) => {}
            Err(error) => {
                target.external.store(false, Ordering::Release);
                tracing::warn!(path = ?target.device.path, %error, "virtual pad capture unavailable");
            }
        }
    }
    pending
}

impl PhysicalDevice {
    fn new(target: Target, fd: OwnedFd, remaps: &Remaps, shared: &SharedConfig) -> Self {
        let dev = target.device;
        let ff = PhysicalFf::new(&fd);
        let mut pad = RawPad::with_key_map(dev.kind, dev.key_map);
        let button_remap = remaps
            .get(&dev.profile_key)
            .map(parse_button_remap)
            .unwrap_or_default();
        let mut mapper = VirtualPadMapper::new(dev.kind, dev.raw_key_map, button_remap);
        for axis in [ABS_X, ABS_Y, ABS_Z, ABS_RX, ABS_RY, ABS_RZ] {
            if let Some((min, max)) = axis_range(&fd, axis) {
                pad.set_range(axis, min, max);
                mapper.set_axis_range(axis, min, max);
            }
        }
        let (initial, interval) = shared.timing();
        Self {
            token: target.token,
            repeat: Repeater::new(initial, interval),
            guide: GuideTap::default(),
            mirror: None,
            id: target.id,
            resync: false,
            through: Cutoff::now(),
            fd,
            ff,
            state: GameDeviceState {
                kind: dev.kind,
                pad,
                mapper,
                select_start: SelectStartChord::default(),
                diverted_keys: BTreeSet::new(),
                swallow_releases: BTreeSet::new(),
                guide_focus: None,
                private_axes: BTreeMap::new(),
            },
        }
    }

    pub(super) fn cleanup_ff(&mut self) {
        self.ff.cleanup(&self.fd);
    }

    pub(super) fn transfer(&mut self, diverted: bool, virtual_pad: &VirtualXboxPad) {
        self.repeat.reset();
        self.guide.reset();
        self.mirror = None;
        self.through = Cutoff::now();
        let keys = std::mem::take(&mut self.state.diverted_keys);
        self.state.reset_edges();
        virtual_pad.emit(&self.state.mapper.neutralize_events());
        if !diverted {
            self.state.diverted_keys = keys;
        }
    }

    pub(super) fn process(
        &mut self,
        ev: &libc::input_event,
        diverted: bool,
        epoch: u64,
        shared: &SharedConfig,
        tx: &UnboundedSender<Message>,
        virtual_pad: &VirtualXboxPad,
    ) {
        if ev.type_ == EV_SYN && ev.code == 3 {
            self.resync = true;
            self.transfer(true, virtual_pad);
        }
        if self.resync {
            if ev.type_ == EV_SYN && ev.code == 0 {
                self.resync = false;
            }
            return;
        }
        let time = UNIX_EPOCH + Duration::new(ev.time.tv_sec as u64, ev.time.tv_usec as u32 * 1000);
        if self.through.queued(time) {
            return;
        }
        let send = |message| send_msg(tx, shared.capture.guard(self.token.clone(), epoch, message));
        if diverted {
            handle_diverted_event(
                self.id,
                &mut self.state,
                ev,
                &mut self.repeat,
                &mut self.guide,
                send,
            );
            return;
        }
        let was_held = self.state.guide_focus.is_some();
        let mapped = self.state.process_game_event(
            self.id,
            VirtualEvent::new(ev.type_, ev.code, ev.value),
            &mut self.guide,
            shared,
            send,
        );
        virtual_pad.emit(&mapped);
        if let Some(focus) = self.state.guide_focus {
            if !was_held && shared.guide_enabled() {
                self.mirror = shared.mirror_guide(&self.fd);
            }
            if let Some(mirror) = &self.mirror {
                mirror.set(self.guide.deadline(self.id).map(|until| (focus, until)));
            }
        } else {
            self.mirror = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Chords;
    use std::sync::atomic::AtomicU8;

    fn shared() -> SharedConfig {
        SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        )
    }

    fn target(id: usize, token: &Arc<()>, path: &tempfile::NamedTempFile) -> Target {
        Target {
            id,
            node: Node::of(path.as_file().as_fd()).unwrap(),
            token: Arc::downgrade(token),
            external: Arc::new(AtomicBool::new(false)),
            retry: Default::default(),
            triggers: [ABS_Z, ABS_RZ],
            device: GrabDevice {
                path: path.path().to_owned(),
                kind: ControllerKind::Xbox,
                profile_key: String::new(),
                key_map: Default::default(),
                raw_key_map: Default::default(),
            },
        }
    }

    fn sink() -> VirtualXboxPad {
        VirtualXboxPad {
            fd: tempfile::tempfile().unwrap().into(),
            created: false,
        }
    }

    #[test]
    fn reconnect_rejects_recycled_path_before_grabbing() {
        let first = tempfile::NamedTempFile::new().unwrap();
        let replacement = tempfile::NamedTempFile::new().unwrap();
        let token = Arc::new(());
        let mut stale = target(0, &token, &first);
        stale.device.path = replacement.path().to_owned();
        assert_eq!(
            open_grabbed(&stale, false).unwrap_err().kind(),
            std::io::ErrorKind::NotConnected
        );
        stale.device.path = first.path().to_owned();
        drop(token);
        assert_eq!(
            open_grabbed(&stale, false).unwrap_err().kind(),
            std::io::ErrorKind::NotConnected
        );
    }

    #[test]
    fn removal_drops_only_the_missing_pads_repeat_guide_and_chord() {
        let shared = shared();
        let file = tempfile::NamedTempFile::new().unwrap();
        let first = Arc::new(());
        let second = Arc::new(());
        let one = target(0, &first, &file);
        let two = target(1, &second, &file);
        let sink = sink();
        let new = |t: Target| {
            PhysicalDevice::new(
                t,
                tempfile::tempfile().unwrap().into(),
                &Remaps::new(),
                &shared,
            )
        };
        let mut held = vec![new(one.clone()), new(two.clone())];
        let now = Instant::now();
        for device in &mut held {
            device.guide.press(device.id, now);
            device.state.select_start.update(PadButton::Select, true);
            device.repeat.press(
                if device.id == 0 {
                    GamepadInput::Left
                } else {
                    GamepadInput::Right
                },
                now,
            );
        }
        reconcile(
            &mut held,
            vec![two.clone(), one],
            &Remaps::new(),
            &shared,
            &sink,
            false,
        );
        drop(first);
        reconcile(&mut held, vec![two], &Remaps::new(), &shared, &sink, false);
        assert_eq!(held.len(), 1);
        let survivor = held.first_mut().unwrap();
        assert_eq!(survivor.repeat.held(), Some(GamepadInput::Right));
        assert!(survivor.guide.release(1, now));
        assert_eq!(
            survivor.state.select_start.update(PadButton::Start, true),
            SelectStartEvent::Triggered
        );
        reconcile(&mut held, vec![], &Remaps::new(), &shared, &sink, false);
        assert!(held.is_empty());
        let replacement = Arc::new(());
        let mut device = new(target(0, &replacement, &file));
        assert!(device.repeat.deadline().is_none());
        assert!(!device.guide.release(0, now));
        assert_eq!(
            device.state.select_start.update(PadButton::Start, true),
            SelectStartEvent::None
        );
    }

    #[test]
    fn queued_up_at_close_cannot_swallow_the_next_gameplay_press() {
        let shared = shared();
        let token = Arc::new(());
        let t = target(1, &token, &tempfile::NamedTempFile::new().unwrap());
        let mut pad = PhysicalDevice::new(
            t,
            tempfile::tempfile().unwrap().into(),
            &Remaps::new(),
            &shared,
        );
        pad.state.diverted_keys.insert(BTN_SOUTH);
        pad.state.mapper.map_event(EV_KEY, BTN_EAST, 1);
        pad.transfer(false, &sink());
        assert!(pad.state.mapper.neutralize_events().is_empty());
        let press = VirtualEvent::new(EV_KEY, BTN_SOUTH, 1);
        assert_eq!(
            pad.state
                .process_game_event(1, press, &mut pad.guide, &shared, |_| panic!("shortcut")),
            [press]
        );
    }

    #[test]
    fn zero_devices_keeps_the_watch_until_its_own_owner_stops() {
        let shared = shared();
        let (_read, write) = pipe_nonblock().unwrap();
        let owner = Arc::new(DiversionControl {
            diverted: AtomicBool::new(true),
            wake_write: write,
        });
        assert!(shared.uinput.subscribe(&owner).is_empty());
        shared.uinput.publish(Vec::new());
        assert!(shared.uinput.watching());
        let token = Arc::new(());
        let t = target(0, &token, &tempfile::NamedTempFile::new().unwrap());
        shared.uinput.publish(vec![t.clone()]);
        assert!(t.external.load(Ordering::Acquire));
        assert_eq!(shared.uinput.current(&owner).unwrap().len(), 1);
        shared.uinput.unsubscribe(&owner);
        assert!(!t.external.load(Ordering::Acquire));
        assert!(shared.uinput.current(&owner).is_none());
    }
}
