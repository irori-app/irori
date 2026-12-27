//! Linux raw `/dev/hidraw*` transport for Valve Steam Controllers (wired
//! `0x1102`, wireless dongle `0x1142`, and BLE `0x1106`).
//!
//! Uses `libc` exclusively (zero `hidapi`, zero new C libraries), blocks in
//! `libc::poll` when idle (0% idle CPU), coordinates overlay leases via
//! [`crate::InGameInputRouter`], forwards 6-DoF IMU samples to
//! [`crate::dsu::DsuServer`] only while subscribed, and unconditionally
//! restores hardware lizard mode on desktop switch, exit, or drop.

#![expect(
    unsafe_code,
    reason = "Linux hidraw open, HIDIOCSFEATURE ioctl, pipe2, read/write, and poll FFI"
)]

use std::ffi::CString;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use futures::channel::mpsc::UnboundedSender;
use irori_steam_controller::{
    Buttons, ControllerMode, FEATURE_REPORT_LEN, FocusEvent, FocusPolicy, HapticPad, HapticPulse,
    ImuFlags, InputPacket, PresetId, SteamControllerConfig, SteamControllerMapper,
    SteamControllerProfile, SteamControllerState, TransportKind, builtin_profile,
    decode_ble_report, decode_input_report, encode_dongle_wireless_state_query,
    encode_haptic_pulse, encode_imu_mode, encode_lizard_disable_batch, encode_lizard_enable_batch,
};
use parking_lot::{Mutex, RwLock};

use super::sysfs::{SteamHidDeviceInfo, classify_devices, probe_host_hidraw};
use super::virtual_mouse_linux::SteamVirtualOutputs;
use super::{DaemonCommand, SteamHidStatus};
use crate::dsu::imu_linux::synthetic_mac;
use crate::dsu::protocol::{
    BatteryStatus, ConnectionType, DeviceModel, ImuSample, SlotInfo, SlotState,
};
use crate::dsu::{ExternalImuHandle, has_active_subscribers, register_external_imu};
use crate::grab::{ExternalGrabOwner, InGameInputRouter};
use crate::input::{ControllerKind, PadButton};
use crate::reader::Message;

/// `_IOWR('H', 0x06, 65)` for 65-byte HID feature report transmission.
const HIDIOCSFEATURE_65: u64 = 0xC041_4806;

fn pipe_nonblock() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has space for two descriptors populated by `pipe2`.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        tracing::warn!(
            "creating Steam Controller worker pipe: {}",
            std::io::Error::last_os_error()
        );
        return None;
    }
    // SAFETY: `pipe2` succeeded so both file descriptors are uniquely owned.
    Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn write_wake(fd: &OwnedFd) {
    let byte = 1u8;
    // SAFETY: `fd` is a valid non-blocking pipe write end.
    let res = unsafe { libc::write(fd.as_raw_fd(), (&byte as *const u8).cast(), 1) };
    if res < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::WouldBlock {
            tracing::debug!("waking Steam Controller pipe: {err}");
        }
    }
}

fn drain_pipe(fd: &OwnedFd) {
    let mut buf = [0u8; 64];
    loop {
        // SAFETY: `buf` is a writable 64-byte slice on a non-blocking pipe read end.
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

fn open_hidraw(path: &Path) -> Option<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c_path` is a NUL-terminated path and open flags are plain constants.
    let raw = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        tracing::debug!(
            path = %path.display(),
            err = %std::io::Error::last_os_error(),
            "could not open Steam Controller hidraw node"
        );
        return None;
    }
    // SAFETY: `raw` is a newly opened descriptor owned exclusively here.
    Some(unsafe { OwnedFd::from_raw_fd(raw) })
}

fn send_feature_report(fd: &OwnedFd, report: &[u8; FEATURE_REPORT_LEN]) -> bool {
    let mut copy = *report;
    // SAFETY: `HIDIOCSFEATURE_65` reads/writes exactly 65 bytes from `copy`.
    let res = unsafe { libc::ioctl(fd.as_raw_fd(), HIDIOCSFEATURE_65 as _, copy.as_mut_ptr()) };
    if res < 0 {
        tracing::debug!(
            err = %std::io::Error::last_os_error(),
            cmd = format_args!("0x{:02x}", report[1]),
            "Steam Controller HIDIOCSFEATURE failed"
        );
        return false;
    }
    true
}

fn read_hidraw(fd: &OwnedFd, buf: &mut [u8]) -> isize {
    // SAFETY: `buf` is a valid mutable byte slice of length `buf.len()`.
    unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) }
}

fn poll_fds(fds: &mut [libc::pollfd], timeout_ms: libc::c_int) -> libc::c_int {
    // SAFETY: `fds` is a valid mutable slice of initialized `pollfd` entries.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) }
}

struct OverlayDivertState {
    tx: Option<UnboundedSender<Message>>,
    wake: Arc<OwnedFd>,
    cmd_queue: Arc<Mutex<Vec<DaemonCommand>>>,
}

impl ExternalGrabOwner for OverlayDivertState {
    fn set_overlay_diversion(&self, diverted: bool) {
        self.cmd_queue
            .lock()
            .push(DaemonCommand::OverlayLeaseChanged(diverted));
        write_wake(&self.wake);
    }
}

struct OpenSteamDevice {
    info: SteamHidDeviceInfo,
    fd: OwnedFd,
    state: SteamControllerState,
    prev_overlay_buttons: Buttons,
    prev_chord_held: bool,
    mapper: SteamControllerMapper,
    imu_enabled: bool,
    dsu_handle: Option<ExternalImuHandle>,
}

impl OpenSteamDevice {
    fn open(info: SteamHidDeviceInfo, slot_ix: u8) -> Option<Self> {
        let fd = open_hidraw(&info.dev_path)?;
        if info.transport == TransportKind::WirelessDongle {
            let query = encode_dongle_wireless_state_query();
            send_feature_report(&fd, &query);
        }
        let connection = match info.transport {
            TransportKind::BluetoothLe => ConnectionType::Bluetooth,
            TransportKind::WiredUsb | TransportKind::WirelessDongle => ConnectionType::Usb,
        };
        let slot_info = SlotInfo {
            slot: slot_ix,
            state: SlotState::Connected,
            model: DeviceModel::FullGyro,
            connection,
            mac: synthetic_mac(info.vendor, info.product, slot_ix),
            battery: BatteryStatus::Full,
            name: "Steam Controller".to_owned(),
        };
        let dsu_handle = Some(register_external_imu(slot_info));
        Some(Self {
            info,
            fd,
            state: SteamControllerState::default(),
            prev_overlay_buttons: Buttons::default(),
            prev_chord_held: false,
            mapper: SteamControllerMapper::new(),
            imu_enabled: false,
            dsu_handle,
        })
    }

    fn take_chord_edge(&mut self) -> bool {
        let held = self.state.buttons.contains(Buttons::STEAM)
            && self.state.buttons.contains(Buttons::RIGHT_PAD_CLICK);
        let rising = held && !self.prev_chord_held;
        self.prev_chord_held = held;
        rising
    }

    fn apply_lizard_disable(&mut self, imu: ImuFlags) {
        for report in encode_lizard_disable_batch(imu) {
            send_feature_report(&self.fd, &report);
        }
        self.imu_enabled = imu != ImuFlags::OFF;
    }

    fn apply_lizard_enable(&mut self) {
        for report in encode_lizard_enable_batch() {
            send_feature_report(&self.fd, &report);
        }
        self.imu_enabled = false;
    }

    fn sync_imu(&mut self, want_imu: bool) {
        if self.imu_enabled == want_imu {
            return;
        }
        let flags = if want_imu {
            ImuFlags::ACCEL_AND_GYRO
        } else {
            ImuFlags::OFF
        };
        send_feature_report(&self.fd, &encode_imu_mode(flags));
        self.imu_enabled = want_imu;
    }

    fn send_haptic(&self, pulse: HapticPulse) {
        send_feature_report(&self.fd, &encode_haptic_pulse(pulse));
    }
}

/// Active Linux Steam Controller HID worker handle.
pub(super) struct LinuxSteamWorker {
    stop_flag: Arc<AtomicBool>,
    stop_write: Option<OwnedFd>,
    cmd_write: Arc<OwnedFd>,
    cmd_queue: Arc<Mutex<Vec<DaemonCommand>>>,
    router: Option<Arc<InGameInputRouter>>,
    overlay_owner: Option<Arc<dyn ExternalGrabOwner>>,
    thread: Option<JoinHandle<()>>,
}

impl LinuxSteamWorker {
    pub(super) fn spawn(
        config: SteamControllerConfig,
        status: Arc<RwLock<SteamHidStatus>>,
    ) -> Option<Self> {
        let (stop_read, stop_write) = pipe_nonblock()?;
        let (cmd_read, cmd_write) = pipe_nonblock()?;
        let cmd_write = Arc::new(cmd_write);
        let cmd_queue = Arc::new(Mutex::new(Vec::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let router = crate::input_router();
        let overlay = Arc::new(OverlayDivertState {
            tx: router.as_ref().map(|r| r.tx()),
            wake: Arc::clone(&cmd_write),
            cmd_queue: Arc::clone(&cmd_queue),
        });
        let overlay_owner: Option<Arc<dyn ExternalGrabOwner>> = router.as_ref().map(|r| {
            let dyn_owner: Arc<dyn ExternalGrabOwner> = overlay.clone();
            r.register_external_owner(Arc::clone(&dyn_owner));
            dyn_owner
        });

        let stop_c = Arc::clone(&stop_flag);
        let queue_c = Arc::clone(&cmd_queue);
        let overlay_c = Arc::clone(&overlay);
        let thread = std::thread::Builder::new()
            .name("irori-steam-hid".into())
            .spawn(move || {
                run_worker(
                    stop_read, cmd_read, stop_c, queue_c, overlay_c, config, status,
                );
            })
            .ok()?;

        Some(Self {
            stop_flag,
            stop_write: Some(stop_write),
            cmd_write,
            cmd_queue,
            router,
            overlay_owner,
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, cmd: DaemonCommand) {
        self.cmd_queue.lock().push(cmd);
        write_wake(&self.cmd_write);
    }
}

impl Drop for LinuxSteamWorker {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        drop(self.stop_write.take());
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            tracing::warn!("Linux Steam Controller HID worker panicked during shutdown");
        }
        if let (Some(router), Some(owner)) = (&self.router, &self.overlay_owner) {
            router.unregister_external_owner_if(owner);
        }
    }
}

fn run_worker(
    stop_read: OwnedFd,
    cmd_read: OwnedFd,
    stop_flag: Arc<AtomicBool>,
    cmd_queue: Arc<Mutex<Vec<DaemonCommand>>>,
    overlay: Arc<OverlayDivertState>,
    mut config: SteamControllerConfig,
    status: Arc<RwLock<SteamHidStatus>>,
) {
    let mut policy = FocusPolicy::new(config.desktop_switch_mode);
    let mut active_game_key: Option<String> = None;
    let mut profile = config.resolve_profile(None);
    let desktop_profile = builtin_profile(PresetId::DesktopMouse);
    let mut outputs = SteamVirtualOutputs::new();
    let mut devices = open_all_devices();
    if policy.mode() == ControllerMode::DesktopVirtualMouse {
        for dev in &mut devices {
            dev.apply_lizard_disable(ImuFlags::OFF);
        }
    }
    update_status(
        &status,
        &devices,
        policy.mode(),
        &profile.id,
        true,
        StatusRefresh::FullSysfs,
    );

    let started = Instant::now();
    let mut last_tick = started;
    let mut read_buf = [0u8; FEATURE_REPORT_LEN];
    let mut fds: Vec<libc::pollfd> = Vec::with_capacity(2 + devices.len());
    let mut disconnected: Vec<usize> = Vec::new();

    while !stop_flag.load(Ordering::Acquire) {
        fds.clear();
        fds.push(libc::pollfd {
            fd: stop_read.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        fds.push(libc::pollfd {
            fd: cmd_read.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        for dev in &devices {
            fds.push(libc::pollfd {
                fd: dev.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }

        let any_inertia = policy.mode() != ControllerMode::HardwareLizard
            && devices.iter().any(|d| d.mapper.has_active_inertia());
        let timeout_ms: libc::c_int = if any_inertia { 8 } else { -1 };

        let ready = poll_fds(&mut fds, timeout_ms);
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            tracing::warn!("Steam Controller hidraw poll error: {err}");
            break;
        }
        if fds[0].revents != 0 || stop_flag.load(Ordering::Acquire) {
            break;
        }

        let now = Instant::now();
        let dt = now.saturating_duration_since(last_tick).as_secs_f32();
        last_tick = now;

        if fds[1].revents != 0 {
            drain_pipe(&cmd_read);
            let pending: Vec<DaemonCommand> = std::mem::take(&mut *cmd_queue.lock());
            let mut needs_sysfs = false;
            let prev_len = devices.len();
            for cmd in pending {
                if matches!(cmd, DaemonCommand::Reprobe) {
                    needs_sysfs = true;
                }
                handle_command(
                    cmd,
                    &mut config,
                    &mut policy,
                    &mut active_game_key,
                    &mut profile,
                    &mut devices,
                    &mut outputs,
                );
            }
            let refresh = if needs_sysfs || devices.is_empty() || devices.len() != prev_len {
                StatusRefresh::FullSysfs
            } else {
                StatusRefresh::Fast
            };
            update_status(&status, &devices, policy.mode(), &profile.id, true, refresh);
            continue;
        }

        let dsu_sub = has_active_subscribers();
        let want_imu =
            policy.mode() == ControllerMode::InGame && (profile.gyro.needs_imu_stream() || dsu_sub);
        disconnected.clear();
        let mut chord_triggered = false;

        for (ix, entry) in fds.iter().enumerate().skip(2) {
            let dev_ix = ix - 2;
            let Some(dev) = devices.get_mut(dev_ix) else {
                continue;
            };
            if entry.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                disconnected.push(dev_ix);
                continue;
            }
            dev.sync_imu(want_imu);
            let mut got_packet = false;
            if entry.revents & libc::POLLIN != 0 {
                loop {
                    let n = read_hidraw(&dev.fd, &mut read_buf);
                    if n <= 0 {
                        break;
                    }
                    let slice = &read_buf[..n as usize];
                    got_packet |= apply_raw_report(dev, slice);
                }
            }
            if got_packet && dev.take_chord_edge() {
                chord_triggered = true;
                break;
            }
            if !got_packet && !dev.mapper.has_active_inertia() {
                continue;
            }
            let mut ctx = FrameCtx {
                mode: policy.mode(),
                game_profile: &profile,
                desktop_profile: &desktop_profile,
                outputs: &mut outputs,
                overlay: &overlay,
                dt,
                elapsed_us: started.elapsed().as_micros() as u64,
                dsu_sub,
            };
            process_device_frame(dev, &mut ctx);
        }

        if chord_triggered {
            let tr = policy.handle(FocusEvent::UserChordToggle);
            apply_transition(tr, &profile, &mut devices, &mut outputs);
            for dev in &devices {
                dev.send_haptic(HapticPulse::confirm(HapticPad::Right));
            }
            let refresh = if devices.is_empty() {
                StatusRefresh::FullSysfs
            } else {
                StatusRefresh::Fast
            };
            update_status(&status, &devices, policy.mode(), &profile.id, true, refresh);
        }

        if !disconnected.is_empty() {
            for ix in disconnected.drain(..).rev() {
                devices.remove(ix);
            }
            outputs.neutralize();
            update_status(
                &status,
                &devices,
                policy.mode(),
                &profile.id,
                true,
                StatusRefresh::FullSysfs,
            );
        }
    }

    // Always restore hardware lizard mode and neutralize virtual outputs on exit.
    outputs.destroy_pad();
    for dev in &mut devices {
        dev.apply_lizard_enable();
        dev.dsu_handle = None;
    }
    update_status(
        &status,
        &[],
        ControllerMode::HardwareLizard,
        &profile.id,
        false,
        StatusRefresh::FullSysfs,
    );
}

fn open_all_devices() -> Vec<OpenSteamDevice> {
    probe_host_hidraw()
        .into_iter()
        .filter(|d| d.readable && d.writable)
        .enumerate()
        .filter_map(|(ix, info)| OpenSteamDevice::open(info, ix as u8))
        .collect()
}

fn handle_command(
    cmd: DaemonCommand,
    config: &mut SteamControllerConfig,
    policy: &mut FocusPolicy,
    active_game_key: &mut Option<String>,
    profile: &mut SteamControllerProfile,
    devices: &mut Vec<OpenSteamDevice>,
    outputs: &mut SteamVirtualOutputs,
) {
    match cmd {
        DaemonCommand::UpdateConfig(next) => {
            let tr = policy.set_desktop_mode(next.desktop_switch_mode);
            *config = next;
            *profile = config.resolve_profile(active_game_key.as_deref());
            apply_transition(tr, profile, devices, outputs);
        }
        DaemonCommand::StartGame { game_key } => {
            *active_game_key = Some(game_key);
            *profile = config.resolve_profile(active_game_key.as_deref());
            if devices.is_empty() {
                *devices = open_all_devices();
            }
            let tr = policy.handle(FocusEvent::GameStarted);
            apply_transition(tr, profile, devices, outputs);
        }
        DaemonCommand::EndGame => {
            *active_game_key = None;
            *profile = config.resolve_profile(None);
            let tr = policy.handle(FocusEvent::GameExited);
            apply_transition(tr, profile, devices, outputs);
            outputs.destroy_pad();
        }
        DaemonCommand::GameFocusChanged(focused) => {
            let ev = if focused {
                FocusEvent::GameFocusGained
            } else {
                FocusEvent::GameFocusLost
            };
            let tr = policy.handle(ev);
            apply_transition(tr, profile, devices, outputs);
        }
        DaemonCommand::OverlayLeaseChanged(active) => {
            let ev = if active {
                FocusEvent::OverlayLeaseAcquired
            } else {
                FocusEvent::OverlayLeaseReleased
            };
            let tr = policy.handle(ev);
            apply_transition(tr, profile, devices, outputs);
        }
        DaemonCommand::ToggleDesktopMode => {
            let tr = policy.handle(FocusEvent::UserChordToggle);
            apply_transition(tr, profile, devices, outputs);
        }
        DaemonCommand::TriggerHaptic { left } => {
            let pad = if left {
                HapticPad::Left
            } else {
                HapticPad::Right
            };
            for dev in devices.iter() {
                dev.send_haptic(HapticPulse::confirm(pad));
            }
        }
        DaemonCommand::Reprobe => {
            if devices.is_empty() {
                *devices = open_all_devices();
            }
        }
    }
}

fn apply_transition(
    tr: irori_steam_controller::ModeTransition,
    profile: &SteamControllerProfile,
    devices: &mut [OpenSteamDevice],
    outputs: &mut SteamVirtualOutputs,
) {
    if tr.neutralize_virtual_outputs {
        outputs.neutralize();
        for dev in devices.iter_mut() {
            dev.mapper.reset();
        }
    }
    if tr.enable_hardware_lizard {
        for dev in devices.iter_mut() {
            dev.apply_lizard_enable();
        }
    } else if tr.disable_hardware_lizard {
        let imu = if tr.next == ControllerMode::InGame
            && (profile.gyro.needs_imu_stream() || has_active_subscribers())
        {
            ImuFlags::ACCEL_AND_GYRO
        } else {
            ImuFlags::OFF
        };
        for dev in devices.iter_mut() {
            dev.apply_lizard_disable(imu);
        }
    }
}

fn apply_raw_report(dev: &mut OpenSteamDevice, slice: &[u8]) -> bool {
    if dev.info.transport == TransportKind::BluetoothLe {
        if let Some((_, next)) = decode_ble_report(slice, &dev.state) {
            dev.state = next;
            return true;
        }
        return false;
    }
    match decode_input_report(slice, &dev.state) {
        Some(InputPacket::State(next)) => {
            dev.state = next;
            true
        }
        Some(InputPacket::Hotplug { connected }) => {
            dev.state.connected = connected;
            false
        }
        Some(InputPacket::Idle {
            battery_mv,
            battery_percent,
        }) => {
            dev.state.battery_mv = Some(battery_mv);
            dev.state.battery_percent = Some(battery_percent);
            false
        }
        Some(InputPacket::Ignored(_)) | None => false,
    }
}

struct FrameCtx<'a> {
    mode: ControllerMode,
    game_profile: &'a SteamControllerProfile,
    desktop_profile: &'a SteamControllerProfile,
    outputs: &'a mut SteamVirtualOutputs,
    overlay: &'a OverlayDivertState,
    dt: f32,
    elapsed_us: u64,
    dsu_sub: bool,
}

fn process_device_frame(dev: &mut OpenSteamDevice, ctx: &mut FrameCtx<'_>) {
    match ctx.mode {
        ControllerMode::HardwareLizard => {}
        ControllerMode::OverlayDiverted => {
            forward_overlay_buttons(dev, ctx.overlay);
        }
        ControllerMode::DesktopVirtualMouse => {
            let mapped = dev
                .mapper
                .update(&dev.state, ctx.desktop_profile, ctx.dt, false);
            for pulse in &mapped.haptics {
                dev.send_haptic(*pulse);
            }
            ctx.outputs.emit_desktop_mouse(&mapped);
        }
        ControllerMode::InGame => {
            let mapped = dev
                .mapper
                .update(&dev.state, ctx.game_profile, ctx.dt, ctx.dsu_sub);
            for pulse in &mapped.haptics {
                dev.send_haptic(*pulse);
            }
            if let (Some(handle), Some(imu)) = (&dev.dsu_handle, mapped.dsu_imu) {
                handle.publish_sample(ImuSample {
                    accel_g: imu.accel_g,
                    gyro_dps: imu.gyro_dps,
                    timestamp_us: ctx.elapsed_us,
                });
            }
            ctx.outputs.emit_game_output(&mapped);
        }
    }
}

fn forward_overlay_buttons(dev: &mut OpenSteamDevice, overlay: &OverlayDivertState) {
    let cur = dev.state.buttons;
    let prev = dev.prev_overlay_buttons;
    dev.prev_overlay_buttons = cur;

    let Some(tx) = overlay.tx.as_ref() else {
        return;
    };
    let pairs = [
        (Buttons::A, PadButton::South),
        (Buttons::B, PadButton::East),
        (Buttons::X, PadButton::West),
        (Buttons::Y, PadButton::North),
        (Buttons::LEFT_BUMPER, PadButton::LeftShoulder),
        (Buttons::RIGHT_BUMPER, PadButton::RightShoulder),
        (Buttons::BACK, PadButton::Select),
        (Buttons::START, PadButton::Start),
        (Buttons::STEAM, PadButton::Guide),
        (Buttons::DPAD_UP, PadButton::DPadUp),
        (Buttons::DPAD_DOWN, PadButton::DPadDown),
        (Buttons::DPAD_LEFT, PadButton::DPadLeft),
        (Buttons::DPAD_RIGHT, PadButton::DPadRight),
    ];
    for (mask, btn) in pairs {
        if cur.contains(mask)
            && !prev.contains(mask)
            && let Some(input) = crate::bindings::input(btn, ControllerKind::SteamController)
            && tx
                .unbounded_send(Message::Input {
                    input,
                    kind: ControllerKind::SteamController,
                })
                .is_err()
        {
            break;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusRefresh {
    /// Reuse existing diagnostic without re-scanning `/sys/class/hidraw` or
    /// re-opening `/dev/hidraw*` when the worker already owns active devices.
    Fast,
    /// Re-scan `/sys/class/hidraw` (startup, disconnect, explicit `Reprobe`,
    /// empty device set, or shutdown) so newly plugged or EACCES devices are
    /// never hidden.
    FullSysfs,
}

fn update_status(
    status: &RwLock<SteamHidStatus>,
    devices: &[OpenSteamDevice],
    mode: ControllerMode,
    profile_id: &str,
    running: bool,
    refresh: StatusRefresh,
) {
    let diagnostic = match refresh {
        StatusRefresh::FullSysfs => {
            let probed = probe_host_hidraw();
            Some(classify_devices(&probed))
        }
        StatusRefresh::Fast if devices.is_empty() => {
            let probed = probe_host_hidraw();
            Some(classify_devices(&probed))
        }
        StatusRefresh::Fast => None,
    };
    let owned_hidraw_paths: Vec<PathBuf> =
        devices.iter().map(|d| d.info.dev_path.clone()).collect();
    let first = devices.first();
    let mut st = status.write();
    st.running = running;
    st.connected_count = devices.len();
    st.transport = first.map(|d| d.info.transport);
    st.battery_percent = first.and_then(|d| d.state.battery_percent);
    st.mode = mode;
    st.active_profile_id = profile_id.to_owned();
    if let Some(diag) = diagnostic {
        st.diagnostic = diag;
    } else if !devices.is_empty() {
        st.diagnostic = super::sysfs::SteamHidDiagnostic::Ready;
    }
    st.owned_hidraw_paths = owned_hidraw_paths;
}
