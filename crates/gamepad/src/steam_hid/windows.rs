//! Windows raw HID transport worker for Valve Steam Controllers via
//! `windows-sys` (`SetupDiGetClassDevsW`, overlapped `ReadFile`,
//! `HidD_SetFeature`, and `SendInput`). Zero `hidapi`, zero new C libraries.

#![expect(
    unsafe_code,
    reason = "Windows SetupDi/HID device enumeration, overlapped ReadFile, HidD_SetFeature, and SendInput FFI"
)]

mod io;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use irori_steam_controller::{
    ControllerMode, FEATURE_REPORT_LEN, FocusEvent, FocusPolicy, HapticPad, HapticPulse, ImuFlags,
    InputPacket, MouseDelta, PresetId, SteamControllerConfig, SteamControllerProfile,
    TransportKind, builtin_profile, decode_ble_report, decode_input_report, encode_haptic_pulse,
};
use parking_lot::{Mutex, RwLock};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent};

use super::sysfs::SteamHidDiagnostic;
use super::{DaemonCommand, SteamHidStatus};
use crate::dsu::has_active_subscribers;
use crate::dsu::protocol::ImuSample;

pub(super) use io::probe_windows_diagnostic;
use io::{
    OpenWinSteamDevice, OwnedHandle, WinReadOutcome, enumerate_steam_devices, poll_win_event,
    send_windows_mouse,
};

pub(super) struct WindowsSteamWorker {
    stop_flag: Arc<AtomicBool>,
    wake_event: Arc<OwnedHandle>,
    cmd_queue: Arc<Mutex<Vec<DaemonCommand>>>,
    thread: Option<JoinHandle<()>>,
}

impl WindowsSteamWorker {
    pub(super) fn spawn(
        config: SteamControllerConfig,
        status: Arc<RwLock<SteamHidStatus>>,
    ) -> Option<Self> {
        // SAFETY: creates a manual-reset unnamed Win32 event object.
        let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if ev.is_null() {
            return None;
        }
        let wake_event = Arc::new(OwnedHandle(ev));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let cmd_queue = Arc::new(Mutex::new(Vec::new()));

        let wake_c = Arc::clone(&wake_event);
        let stop_c = Arc::clone(&stop_flag);
        let queue_c = Arc::clone(&cmd_queue);
        let thread = std::thread::Builder::new()
            .name("irori-steam-hid-win".into())
            .spawn(move || run_windows_worker(wake_c, stop_c, queue_c, config, status))
            .ok()?;

        Some(Self {
            stop_flag,
            wake_event,
            cmd_queue,
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, cmd: DaemonCommand) {
        self.cmd_queue.lock().push(cmd);
        // SAFETY: signals valid manual-reset event handle.
        unsafe {
            SetEvent(self.wake_event.0);
        }
    }
}

impl Drop for WindowsSteamWorker {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        // SAFETY: wakes worker thread from `WaitForMultipleObjects`.
        unsafe {
            SetEvent(self.wake_event.0);
        }
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            tracing::warn!("Windows Steam Controller HID worker panicked");
        }
    }
}

fn run_windows_worker(
    wake_event: Arc<OwnedHandle>,
    stop_flag: Arc<AtomicBool>,
    cmd_queue: Arc<Mutex<Vec<DaemonCommand>>>,
    mut config: SteamControllerConfig,
    status: Arc<RwLock<SteamHidStatus>>,
) {
    let mut policy = FocusPolicy::new(config.desktop_switch_mode);
    let mut active_game_key: Option<String> = None;
    let mut profile: SteamControllerProfile = config.resolve_profile(None);
    let desktop_profile = builtin_profile(PresetId::DesktopMouse);
    let mut devices = enumerate_steam_devices();
    let mut prev_mouse_btns = (false, false, false);
    let started = Instant::now();
    let mut last_tick = started;

    // SAFETY: creates a manual-reset event for overlapped HID reads.
    let raw_read_ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if raw_read_ev.is_null() {
        return;
    }
    let read_event = OwnedHandle(raw_read_ev);

    if policy.mode() == ControllerMode::DesktopVirtualMouse {
        for dev in &mut devices {
            dev.apply_lizard_disable(ImuFlags::OFF);
        }
    }
    update_win_status(&status, &devices, policy.mode(), &profile.id, true);

    while !stop_flag.load(Ordering::Acquire) {
        let wait_ms = if policy.mode() != ControllerMode::HardwareLizard
            && devices.iter().any(|d| d.mapper.has_active_inertia())
        {
            8
        } else {
            INFINITE
        };
        let mut read_buf = [0u8; FEATURE_REPORT_LEN];
        let dev_handle = devices.first().map(|d| d.handle.0);
        let outcome = poll_win_event(
            wake_event.0,
            read_event.0,
            dev_handle,
            wait_ms,
            &mut read_buf,
        );

        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        let now = Instant::now();
        let dt = now.saturating_duration_since(last_tick).as_secs_f32();
        last_tick = now;

        match outcome {
            WinReadOutcome::CommandWake => {
                // SAFETY: resets wake event before draining queued commands.
                unsafe {
                    ResetEvent(wake_event.0);
                }
                let cmds = std::mem::take(&mut *cmd_queue.lock());
                for cmd in cmds {
                    handle_win_command(
                        cmd,
                        &mut config,
                        &mut policy,
                        &mut active_game_key,
                        &mut profile,
                        &mut devices,
                        &mut prev_mouse_btns,
                    );
                }
                update_win_status(&status, &devices, policy.mode(), &profile.id, true);
            }
            WinReadOutcome::Disconnected => {
                if !devices.is_empty() {
                    devices.remove(0);
                }
                send_windows_mouse(&mut prev_mouse_btns, MouseDelta::default());
                update_win_status(&status, &devices, policy.mode(), &profile.id, true);
            }
            WinReadOutcome::Packet(bytes) => {
                let slice = &read_buf[..bytes.min(read_buf.len())];
                let mut fctx = WinFrameCtx {
                    mode: policy.mode(),
                    game_profile: &profile,
                    desktop_profile: &desktop_profile,
                    dt,
                    elapsed_us: started.elapsed().as_micros() as u64,
                    prev_mouse_btns: &mut prev_mouse_btns,
                };
                if apply_win_packet_or_inertia(&mut devices, Some(slice), &mut fctx) {
                    let tr = policy.handle(FocusEvent::UserChordToggle);
                    apply_win_transition(tr, &profile, &mut devices, &mut prev_mouse_btns);
                    for dev in &devices {
                        dev.set_feature(&encode_haptic_pulse(HapticPulse::confirm(
                            HapticPad::Right,
                        )));
                    }
                    update_win_status(&status, &devices, policy.mode(), &profile.id, true);
                }
            }
            WinReadOutcome::InertiaTick => {
                let mut fctx = WinFrameCtx {
                    mode: policy.mode(),
                    game_profile: &profile,
                    desktop_profile: &desktop_profile,
                    dt,
                    elapsed_us: started.elapsed().as_micros() as u64,
                    prev_mouse_btns: &mut prev_mouse_btns,
                };
                drop(apply_win_packet_or_inertia(&mut devices, None, &mut fctx));
            }
        }
    }

    send_windows_mouse(&mut prev_mouse_btns, MouseDelta::default());
    for dev in &mut devices {
        dev.apply_lizard_enable();
        dev.dsu_handle = None;
    }
    update_win_status(
        &status,
        &[],
        ControllerMode::HardwareLizard,
        &profile.id,
        false,
    );
}

struct WinFrameCtx<'a> {
    mode: ControllerMode,
    game_profile: &'a SteamControllerProfile,
    desktop_profile: &'a SteamControllerProfile,
    dt: f32,
    elapsed_us: u64,
    prev_mouse_btns: &'a mut (bool, bool, bool),
}

fn apply_win_packet_or_inertia(
    devices: &mut [OpenWinSteamDevice],
    packet: Option<&[u8]>,
    ctx: &mut WinFrameCtx<'_>,
) -> bool {
    let Some(dev) = devices.first_mut() else {
        return false;
    };
    let updated = if let Some(slice) = packet {
        if dev.transport == TransportKind::BluetoothLe {
            decode_ble_report(slice, &dev.state)
                .map(|(_, s)| dev.state = s)
                .is_some()
        } else {
            match decode_input_report(slice, &dev.state) {
                Some(InputPacket::State(s)) => {
                    dev.state = s;
                    true
                }
                Some(InputPacket::Idle {
                    battery_mv,
                    battery_percent,
                }) => {
                    dev.state.battery_mv = Some(battery_mv);
                    dev.state.battery_percent = Some(battery_percent);
                    false
                }
                _ => false,
            }
        }
    } else {
        false
    };

    if updated && dev.take_chord_edge() {
        return true;
    }

    let dsu_sub = has_active_subscribers();
    dev.sync_imu(
        ctx.mode == ControllerMode::InGame && (ctx.game_profile.gyro.needs_imu_stream() || dsu_sub),
    );

    if ctx.mode != ControllerMode::HardwareLizard && (updated || dev.mapper.has_active_inertia()) {
        let active_prof = if ctx.mode == ControllerMode::DesktopVirtualMouse {
            ctx.desktop_profile
        } else {
            ctx.game_profile
        };
        let mapped = dev.mapper.update(&dev.state, active_prof, ctx.dt, dsu_sub);
        for h in &mapped.haptics {
            dev.set_feature(&encode_haptic_pulse(*h));
        }
        if let (Some(h), Some(imu)) = (&dev.dsu_handle, mapped.dsu_imu) {
            h.publish_sample(ImuSample {
                accel_g: imu.accel_g,
                gyro_dps: imu.gyro_dps,
                timestamp_us: ctx.elapsed_us,
            });
        }
        send_windows_mouse(ctx.prev_mouse_btns, mapped.mouse);
    }
    false
}

fn handle_win_command(
    cmd: DaemonCommand,
    config: &mut SteamControllerConfig,
    policy: &mut FocusPolicy,
    active_game_key: &mut Option<String>,
    profile: &mut SteamControllerProfile,
    devices: &mut Vec<OpenWinSteamDevice>,
    prev_mouse_btns: &mut (bool, bool, bool),
) {
    match cmd {
        DaemonCommand::UpdateConfig(next) => {
            let tr = policy.set_desktop_mode(next.desktop_switch_mode);
            *config = next;
            *profile = config.resolve_profile(active_game_key.as_deref());
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::StartGame { game_key } => {
            *active_game_key = Some(game_key);
            *profile = config.resolve_profile(active_game_key.as_deref());
            if devices.is_empty() {
                *devices = enumerate_steam_devices();
            }
            let tr = policy.handle(FocusEvent::GameStarted);
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::EndGame => {
            *active_game_key = None;
            *profile = config.resolve_profile(None);
            let tr = policy.handle(FocusEvent::GameExited);
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::GameFocusChanged(focused) => {
            let ev = if focused {
                FocusEvent::GameFocusGained
            } else {
                FocusEvent::GameFocusLost
            };
            let tr = policy.handle(ev);
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::OverlayLeaseChanged(active) => {
            let ev = if active {
                FocusEvent::OverlayLeaseAcquired
            } else {
                FocusEvent::OverlayLeaseReleased
            };
            let tr = policy.handle(ev);
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::ToggleDesktopMode => {
            let tr = policy.handle(FocusEvent::UserChordToggle);
            apply_win_transition(tr, profile, devices, prev_mouse_btns);
        }
        DaemonCommand::TriggerHaptic { left } => {
            let pad = if left {
                HapticPad::Left
            } else {
                HapticPad::Right
            };
            for dev in devices.iter() {
                dev.set_feature(&encode_haptic_pulse(HapticPulse::confirm(pad)));
            }
        }
        DaemonCommand::Reprobe => {
            if devices.is_empty() {
                *devices = enumerate_steam_devices();
            }
        }
    }
}

fn apply_win_transition(
    tr: irori_steam_controller::ModeTransition,
    profile: &SteamControllerProfile,
    devices: &mut [OpenWinSteamDevice],
    prev_mouse_btns: &mut (bool, bool, bool),
) {
    if tr.neutralize_virtual_outputs {
        send_windows_mouse(prev_mouse_btns, MouseDelta::default());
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

fn update_win_status(
    status: &RwLock<SteamHidStatus>,
    devices: &[OpenWinSteamDevice],
    mode: ControllerMode,
    profile_id: &str,
    running: bool,
) {
    let mut st = status.write();
    st.running = running;
    st.connected_count = devices.len();
    st.transport = devices.first().map(|d| d.transport);
    st.battery_percent = devices.first().and_then(|d| d.state.battery_percent);
    st.mode = mode;
    st.active_profile_id = profile_id.to_owned();
    st.diagnostic = if devices.is_empty() {
        SteamHidDiagnostic::NoDevice
    } else {
        SteamHidDiagnostic::Ready
    };
    st.owned_hidraw_paths.clear();
}
