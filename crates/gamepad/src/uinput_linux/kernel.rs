//! Linux `/dev/uinput` ioctl setup, `EVIOCGRAB` ownership, and `poll` loop.

#![expect(
    unsafe_code,
    reason = "Linux uinput and evdev ioctl, pipe2, read/write, and poll FFI"
)]

pub(super) fn check_uinput_access() -> super::UinputStatus {
    let exists = std::path::Path::new(super::UINPUT_DEVICE_PATH).exists();
    if !exists {
        return super::classify_uinput_probe(
            super::UINPUT_DEVICE_PATH,
            false,
            Some(std::io::ErrorKind::NotFound),
        );
    }
    let Ok(c_path) = std::ffi::CString::new(super::UINPUT_DEVICE_PATH) else {
        return super::UinputStatus::MissingDevice;
    };
    // SAFETY: `c_path` is a valid NUL-terminated path; open flags are plain constants.
    let raw = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if raw >= 0 {
        // SAFETY: `raw` is a newly opened descriptor owned exclusively here.
        unsafe {
            libc::close(raw);
        }
        super::classify_uinput_probe(super::UINPUT_DEVICE_PATH, true, None)
    } else {
        let kind = std::io::Error::last_os_error().kind();
        super::classify_uinput_probe(super::UINPUT_DEVICE_PATH, true, Some(kind))
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;

use super::{
    ABS_HAT0X, ABS_HAT0Y, ABS_RX, ABS_RY, ABS_RZ, ABS_X, ABS_Y, ABS_Z, BTN_EAST, BTN_MODE,
    BTN_NORTH, BTN_SELECT, BTN_SOUTH, BTN_START, BTN_THUMBL, BTN_THUMBR, BTN_TL, BTN_TR, BTN_WEST,
    EV_ABS, EV_KEY, EV_SYN, UINPUT_DEVICE_PATH, VirtualEvent, VirtualPadMapper,
    VirtualXboxPadSession, parse_button_remap,
};
use crate::evdev::RawPad;
use crate::grab::{ExternalGrabOwner, InGameInputRouter, RELEASE_WAIT};
use crate::input::{
    Chord, ControllerKind, GamepadInput, GuideTap, PadButton, Repeater, SelectStartChord,
    SelectStartEvent, VIRTUAL_XBOX_PAD_NAME,
};
use crate::reader::{GrabDevice, Message, SharedConfig};

const BUS_USB: u16 = 0x03;
const XBOX360_VENDOR: u16 = 0x045e;
const XBOX360_PRODUCT: u16 = 0x028e;
const XBOX360_VERSION: u16 = 0x0110;
const UINPUT_MAX_NAME_SIZE: usize = 80;

const UI_DEV_CREATE: u64 = 0x5501;
const UI_DEV_DESTROY: u64 = 0x5502;
const UI_DEV_SETUP: u64 = 0x405c_5503;
const UI_ABS_SETUP: u64 = 0x401c_5504;
const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_ABSBIT: u64 = 0x4004_5567;

const EVIOCGRAB: u64 = 0x4004_4590;
const GRAB: libc::c_int = 1;
const UNGRAB: libc::c_int = 0;

const XBOX360_KEYS: [u16; 11] = [
    BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_MODE,
    BTN_THUMBL, BTN_THUMBR,
];

const XBOX360_AXES: [(u16, i32, i32, i32, i32); 8] = [
    (ABS_X, -32768, 32767, 16, 128),
    (ABS_Y, -32768, 32767, 16, 128),
    (ABS_RX, -32768, 32767, 16, 128),
    (ABS_RY, -32768, 32767, 16, 128),
    (ABS_Z, 0, 255, 0, 0),
    (ABS_RZ, 0, 255, 0, 0),
    (ABS_HAT0X, -1, 1, 0, 0),
    (ABS_HAT0Y, -1, 1, 0, 0),
];

#[repr(C)]
struct UinputSetup {
    id: libc::input_id,
    name: [u8; UINPUT_MAX_NAME_SIZE],
    ff_effects_max: u32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    absinfo: libc::input_absinfo,
}

const _: () = assert!(std::mem::size_of::<UinputSetup>() == 92);
const _: () = assert!(std::mem::size_of::<UinputAbsSetup>() == 28);

fn eviocgabs(axis: u16) -> u64 {
    let size = std::mem::size_of::<libc::input_absinfo>() as u64;
    (2 << 30) | (size << 16) | (u64::from(b'E') << 8) | (0x40 + u64::from(axis))
}

fn pipe_nonblock() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has room for 2 file descriptors written by `pipe2`.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        tracing::warn!(
            "creating virtual pad wake pipe: {}",
            std::io::Error::last_os_error()
        );
        return None;
    }
    // SAFETY: `pipe2` succeeded, so both descriptors are uniquely owned here.
    Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Kernel `/dev/uinput` handle representing one virtual Xbox 360 pad.
pub(super) struct VirtualXboxPad {
    fd: OwnedFd,
    created: bool,
}

impl VirtualXboxPad {
    pub(super) fn create() -> std::io::Result<Self> {
        let c_path = CString::new(UINPUT_DEVICE_PATH)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad path"))?;
        // SAFETY: `c_path` is a NUL-terminated path and flags are plain constants.
        let raw = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `raw` was opened exclusively by this call.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut pad = Self { fd, created: false };
        pad.configure_xbox360()?;
        // SAFETY: all bits and setup structs were configured on this open uinput fd.
        if unsafe { libc::ioctl(pad.fd.as_raw_fd(), UI_DEV_CREATE as _) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        pad.created = true;
        Ok(pad)
    }

    fn ioctl_int(&self, req: u64, val: libc::c_int) -> std::io::Result<()> {
        // SAFETY: `self.fd` is an open `/dev/uinput` descriptor and `req` takes a c_int.
        if unsafe { libc::ioctl(self.fd.as_raw_fd(), req as _, val) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn configure_xbox360(&self) -> std::io::Result<()> {
        for ev in [EV_SYN, EV_KEY, EV_ABS] {
            self.ioctl_int(UI_SET_EVBIT, libc::c_int::from(ev))?;
        }
        for key in XBOX360_KEYS {
            self.ioctl_int(UI_SET_KEYBIT, libc::c_int::from(key))?;
        }
        for (axis, min, max, fuzz, flat) in XBOX360_AXES {
            self.ioctl_int(UI_SET_ABSBIT, libc::c_int::from(axis))?;
            let setup = UinputAbsSetup {
                code: axis,
                _pad: 0,
                absinfo: libc::input_absinfo {
                    value: 0,
                    minimum: min,
                    maximum: max,
                    fuzz,
                    flat,
                    resolution: 0,
                },
            };
            // SAFETY: `setup` matches `struct uinput_abs_setup` and outlives the ioctl.
            if unsafe {
                libc::ioctl(
                    self.fd.as_raw_fd(),
                    UI_ABS_SETUP as _,
                    &setup as *const UinputAbsSetup,
                )
            } < 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        let mut name = [0u8; UINPUT_MAX_NAME_SIZE];
        let bytes = VIRTUAL_XBOX_PAD_NAME.as_bytes();
        let copy_len = bytes.len().min(UINPUT_MAX_NAME_SIZE - 1);
        name[..copy_len].copy_from_slice(&bytes[..copy_len]);
        let setup = UinputSetup {
            id: libc::input_id {
                bustype: BUS_USB,
                vendor: XBOX360_VENDOR,
                product: XBOX360_PRODUCT,
                version: XBOX360_VERSION,
            },
            name,
            ff_effects_max: 0,
        };
        // SAFETY: `setup` matches `struct uinput_setup` and outlives the ioctl.
        if unsafe {
            libc::ioctl(
                self.fd.as_raw_fd(),
                UI_DEV_SETUP as _,
                &setup as *const UinputSetup,
            )
        } < 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn emit(&self, events: &[VirtualEvent]) {
        if events.is_empty() {
            return;
        }
        let mut buf = Vec::with_capacity(events.len());
        for ev in events {
            // SAFETY: `libc::input_event` is plain integers; zeroed timeval is valid.
            let mut raw: libc::input_event = unsafe { std::mem::zeroed() };
            raw.type_ = ev.kind;
            raw.code = ev.code;
            raw.value = ev.value;
            buf.push(raw);
        }
        let byte_len = std::mem::size_of_val(buf.as_slice());
        // SAFETY: `buf` is a contiguous initialized slice of `byte_len` bytes.
        let written = unsafe { libc::write(self.fd.as_raw_fd(), buf.as_ptr().cast(), byte_len) };
        if written < 0 {
            tracing::debug!(
                "writing to virtual Xbox 360 pad: {}",
                std::io::Error::last_os_error()
            );
        }
    }
}

impl Drop for VirtualXboxPad {
    fn drop(&mut self) {
        if self.created {
            // SAFETY: `UI_DEV_DESTROY` takes no arguments on an open created uinput fd.
            unsafe {
                libc::ioctl(self.fd.as_raw_fd(), UI_DEV_DESTROY as _);
            }
        }
    }
}

struct DiversionControl {
    diverted: AtomicBool,
    wake_write: OwnedFd,
}

impl ExternalGrabOwner for DiversionControl {
    fn set_overlay_diversion(&self, diverted: bool) {
        self.diverted.store(diverted, Ordering::Release);
        let byte = [1u8];
        // SAFETY: `byte` is 1 readable byte written to a non-blocking wake pipe.
        let res = unsafe { libc::write(self.wake_write.as_raw_fd(), byte.as_ptr().cast(), 1) };
        if res < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EAGAIN) {
                tracing::debug!("waking virtual pad thread: {err}");
            }
        }
    }
}

fn drain_pipe(fd: &OwnedFd) {
    let mut buf = [0u8; 32];
    loop {
        // SAFETY: `buf` is a writable 32-byte stack buffer on a non-blocking pipe.
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

fn open_grabbed(path: &Path) -> Option<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c_path` is a NUL-terminated path with plain open flags.
    let raw = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        tracing::warn!(
            "virtual pad opening {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        );
        return None;
    }
    // SAFETY: `raw` was just opened exclusively here.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let deadline = Instant::now() + RELEASE_WAIT + Duration::from_millis(200);
    loop {
        // SAFETY: `EVIOCGRAB` takes a `c_int` on this open evdev descriptor.
        if unsafe { libc::ioctl(fd.as_raw_fd(), EVIOCGRAB as _, GRAB) } == 0 {
            return Some(fd);
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EBUSY) || Instant::now() >= deadline {
            tracing::warn!("virtual pad grabbing {}: {err}", path.display());
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn axis_range(fd: &OwnedFd, axis: u16) -> Option<(i32, i32)> {
    // SAFETY: `libc::input_absinfo` is plain integers.
    let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `EVIOCGABS` writes one `input_absinfo` into `info`.
    let res = unsafe {
        libc::ioctl(
            fd.as_raw_fd(),
            eviocgabs(axis) as _,
            &mut info as *mut libc::input_absinfo,
        )
    };
    (res == 0 && info.maximum > info.minimum).then_some((info.minimum, info.maximum))
}

pub(super) struct GameDeviceState {
    pub kind: ControllerKind,
    pub pad: RawPad,
    pub mapper: VirtualPadMapper,
    pub select_start: SelectStartChord,
    pub diverted_keys: BTreeSet<u16>,
    pub swallow_releases: BTreeSet<u16>,
    pub guide_held: bool,
    pub chord_fired: bool,
}

struct PhysicalDevice {
    fd: OwnedFd,
    state: GameDeviceState,
}

fn build_physical_devices(
    devices: Vec<GrabDevice>,
    remaps: &BTreeMap<String, BTreeMap<String, String>>,
) -> Vec<PhysicalDevice> {
    devices
        .into_iter()
        .filter_map(|dev| {
            let fd = open_grabbed(&dev.path)?;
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
            Some(PhysicalDevice {
                fd,
                state: GameDeviceState {
                    kind: dev.kind,
                    pad,
                    mapper,
                    select_start: SelectStartChord::default(),
                    diverted_keys: BTreeSet::new(),
                    swallow_releases: BTreeSet::new(),
                    guide_held: false,
                    chord_fired: false,
                },
            })
        })
        .collect()
}

pub(super) fn start_session(
    router: Arc<InGameInputRouter>,
    remaps: &BTreeMap<String, BTreeMap<String, String>>,
) -> Option<VirtualXboxPadSession> {
    let devices = router.shared().devices.lock().clone();
    if devices.is_empty() {
        return None;
    }
    let virtual_pad = match VirtualXboxPad::create() {
        Ok(pad) => pad,
        Err(err) => {
            tracing::warn!("could not create virtual Xbox 360 controller: {err}");
            return None;
        }
    };
    let (stop_read, stop_write) = pipe_nonblock()?;
    let (wake_read, wake_write) = pipe_nonblock()?;
    let control = Arc::new(DiversionControl {
        diverted: AtomicBool::new(false),
        wake_write,
    });
    let owner_dyn: Arc<dyn ExternalGrabOwner> = Arc::clone(&control) as Arc<dyn ExternalGrabOwner>;
    // Release any active local grab first so grabbing physical devices does not contend.
    router.register_external_owner(Arc::clone(&owner_dyn));
    let held = build_physical_devices(devices, remaps);
    if held.is_empty() {
        router.unregister_external_owner_if(&owner_dyn);
        return None;
    }
    let thread_router = Arc::clone(&router);
    let ctx = LoopCtx {
        virtual_pad,
        held,
        stop_read,
        wake_read,
        control,
        owner: Arc::clone(&owner_dyn),
        shared: Arc::clone(router.shared()),
        tx: router.tx(),
        router: thread_router,
    };
    let spawned = std::thread::Builder::new()
        .name("irori-virtual-xbox-pad".into())
        .spawn(move || run_loop(ctx));
    match spawned {
        Ok(handle) => Some(VirtualXboxPadSession {
            stop: Some(stop_write),
            thread: Some(handle),
            router,
            owner: owner_dyn,
        }),
        Err(err) => {
            tracing::warn!("starting virtual Xbox 360 pad thread: {err}");
            router.unregister_external_owner_if(&owner_dyn);
            None
        }
    }
}

fn send_msg(tx: &UnboundedSender<Message>, msg: Message) {
    if tx.unbounded_send(msg).is_err() {
        tracing::debug!("gamepad message channel closed while virtual pad was active");
    }
}

fn handle_diverted_event(
    ix: usize,
    state: &mut GameDeviceState,
    ev: &libc::input_event,
    repeater: &mut Repeater,
    guide: &mut GuideTap,
    tx: &UnboundedSender<Message>,
) {
    if ev.type_ == EV_KEY {
        if ev.value == 1 {
            state.diverted_keys.insert(ev.code);
        } else if ev.value == 0 {
            state.diverted_keys.remove(&ev.code);
        }
    }
    let transitions = state.pad.event(ev.type_, ev.code, ev.value);
    if ev.type_ == EV_KEY
        && (ev.value == 0 || ev.value == 1)
        && let Some(btn @ (PadButton::Select | PadButton::Start)) =
            state.pad.resolve_button(ev.code)
    {
        match state.select_start.update(btn, ev.value == 1) {
            SelectStartEvent::Triggered => send_msg(tx, Message::BackStart),
            SelectStartEvent::SingleTap(tap_btn) => {
                if let Some(input) = crate::bindings::input(tap_btn, state.kind) {
                    send_msg(
                        tx,
                        Message::Input {
                            input,
                            kind: state.kind,
                        },
                    );
                }
            }
            SelectStartEvent::None | SelectStartEvent::SwallowRelease => {}
        }
        return;
    }
    for (input, pressed) in transitions {
        match (input, pressed) {
            (GamepadInput::Guide, true) => guide.press(ix, Instant::now()),
            (GamepadInput::Guide, false) => {
                if guide.release(ix, Instant::now()) {
                    send_msg(
                        tx,
                        Message::Input {
                            input: GamepadInput::Guide,
                            kind: state.kind,
                        },
                    );
                }
            }
            (input, true) if input.is_directional() => {
                send_msg(
                    tx,
                    Message::Input {
                        input: repeater.press(input, Instant::now()),
                        kind: state.kind,
                    },
                );
            }
            (input, false) if input.is_directional() => repeater.release(input),
            (input, true) => send_msg(
                tx,
                Message::Input {
                    input,
                    kind: state.kind,
                },
            ),
            (_, false) => {}
        }
    }
}

impl GameDeviceState {
    pub(super) fn process_game_event(
        &mut self,
        ix: usize,
        ev: VirtualEvent,
        guide: &mut GuideTap,
        shared: &SharedConfig,
        tx: &UnboundedSender<Message>,
    ) -> Vec<VirtualEvent> {
        if ev.kind == EV_KEY && ev.value == 0 && self.swallow_releases.remove(&ev.code) {
            return Vec::new();
        }
        // Keep overlay-open triggers (`Select+Start`, `Guide` tap, `Guide` chords)
        // responsive even while the virtual pad owns EVIOCGRAB.
        if ev.kind == EV_KEY
            && (ev.value == 0 || ev.value == 1)
            && let Some(btn) = self.pad.resolve_button(ev.code)
        {
            match btn {
                PadButton::Select | PadButton::Start => {
                    match self.select_start.update(btn, ev.value == 1) {
                        SelectStartEvent::Triggered => {
                            // Release whichever partner button (`Select` or `Start`) was
                            // already pressed before the chord completed so the game never
                            // sees a stuck button if overlay diversion does not activate.
                            // `SelectStartChord` itself returns `SwallowRelease` for both
                            // releases, so we must NOT insert into `swallow_releases`
                            // (which would bypass `select_start.update(..., false)`).
                            let release = self
                                .mapper
                                .release_physical_buttons(&[PadButton::Select, PadButton::Start]);
                            send_msg(tx, Message::BackStart);
                            return release;
                        }
                        SelectStartEvent::SwallowRelease => return Vec::new(),
                        SelectStartEvent::None | SelectStartEvent::SingleTap(_) => {}
                    }
                }
                PadButton::Guide => {
                    if ev.value == 1 {
                        self.guide_held = true;
                        self.chord_fired = false;
                        guide.press(ix, Instant::now());
                    } else {
                        self.guide_held = false;
                        let fired = std::mem::take(&mut self.chord_fired);
                        if guide.release(ix, Instant::now()) && !fired {
                            send_msg(
                                tx,
                                Message::Input {
                                    input: GamepadInput::Guide,
                                    kind: self.kind,
                                },
                            );
                        }
                    }
                    // Consume Guide so Irori's overlay/chord trigger never leaks BTN_MODE to the game.
                    return Vec::new();
                }
                other if self.guide_held && ev.value == 1 => {
                    if let Some(chord) = Chord::of(other, shared.chords()) {
                        self.chord_fired = true;
                        self.swallow_releases.insert(ev.code);
                        send_msg(tx, Message::Chord(chord));
                        return Vec::new();
                    }
                }
                _ => {}
            }
        }
        self.mapper.map_event(ev.kind, ev.code, ev.value)
    }
}

fn handle_game_event(
    ix: usize,
    state: &mut GameDeviceState,
    ev: &libc::input_event,
    guide: &mut GuideTap,
    shared: &SharedConfig,
    tx: &UnboundedSender<Message>,
    virtual_pad: &VirtualXboxPad,
) {
    let mapped = state.process_game_event(
        ix,
        VirtualEvent::new(ev.type_, ev.code, ev.value),
        guide,
        shared,
        tx,
    );
    virtual_pad.emit(&mapped);
}

struct LoopCtx {
    virtual_pad: VirtualXboxPad,
    held: Vec<PhysicalDevice>,
    stop_read: OwnedFd,
    wake_read: OwnedFd,
    control: Arc<DiversionControl>,
    owner: Arc<dyn ExternalGrabOwner>,
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    router: Arc<InGameInputRouter>,
}

fn run_loop(ctx: LoopCtx) {
    let LoopCtx {
        virtual_pad,
        mut held,
        stop_read,
        wake_read,
        control,
        owner,
        shared,
        tx,
        router,
    } = ctx;
    let (initial, interval) = shared.timing();
    let mut repeater = Repeater::new(initial, interval);
    let mut guide = GuideTap::default();
    let mut diverted = control.diverted.load(Ordering::Acquire);
    // SAFETY: `libc::input_event` is plain integers; zeroed array is valid.
    let mut events: [libc::input_event; 64] = unsafe { std::mem::zeroed() };

    loop {
        let mut fds: Vec<libc::pollfd> = [&stop_read, &wake_read]
            .into_iter()
            .chain(held.iter().map(|h| &h.fd))
            .map(|fd| libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let timeout = if diverted {
            repeater.deadline().map_or(-1, |d| {
                let ms = d.saturating_duration_since(Instant::now()).as_millis();
                libc::c_int::try_from(ms).unwrap_or(libc::c_int::MAX)
            })
        } else {
            -1
        };
        // SAFETY: `fds` has `fds.len()` initialized `pollfd` entries.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            tracing::warn!("virtual Xbox 360 pad poll error: {err}");
            break;
        }
        if fds[0].revents != 0 {
            break;
        }
        if fds[1].revents != 0 {
            drain_pipe(&wake_read);
            let next = control.diverted.load(Ordering::Acquire);
            if next != diverted {
                diverted = next;
                repeater.reset();
                guide = GuideTap::default();
                if diverted {
                    for dev in &mut held {
                        let neutral = dev.state.mapper.neutralize_events();
                        virtual_pad.emit(&neutral);
                        dev.state.diverted_keys.clear();
                        dev.state.guide_held = false;
                        dev.state.chord_fired = false;
                    }
                } else {
                    for dev in &mut held {
                        dev.state
                            .swallow_releases
                            .extend(std::mem::take(&mut dev.state.diverted_keys));
                    }
                }
            }
        }
        let mut gone = Vec::new();
        for (ix, entry) in fds.iter().enumerate().skip(2) {
            if entry.revents == 0 {
                continue;
            }
            let dev_idx = ix - 2;
            if entry.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                gone.push(dev_idx);
                continue;
            }
            let device = &mut held[dev_idx];
            // SAFETY: `events` is a writable buffer of `size_of_val(&events)` bytes.
            let read = unsafe {
                libc::read(
                    device.fd.as_raw_fd(),
                    events.as_mut_ptr().cast(),
                    std::mem::size_of_val(&events),
                )
            };
            if read <= 0 {
                continue;
            }
            let count = read as usize / std::mem::size_of::<libc::input_event>();
            for ev in &events[..count] {
                if diverted {
                    handle_diverted_event(
                        dev_idx,
                        &mut device.state,
                        ev,
                        &mut repeater,
                        &mut guide,
                        &tx,
                    );
                } else {
                    handle_game_event(
                        dev_idx,
                        &mut device.state,
                        ev,
                        &mut guide,
                        &shared,
                        &tx,
                        &virtual_pad,
                    );
                }
            }
        }
        for ix in gone.into_iter().rev() {
            let mut dev = held.remove(ix);
            let neutral = dev.state.mapper.neutralize_events();
            virtual_pad.emit(&neutral);
        }
        if held.is_empty() {
            break;
        }
        if diverted && let Some(input) = repeater.poll(Instant::now()) {
            let kind = held.first().map(|h| h.state.kind).unwrap_or_default();
            send_msg(&tx, Message::Input { input, kind });
        }
    }
    for dev in &mut held {
        let neutral = dev.state.mapper.neutralize_events();
        virtual_pad.emit(&neutral);
        // SAFETY: `EVIOCGRAB` with 0 releases the grab on this open evdev fd.
        unsafe {
            libc::ioctl(dev.fd.as_raw_fd(), EVIOCGRAB as _, UNGRAB);
        }
    }
    drop(held);
    drop(virtual_pad);
    // Unregister after physical grabs are released so local `Grab` can resume cleanly
    // even if the thread exited early because physical controllers disconnected.
    router.unregister_external_owner_if(&owner);
}
