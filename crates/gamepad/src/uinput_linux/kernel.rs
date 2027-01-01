//! Linux `/dev/uinput` ioctl setup, `EVIOCGRAB` ownership, and `poll` loop.

#![expect(
    unsafe_code,
    reason = "Linux uinput and evdev ioctl, pipe2, read/write, and poll FFI"
)]

mod ff;
mod hotplug;
mod shortcuts;
use ff::FfRelay;
pub(crate) use hotplug::{Hotplug, Target};
use hotplug::{PhysicalDevice, Remaps, reconcile};

pub(super) fn check_uinput_access() -> super::UinputStatus {
    let path = super::UINPUT_DEVICE_PATH;
    if !std::path::Path::new(path).exists() {
        return super::classify_uinput_probe(path, false, Some(std::io::ErrorKind::NotFound));
    }
    let Ok(c_path) = std::ffi::CString::new(path) else {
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
        unsafe { libc::close(raw) };
        super::classify_uinput_probe(path, true, None)
    } else {
        super::classify_uinput_probe(path, true, Some(std::io::Error::last_os_error().kind()))
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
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
    pub(super) fn create(ff_bits: u128) -> std::io::Result<Self> {
        let c_path = CString::new(UINPUT_DEVICE_PATH)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad path"))?;
        // O_RDWR lets the pad thread read FF requests (`EV_UINPUT`/`EV_FF`)
        // from the same descriptor it writes input events to.
        // SAFETY: `c_path` is a NUL-terminated path and flags are plain constants.
        let raw = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `raw` was opened exclusively by this call.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut pad = Self { fd, created: false };
        pad.configure_xbox360(ff_bits)?;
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

    fn configure_xbox360(&self, ff_bits: u128) -> std::io::Result<()> {
        for ev in [EV_SYN, EV_KEY, EV_ABS, ff::EV_FF] {
            self.ioctl_int(UI_SET_EVBIT, libc::c_int::from(ev))?;
        }
        for code in ff::advertised_ff_bits(ff_bits) {
            self.ioctl_int(ff::UI_SET_FFBIT, libc::c_int::from(code))?;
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
            ff_effects_max: ff::FF_EFFECTS_MAX,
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
        self.wake();
    }
}

impl DiversionControl {
    fn wake(&self) {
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
    pub guide_focus: Option<u64>,
    pub private_axes: BTreeMap<u16, i32>,
}

pub(super) fn start_session(
    router: Arc<InGameInputRouter>,
    remaps: &BTreeMap<String, BTreeMap<String, String>>,
) -> Option<VirtualXboxPadSession> {
    if router.shared().devices.lock().is_empty() {
        return None;
    }
    let ff_paths: Vec<std::path::PathBuf> = router
        .shared()
        .devices
        .lock()
        .iter()
        .map(|device| device.path.clone())
        .collect();
    let ff_bits = ff::probe_paths_ff_bits(&ff_paths);
    let virtual_pad = match VirtualXboxPad::create(ff_bits) {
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
    let mut held = Vec::new();
    let shared = router.shared();
    let targets = shared.uinput.subscribe(&control);
    let pending = reconcile(&mut held, targets, remaps, shared, &virtual_pad, true);
    if held.is_empty() && !pending {
        shared.uinput.unsubscribe(&control);
        router.unregister_external_owner_if(&owner_dyn);
        return None;
    }
    let thread_router = Arc::clone(&router);
    let ctx = LoopCtx {
        remaps: remaps.clone(),
        virtual_pad,
        held,
        stop_read,
        wake_read,
        control: Arc::clone(&control),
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
            shared.uinput.unsubscribe(&control);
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
    send: impl Fn(Message),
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
            SelectStartEvent::Triggered => send(Message::BackStart),
            SelectStartEvent::SingleTap(tap_btn) => {
                if let Some(input) = crate::bindings::input(tap_btn, state.kind) {
                    send(Message::Input {
                        input,
                        kind: state.kind,
                    });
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
                    send(Message::Input {
                        input: GamepadInput::Guide,
                        kind: state.kind,
                    });
                }
            }
            (input, true) if input.is_directional() => {
                send(Message::Input {
                    input: repeater.press(input, Instant::now()),
                    kind: state.kind,
                });
            }
            (input, false) if input.is_directional() => repeater.release(input),
            (input, true) => send(Message::Input {
                input,
                kind: state.kind,
            }),
            (_, false) => {}
        }
    }
}

struct LoopCtx {
    remaps: Remaps,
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
        remaps,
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
    let mut ff_relay = FfRelay::default();
    let mut epoch = shared.capture.current();
    let mut diverted = control.diverted.load(Ordering::Acquire);
    // SAFETY: `libc::input_event` is plain integers; zeroed array is valid.
    let mut events: [libc::input_event; 64] = unsafe { std::mem::zeroed() };
    let mut fds: Vec<libc::pollfd> = Vec::with_capacity(2 + held.len());
    let mut gone: Vec<usize> = Vec::new();

    loop {
        fds.clear();
        fds.extend(
            [&stop_read, &wake_read, &virtual_pad.fd]
                .into_iter()
                .chain(held.iter().map(|h| &h.fd))
                .map(|fd| libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                }),
        );
        let timeout = if diverted {
            held.iter()
                .filter_map(|d| d.repeat.deadline())
                .min()
                .map_or(-1, |d| {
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
        if fds.first().is_some_and(|entry| entry.revents != 0) {
            break;
        }
        if fds.get(1).is_some_and(|entry| entry.revents != 0) {
            drain_pipe(&wake_read);
            let next = control.diverted.load(Ordering::Acquire);
            let generation = shared.capture.current();
            if next != diverted || epoch != generation {
                diverted = next;
                epoch = generation;
                for dev in &mut held {
                    dev.transfer(diverted, &virtual_pad);
                }
            }
            let Some(targets) = shared.uinput.current(&control) else {
                break;
            };
            reconcile(&mut held, targets, &remaps, &shared, &virtual_pad, false);
            ff_relay.sync_devices(&mut held);
            // Rebuild poll entries before indexing the new set of fds.
            continue;
        }
        if let Some(entry) = fds.get(2)
            && entry.revents != 0
        {
            if entry.revents & libc::POLLIN != 0 {
                ff_relay.process(&virtual_pad, &mut held);
            }
            if entry.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                tracing::debug!("virtual Xbox 360 pad fd closed during poll");
                break;
            }
        }
        gone.clear();
        for (ix, entry) in fds.iter().enumerate().skip(3) {
            if entry.revents == 0 {
                continue;
            }
            let dev_idx = ix - 3;
            if entry.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                gone.push(dev_idx);
                continue;
            }
            let Some(device) = held.get_mut(dev_idx) else {
                continue;
            };
            if device.token.strong_count() == 0 {
                gone.push(dev_idx);
                continue;
            }
            // SAFETY: `events` is a writable buffer of `size_of_val(&events)` bytes.
            let read = unsafe {
                libc::read(
                    device.fd.as_raw_fd(),
                    events.as_mut_ptr().cast(),
                    std::mem::size_of_val(&events),
                )
            };
            if read <= 0 {
                if read == 0
                    || !matches!(
                        std::io::Error::last_os_error().kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    )
                {
                    gone.push(dev_idx);
                }
                continue;
            }
            let count = read as usize / std::mem::size_of::<libc::input_event>();
            for ev in events.iter().take(count) {
                if epoch != shared.capture.current() || device.token.strong_count() == 0 {
                    break;
                }
                device.process(ev, diverted, epoch, &shared, &tx, &virtual_pad);
            }
        }
        for ix in gone.drain(..).rev() {
            let mut dev = held.remove(ix);
            dev.cleanup_ff();
            let neutral = dev.state.mapper.neutralize_events();
            virtual_pad.emit(&neutral);
        }
        if diverted {
            for device in &mut held {
                if let Some(input) = device.repeat.poll(Instant::now()) {
                    let message = Message::Input {
                        input,
                        kind: device.state.kind,
                    };
                    send_msg(
                        &tx,
                        shared.capture.guard(device.token.clone(), epoch, message),
                    );
                }
            }
        }
    }
    for dev in &mut held {
        dev.cleanup_ff();
        let neutral = dev.state.mapper.neutralize_events();
        virtual_pad.emit(&neutral);
        // SAFETY: `EVIOCGRAB` with 0 releases the grab on this open evdev fd.
        unsafe {
            libc::ioctl(dev.fd.as_raw_fd(), EVIOCGRAB as _, UNGRAB);
        }
    }
    drop(held);
    drop(virtual_pad);
    shared.uinput.unsubscribe(&control);
    // Unregister after physical grabs are released so local `Grab` can resume cleanly
    // even if the thread exited early because physical controllers disconnected.
    router.unregister_external_owner_if(&owner);
}
