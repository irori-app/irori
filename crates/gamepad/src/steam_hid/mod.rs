//! Cross-platform raw OS HID transport for the Valve Steam Controller
//! (`0x28de:0x1102` wired, `0x1142` wireless dongle, `0x1106` BLE).
//!
//! Uses only already-present OS dependencies (`libc` `/dev/hidraw*` +
//! `/dev/uinput` on Linux, `windows-sys` HID + `SendInput` on Windows,
//! `objc2-io-kit` on macOS) and runs with 0% idle CPU when native Steam
//! Controller mode is disabled or no Steam Controller is attached.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod sysfs;
pub mod virtual_mouse_linux;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use irori_steam_controller::{ControllerMode, SteamControllerConfig, TransportKind};
use parking_lot::{Mutex, RwLock};

pub use sysfs::{SteamHidDeviceInfo, SteamHidDiagnostic};

/// Live runtime status of the native Steam Controller HID driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamHidStatus {
    pub running: bool,
    pub connected_count: usize,
    pub transport: Option<TransportKind>,
    pub battery_percent: Option<u8>,
    pub mode: ControllerMode,
    pub active_profile_id: String,
    pub diagnostic: SteamHidDiagnostic,
    /// Linux `/dev/hidrawN` device paths currently owned by Irori's native
    /// Steam Controller worker (used by bubblewrap sandbox exclusion).
    pub owned_hidraw_paths: Vec<PathBuf>,
}

impl Default for SteamHidStatus {
    fn default() -> Self {
        Self {
            running: false,
            connected_count: 0,
            transport: None,
            battery_percent: None,
            mode: ControllerMode::HardwareLizard,
            active_profile_id: String::new(),
            diagnostic: SteamHidDiagnostic::NoDevice,
            owned_hidraw_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum DaemonCommand {
    UpdateConfig(SteamControllerConfig),
    StartGame {
        game_key: String,
    },
    EndGame,
    GameFocusChanged(bool),
    #[cfg(target_os = "linux")]
    OverlayLeaseChanged(bool),
    ToggleDesktopMode,
    TriggerHaptic {
        left: bool,
    },
    Reprobe,
}

enum PlatformWorker {
    #[cfg(target_os = "linux")]
    Linux(linux::LinuxSteamWorker),
    #[cfg(windows)]
    Windows(windows::WindowsSteamWorker),
    #[cfg(target_os = "macos")]
    Macos(macos::MacosSteamWorker),
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Unsupported,
}

impl PlatformWorker {
    fn send(&self, cmd: DaemonCommand) {
        match self {
            #[cfg(target_os = "linux")]
            Self::Linux(w) => w.send(cmd),
            #[cfg(windows)]
            Self::Windows(w) => w.send(cmd),
            #[cfg(target_os = "macos")]
            Self::Macos(w) => w.send(cmd),
            #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
            Self::Unsupported => drop(cmd),
        }
    }
}

/// Probe current host Steam Controller HID availability without spawning any
/// background thread.
pub fn probe_diagnostic() -> SteamHidDiagnostic {
    #[cfg(target_os = "linux")]
    {
        let devs = sysfs::probe_host_hidraw();
        sysfs::classify_devices(&devs)
    }
    #[cfg(windows)]
    {
        windows::probe_windows_diagnostic()
    }
    #[cfg(target_os = "macos")]
    {
        macos::probe_macos_diagnostic()
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        SteamHidDiagnostic::Unsupported
    }
}

/// Lazy, 0%-idle-CPU native Steam Controller HID daemon manager.
///
/// Spawns zero background threads while `native_enabled` is false or while no
/// Steam Controller is attached. Dropping stops any running worker and
/// restores hardware lizard mode cleanly.
pub struct SteamControllerDaemon {
    config: RwLock<SteamControllerConfig>,
    status: Arc<RwLock<SteamHidStatus>>,
    worker: Mutex<Option<PlatformWorker>>,
    #[cfg(target_os = "linux")]
    hotplug_watch: Mutex<Option<irori_core::fs_watch::WatchGuard>>,
}

impl SteamControllerDaemon {
    pub fn new(config: SteamControllerConfig) -> Self {
        let initial_profile = config.active_profile_id.clone();
        let status = Arc::new(RwLock::new(SteamHidStatus {
            active_profile_id: initial_profile,
            diagnostic: SteamHidDiagnostic::NoDevice,
            ..SteamHidStatus::default()
        }));
        Self {
            config: RwLock::new(config),
            status,
            worker: Mutex::new(None),
            #[cfg(target_os = "linux")]
            hotplug_watch: Mutex::new(None),
        }
    }

    /// Current live status snapshot (pure in-memory read, never blocks on FS).
    pub fn status(&self) -> SteamHidStatus {
        self.status.read().clone()
    }

    /// Linux `/dev/hidrawN` nodes currently owned by the active worker.
    pub fn owned_hidraw_paths(&self) -> Vec<PathBuf> {
        let st = self.status.read();
        if st.running {
            st.owned_hidraw_paths.clone()
        } else {
            Vec::new()
        }
    }

    /// Linux `/dev/hidrawN` nodes to exclude from bubblewrap game sandboxes
    /// whenever native Steam Controller mode is enabled. Returns active worker
    /// paths when running, falling back to a live sysfs probe so exclusions are
    /// ready before `irori_runtime::prepare_launch` probes `/dev`.
    pub fn hidraw_paths_to_exclude(&self) -> Vec<PathBuf> {
        if !self.config.read().native_enabled {
            return Vec::new();
        }
        let owned = self.owned_hidraw_paths();
        if !owned.is_empty() {
            return owned;
        }
        #[cfg(target_os = "linux")]
        {
            sysfs::probe_host_hidraw()
                .into_iter()
                .map(|d| d.dev_path)
                .collect()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Vec::new()
        }
    }

    /// Whether a Steam Controller worker is currently running and owning devices.
    pub fn is_active(&self) -> bool {
        let st = self.status.read();
        st.running && st.connected_count > 0
    }

    /// Update configuration and lazily start/stop the worker accordingly.
    pub fn apply_config(&self, next: SteamControllerConfig) {
        let enabled = next.native_enabled;
        *self.config.write() = next.clone();
        self.status.write().active_profile_id = next.active_profile_id.clone();

        if !enabled {
            self.stop_worker();
            return;
        }
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::UpdateConfig(next));
            return;
        }
        self.ensure_started_if_present();
    }

    /// Activate game mode for `game_key` if native Steam Controller mode is
    /// enabled and hardware is present. Returns `true` when the native worker
    /// took ownership of at least one Steam Controller.
    pub fn start_game_session(&self, game_key: String) -> bool {
        if !self.config.read().native_enabled {
            return false;
        }
        self.ensure_started_if_present();
        let guard = self.worker.lock();
        if let Some(worker) = guard.as_ref() {
            worker.send(DaemonCommand::StartGame { game_key });
            true
        } else {
            false
        }
    }

    /// End the active game session and restore hardware lizard / desktop mode.
    pub fn end_game_session(&self) {
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::EndGame);
        }
    }

    /// Notify the worker when the running game loses or regains desktop focus.
    pub fn set_game_focused(&self, focused: bool) {
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::GameFocusChanged(focused));
        }
    }

    /// Toggle between Game Mode and Desktop/Lizard Mode on demand (Quick Access
    /// or user shortcut).
    pub fn toggle_desktop_mode(&self) {
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::ToggleDesktopMode);
        }
    }

    /// Send a confirmation haptic pulse to test the left or right voice coil.
    pub fn trigger_haptic(&self, left: bool) {
        if !self.config.read().native_enabled {
            return;
        }
        self.ensure_started_if_present();
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::TriggerHaptic { left });
        }
    }

    /// Re-probe attached Steam Controllers and refresh diagnostics.
    pub fn reprobe(&self) {
        if !self.config.read().native_enabled {
            self.status.write().diagnostic = probe_diagnostic();
            return;
        }
        if let Some(worker) = self.worker.lock().as_ref() {
            worker.send(DaemonCommand::Reprobe);
        } else {
            self.ensure_started_if_present();
        }
    }

    /// Stop any running worker immediately and restore hardware lizard mode.
    pub fn shutdown(&self) {
        self.stop_worker();
    }

    fn stop_worker(&self) {
        #[cfg(target_os = "linux")]
        {
            self.hotplug_watch.lock().take();
        }
        self.worker.lock().take();
        let mut st = self.status.write();
        st.running = false;
        st.connected_count = 0;
        st.mode = ControllerMode::HardwareLizard;
        st.owned_hidraw_paths.clear();
    }

    fn ensure_started_if_present(&self) {
        if self.worker.lock().is_some() {
            return;
        }
        let diag = probe_diagnostic();
        if diag != SteamHidDiagnostic::Ready {
            self.status.write().diagnostic = diag;
            #[cfg(target_os = "linux")]
            self.arm_linux_hotplug_watch();
            return;
        }
        let cfg = self.config.read().clone();
        let status = Arc::clone(&self.status);
        let spawned = spawn_platform_worker(cfg, status);
        if let Some(w) = spawned {
            *self.worker.lock() = Some(w);
        }
    }

    #[cfg(target_os = "linux")]
    fn arm_linux_hotplug_watch(&self) {
        let mut watch_slot = self.hotplug_watch.lock();
        if watch_slot.is_some() {
            return;
        }
        let hub = irori_core::fs_watch::WatchHub::global();
        let status_ref = Arc::clone(&self.status);
        let result = hub
            .subscribe(move |ev| {
                if is_relevant_hidraw_event(ev) {
                    let diag = probe_diagnostic();
                    status_ref.write().diagnostic = diag;
                }
            })
            .and_then(|mut g| {
                g.watch(
                    std::path::Path::new("/dev"),
                    irori_core::fs_watch::RecursiveMode::NonRecursive,
                )?;
                Ok(g)
            });
        match result {
            Ok(guard) => *watch_slot = Some(guard),
            Err(err) => tracing::debug!("could not watch /dev for hidraw hotplug: {err}"),
        }
    }
}

/// Filter `/dev` `notify` events so only hidraw device creation, removal,
/// rename, or attribute changes (`IN_ATTRIB` -> `Modify(Metadata)`, emitted by
/// udev after applying ACLs/permissions) trigger a sysfs re-probe, ignoring
/// high-frequency `Access(Open/Close)` and `Modify(Data)` I/O noise.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn is_relevant_hidraw_event(ev: &irori_core::fs_watch::Event) -> bool {
    use irori_core::fs_watch::EventKind;
    use irori_core::fs_watch::notify::event::ModifyKind;

    let relevant_kind = matches!(
        ev.kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(ModifyKind::Metadata(_) | ModifyKind::Name(_) | ModifyKind::Any)
    );
    if !relevant_kind {
        return false;
    }
    ev.paths.iter().any(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("hidraw"))
    })
}

impl Drop for SteamControllerDaemon {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn spawn_platform_worker(
    config: SteamControllerConfig,
    status: Arc<RwLock<SteamHidStatus>>,
) -> Option<PlatformWorker> {
    #[cfg(target_os = "linux")]
    {
        linux::LinuxSteamWorker::spawn(config, status).map(PlatformWorker::Linux)
    }
    #[cfg(windows)]
    {
        windows::WindowsSteamWorker::spawn(config, status).map(PlatformWorker::Windows)
    }
    #[cfg(target_os = "macos")]
    {
        macos::MacosSteamWorker::spawn(config, status).map(PlatformWorker::Macos)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        drop((config, status));
        None
    }
}
