//! Host hardware, OS desktop integration, and capture services for Irori:
//! audio, Bluetooth, Wi-Fi, brightness, displays, capture, screenshots,
//! now-playing, storage drives, GPU hide, SC Controller, Discord Rich
//! Presence, text injection, and Windows game sandbox controls.

#![forbid(unsafe_code)]

pub mod audio;
pub mod bluetooth;
pub mod brightness;
pub mod capture;
pub mod discord;
pub mod displays;
pub mod drives;
pub mod game_pause;
pub mod gpu_hide;
pub mod now_playing;
pub mod sc_controller;
pub mod screenshots;
pub mod text_inject;
pub mod wifi;
pub mod windows_sandbox;

use std::collections::BTreeMap;
use std::future::Future;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use irori_core::{EventBus, GameId, GameInfo, Runner};
use irori_services_userdata::{LibrarySnapshot, SettingsService, UserDataService};
use irori_settings_schema::{DynStore, SandboxSettings};
use parking_lot::RwLock;
use tokio::runtime::Runtime;

pub use audio::{GameAudio, Volume, VolumeTarget};
pub use drives::{
    DetectedDrive, InstallDriveProbe, detect_extra_drives, drive_label, probe_install_drives,
};
pub use screenshots::{Screenshot, ScreenshotIndex};
pub use windows_sandbox::SandboxStatus as WindowsSandboxStatus;

pub(crate) use irori_services_userdata::{JournalEntry, sessions};

pub(crate) type GameProcessLookup =
    Arc<dyn Fn(&GameId) -> Option<audio::GameProcess> + Send + Sync>;
pub(crate) type RunningGamesLookup = Arc<dyn Fn() -> Vec<GameId> + Send + Sync>;
pub(crate) type ActiveSandboxLookup =
    Arc<dyn Fn(Option<&GameId>) -> (Option<String>, Option<String>) + Send + Sync>;
pub(crate) type SandboxOfLookup = Arc<dyn Fn(&GameId) -> SandboxSettings + Send + Sync>;

/// Shared handle to host hardware and OS integration services.
#[derive(Clone)]
pub struct HardwareService(Arc<HardwareInner>);

pub struct HardwareInner {
    pub(crate) rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub userdata: Arc<UserDataService>,
    pub(crate) stores: Arc<RwLock<BTreeMap<Runner, DynStore>>>,
    pub(crate) library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub(crate) isolated: bool,
    pub presence: discord::Presence,
    pub(crate) now_playing: Arc<now_playing::NowPlayingService>,
    pub(crate) on_game_process: OnceLock<GameProcessLookup>,
    pub(crate) on_running_games: OnceLock<RunningGamesLookup>,
    pub(crate) on_active_sandbox_games: OnceLock<ActiveSandboxLookup>,
    pub(crate) on_sandbox_of: OnceLock<SandboxOfLookup>,
    pub(crate) on_game_pause: OnceLock<game_pause::GamePauseHooks>,
}

impl Deref for HardwareService {
    type Target = HardwareInner;
    fn deref(&self) -> &HardwareInner {
        &self.0
    }
}

/// Shared runtime handles required to construct [`HardwareService`].
pub struct HardwareDeps {
    pub rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub userdata: Arc<UserDataService>,
    pub stores: Arc<RwLock<BTreeMap<Runner, DynStore>>>,
    pub library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    pub isolated: bool,
}

impl HardwareService {
    pub fn load(deps: HardwareDeps) -> Self {
        Self(Arc::new(HardwareInner {
            rt: deps.rt,
            bus: deps.bus,
            settings: deps.settings,
            userdata: deps.userdata,
            stores: deps.stores,
            library: deps.library,
            isolated: deps.isolated,
            presence: discord::Presence::default(),
            now_playing: Arc::new(now_playing::NowPlayingService::default()),
            on_game_process: OnceLock::new(),
            on_running_games: OnceLock::new(),
            on_active_sandbox_games: OnceLock::new(),
            on_sandbox_of: OnceLock::new(),
            on_game_pause: OnceLock::new(),
        }))
    }

    pub fn set_game_process_lookup(
        &self,
        cb: impl Fn(&GameId) -> Option<audio::GameProcess> + Send + Sync + 'static,
    ) {
        if self.on_game_process.set(Arc::new(cb)).is_err() {
            tracing::warn!("HardwareService game_process lookup already wired");
        }
    }

    pub fn set_running_games_lookup(&self, cb: impl Fn() -> Vec<GameId> + Send + Sync + 'static) {
        if self.on_running_games.set(Arc::new(cb)).is_err() {
            tracing::warn!("HardwareService running_games lookup already wired");
        }
    }

    pub fn set_active_sandbox_lookup(
        &self,
        cb: impl Fn(Option<&GameId>) -> (Option<String>, Option<String>) + Send + Sync + 'static,
    ) {
        if self.on_active_sandbox_games.set(Arc::new(cb)).is_err() {
            tracing::warn!("HardwareService active_sandbox_games lookup already wired");
        }
    }

    pub fn set_sandbox_of_lookup(
        &self,
        cb: impl Fn(&GameId) -> SandboxSettings + Send + Sync + 'static,
    ) {
        if self.on_sandbox_of.set(Arc::new(cb)).is_err() {
            tracing::warn!("HardwareService sandbox_of lookup already wired");
        }
    }

    pub fn set_game_pause_hooks(&self, hooks: Arc<dyn game_pause::GamePauseStore>) {
        if self.on_game_pause.set(hooks).is_err() {
            tracing::warn!("HardwareService game_pause hooks already wired");
        }
    }

    pub(crate) fn game_process(&self, id: &GameId) -> Option<audio::GameProcess> {
        self.on_game_process.get().and_then(|cb| cb(id))
    }

    pub(crate) fn running_games(&self) -> Vec<GameId> {
        self.on_running_games.get().map_or_else(Vec::new, |cb| cb())
    }

    pub(crate) fn active_no_network_sandbox_game(
        &self,
        exclude: Option<&GameId>,
    ) -> Option<String> {
        self.on_active_sandbox_games
            .get()
            .and_then(|cb| cb(exclude).0)
    }

    pub(crate) fn active_app_firewall_game(&self, exclude: Option<&GameId>) -> Option<String> {
        self.on_active_sandbox_games
            .get()
            .and_then(|cb| cb(exclude).1)
    }

    pub(crate) fn sandbox_of(&self, id: &GameId) -> SandboxSettings {
        self.on_sandbox_of
            .get()
            .map_or_else(SandboxSettings::default, |cb| cb(id))
    }

    pub(crate) fn game(&self, id: &GameId) -> Option<Arc<GameInfo>> {
        if let Some(g) = self.library.read().enriched(id) {
            return Some(g);
        }
        self.stores.read().get(&id.runner)?.game(&id.app_name)
    }

    pub(crate) fn spawn<F>(&self, fut: F) -> irori_core::task::TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        irori_core::task::spawn_on(self.rt.handle(), fut)
    }

    pub(crate) fn spawn_blocking<F, R>(&self, f: F) -> irori_core::task::TaskHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        irori_core::task::spawn_blocking_on(self.rt.handle(), f)
    }
}
