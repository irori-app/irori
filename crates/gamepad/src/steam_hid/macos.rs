//! macOS raw HID transport for Valve Steam Controllers via already-locked
//! `objc2-io-kit` + `objc2-core-foundation` (`IOHIDManager`, `IOHIDDevice`,
//! `CFSet`). Sleeps on a `Condvar` at 0% idle CPU between lifecycle/config
//! commands and falls back cleanly to hardware lizard mode when macOS Input
//! Monitoring permission is absent or on shutdown.

#![expect(
    unsafe_code,
    reason = "macOS IOHIDManager device matching, IOHIDDevice::set_report, and CFSet::values FFI"
)]

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::thread::JoinHandle;

use irori_steam_controller::{
    ControllerMode, FEATURE_REPORT_LEN, FocusEvent, FocusPolicy, HapticPad, HapticPulse, ImuFlags,
    PID_BLE, PID_DONGLE, PID_WIRED, SteamControllerConfig, VALVE_VID, encode_haptic_pulse,
    encode_lizard_disable_batch, encode_lizard_enable_batch,
};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString};
use objc2_io_kit::{
    IOHIDDevice, IOHIDManager, IOHIDReportType, kIOHIDOptionsTypeNone, kIOReturnSuccess,
};
use parking_lot::{Condvar, Mutex, RwLock};

use super::sysfs::SteamHidDiagnostic;
use super::{DaemonCommand, SteamHidStatus};

struct OpenMacHidManager(CFRetained<IOHIDManager>);

impl Drop for OpenMacHidManager {
    fn drop(&mut self) {
        let ret = self.0.close(kIOHIDOptionsTypeNone);
        if ret != kIOReturnSuccess {
            tracing::debug!(ret, "closing macOS IOHIDManager");
        }
    }
}

fn matching_dictionaries() -> CFRetained<CFArray<CFDictionary>> {
    let vid_key = CFString::from_static_str("VendorID");
    let pid_key = CFString::from_static_str("ProductID");
    let vid = CFNumber::new_i32(i32::from(VALVE_VID));
    let dicts: Vec<CFRetained<CFDictionary<CFString, CFNumber>>> = [PID_WIRED, PID_DONGLE, PID_BLE]
        .into_iter()
        .map(|pid| {
            let pid_num = CFNumber::new_i32(i32::from(pid));
            CFDictionary::from_slices(&[&*vid_key, &*pid_key], &[&*vid, &*pid_num])
        })
        .collect();
    let refs: Vec<&CFDictionary> = dicts.iter().map(|d| d.as_opaque()).collect();
    CFArray::from_objects(&refs)
}

fn open_manager() -> Option<OpenMacHidManager> {
    let mgr = IOHIDManager::new(None, kIOHIDOptionsTypeNone);
    let matches = matching_dictionaries();
    // SAFETY: `matches` is a valid CFArray of CFDictionary VID/PID matchers.
    unsafe {
        mgr.set_device_matching_multiple(Some(matches.as_opaque()));
    }
    let status = mgr.open(kIOHIDOptionsTypeNone);
    if status != kIOReturnSuccess {
        return None;
    }
    Some(OpenMacHidManager(mgr))
}

pub(super) fn probe_macos_diagnostic() -> SteamHidDiagnostic {
    let Some(mgr) = open_manager() else {
        return SteamHidDiagnostic::PermissionDenied {
            path: "macOS Input Monitoring".to_owned(),
        };
    };
    let set = mgr.0.devices();
    if set.is_some_and(|s| s.count() > 0) {
        SteamHidDiagnostic::Ready
    } else {
        SteamHidDiagnostic::NoDevice
    }
}

fn send_feature_to_device(dev: &IOHIDDevice, report: &[u8; FEATURE_REPORT_LEN]) {
    let mut copy = *report;
    let ptr = NonNull::from(&mut copy[0]);
    // SAFETY: `ptr` points to the 65-byte `copy` buffer valid for the duration of `set_report`.
    let ret = unsafe {
        dev.set_report(
            IOHIDReportType::Feature,
            isize::from(copy[0]),
            ptr,
            copy.len() as isize,
        )
    };
    if ret != kIOReturnSuccess {
        tracing::debug!(ret, "macOS IOHIDDevice::set_report failed");
    }
}

#[derive(Default)]
struct MacWorkerQueue {
    stop: bool,
    cmds: Vec<DaemonCommand>,
}

pub(super) struct MacosSteamWorker {
    queue: Arc<(Mutex<MacWorkerQueue>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl MacosSteamWorker {
    pub(super) fn spawn(
        config: SteamControllerConfig,
        status: Arc<RwLock<SteamHidStatus>>,
    ) -> Option<Self> {
        let queue = Arc::new((Mutex::new(MacWorkerQueue::default()), Condvar::new()));
        let queue_c = Arc::clone(&queue);
        let thread = std::thread::Builder::new()
            .name("irori-steam-hid-mac".into())
            .spawn(move || run_macos_worker(queue_c, config, status))
            .ok()?;

        Some(Self {
            queue,
            thread: Some(thread),
        })
    }

    pub(super) fn send(&self, cmd: DaemonCommand) {
        let (lock, cvar) = &*self.queue;
        lock.lock().cmds.push(cmd);
        cvar.notify_one();
    }
}

impl Drop for MacosSteamWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        lock.lock().stop = true;
        cvar.notify_one();
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            tracing::warn!("macOS Steam Controller HID worker panicked");
        }
    }
}

fn run_macos_worker(
    queue: Arc<(Mutex<MacWorkerQueue>, Condvar)>,
    mut config: SteamControllerConfig,
    status: Arc<RwLock<SteamHidStatus>>,
) {
    let Some(mgr) = open_manager() else {
        let mut st = status.write();
        st.running = false;
        st.diagnostic = SteamHidDiagnostic::PermissionDenied {
            path: "macOS Input Monitoring".to_owned(),
        };
        return;
    };

    let mut policy = FocusPolicy::new(config.desktop_switch_mode);
    let mut active_game_key: Option<String> = None;
    let mut profile = config.resolve_profile(None);

    if policy.mode() == ControllerMode::DesktopVirtualMouse {
        apply_macos_lizard(&mgr.0, false, true);
    }
    update_macos_status(&status, &mgr.0, policy.mode(), &profile.id, true);

    let (lock, cvar) = &*queue;
    loop {
        let cmds = {
            let mut guard = lock.lock();
            while !guard.stop && guard.cmds.is_empty() {
                cvar.wait(&mut guard);
            }
            if guard.stop {
                break;
            }
            std::mem::take(&mut guard.cmds)
        };

        for cmd in cmds {
            handle_macos_command(
                cmd,
                &mgr.0,
                &mut config,
                &mut policy,
                &mut active_game_key,
                &mut profile,
            );
        }
        update_macos_status(&status, &mgr.0, policy.mode(), &profile.id, true);
    }

    apply_macos_lizard(&mgr.0, true, false);
    update_macos_status(
        &status,
        &mgr.0,
        ControllerMode::HardwareLizard,
        &profile.id,
        false,
    );
}

fn handle_macos_command(
    cmd: DaemonCommand,
    mgr: &IOHIDManager,
    config: &mut SteamControllerConfig,
    policy: &mut FocusPolicy,
    active_game_key: &mut Option<String>,
    profile: &mut irori_steam_controller::SteamControllerProfile,
) {
    match cmd {
        DaemonCommand::UpdateConfig(next) => {
            let tr = policy.set_desktop_mode(next.desktop_switch_mode);
            *config = next;
            *profile = config.resolve_profile(active_game_key.as_deref());
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::StartGame { game_key } => {
            *active_game_key = Some(game_key);
            *profile = config.resolve_profile(active_game_key.as_deref());
            let tr = policy.handle(FocusEvent::GameStarted);
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::EndGame => {
            *active_game_key = None;
            *profile = config.resolve_profile(None);
            let tr = policy.handle(FocusEvent::GameExited);
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::GameFocusChanged(focused) => {
            let ev = if focused {
                FocusEvent::GameFocusGained
            } else {
                FocusEvent::GameFocusLost
            };
            let tr = policy.handle(ev);
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::OverlayLeaseChanged(active) => {
            let ev = if active {
                FocusEvent::OverlayLeaseAcquired
            } else {
                FocusEvent::OverlayLeaseReleased
            };
            let tr = policy.handle(ev);
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::ToggleDesktopMode => {
            let tr = policy.handle(FocusEvent::UserChordToggle);
            apply_macos_lizard(mgr, tr.enable_hardware_lizard, tr.disable_hardware_lizard);
        }
        DaemonCommand::TriggerHaptic { left } => {
            let pad = if left {
                HapticPad::Left
            } else {
                HapticPad::Right
            };
            for_each_device(mgr, |dev| {
                send_feature_to_device(dev, &encode_haptic_pulse(HapticPulse::confirm(pad)));
            });
        }
        DaemonCommand::Reprobe => {}
    }
}

fn for_each_device(mgr: &IOHIDManager, mut f: impl FnMut(&IOHIDDevice)) {
    let Some(set) = mgr.devices() else {
        return;
    };
    let count = set.count();
    if count <= 0 {
        return;
    }
    let mut raw_ptrs: Vec<*const c_void> = vec![std::ptr::null(); count as usize];
    // SAFETY: `raw_ptrs` has length `count` matching `set.count()`.
    unsafe {
        set.values(raw_ptrs.as_mut_ptr());
    }
    for ptr in raw_ptrs {
        if !ptr.is_null() {
            // SAFETY: every non-null element returned by `IOHIDManager::devices()` is an `IOHIDDevice`.
            let dev = unsafe { &*(ptr.cast::<IOHIDDevice>()) };
            f(dev);
        }
    }
}

fn apply_macos_lizard(mgr: &IOHIDManager, enable: bool, disable: bool) {
    if enable {
        for_each_device(mgr, |dev| {
            for r in encode_lizard_enable_batch() {
                send_feature_to_device(dev, &r);
            }
        });
    } else if disable {
        for_each_device(mgr, |dev| {
            for r in encode_lizard_disable_batch(ImuFlags::ACCEL_AND_GYRO) {
                send_feature_to_device(dev, &r);
            }
        });
    }
}

fn update_macos_status(
    status: &RwLock<SteamHidStatus>,
    mgr: &IOHIDManager,
    mode: ControllerMode,
    profile_id: &str,
    running: bool,
) {
    let mut count = 0usize;
    for_each_device(mgr, |_| count += 1);
    let mut st = status.write();
    st.running = running;
    st.connected_count = count;
    st.mode = mode;
    st.active_profile_id = profile_id.to_owned();
    st.diagnostic = if count > 0 {
        SteamHidDiagnostic::Ready
    } else {
        SteamHidDiagnostic::NoDevice
    };
}
