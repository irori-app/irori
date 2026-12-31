//! Irori's backend facade. The UI talks only to [`Backend`]; stores, the Wine
//! runtime and the filesystem sit behind it.
//!
//! Threading: the backend owns a small Tokio runtime. Async methods must run on
//! it — UI code calls [`Backend::spawn`] and awaits the returned handle from its
//! own executor (Tokio join handles are executor-agnostic). Synchronous
//! accessors (`library`, `settings`, `status`…) are lock-protected snapshots and
//! safe to call from render.

#![forbid(unsafe_code)]

pub use irori_services_userdata::accounts;
pub mod achievements;
pub use irori_app_update::app_update;
pub use irori_services_hardware::audio;
pub use irori_services_metadata::animated_art;
pub use irori_services_metadata::art_cache;
pub use irori_services_metadata::artwork_fill;
#[path = "system/background.rs"]
mod background;
#[path = "launch_support/background_game.rs"]
mod background_game;
pub use irori_services_hardware::bluetooth;
pub use irori_services_hardware::brightness;
pub use irori_services_hardware::capture;
pub use irori_services_userdata::backup_paths;
#[path = "library_ops/category_file.rs"]
pub mod category_file;
pub use irori_services_hardware::discord;
pub use irori_services_hardware::displays;
pub use irori_services_userdata::copies;
pub use irori_services_web_downloads::debrid;
#[path = "downloads/power.rs"]
mod download_power;
#[path = "downloads/space.rs"]
mod download_space;
#[path = "downloads/queue.rs"]
mod downloads;
pub use irori_services_hardware::drives;
#[path = "runtime_ops/dsu.rs"]
mod dsu;
#[path = "library_ops/duplicates.rs"]
pub mod duplicates;
#[path = "runtime_ops/engine_health.rs"]
pub mod engine_health;
mod engines;
#[path = "system/extensions.rs"]
pub mod extensions;
pub use irori_services_userdata::field_rules;
#[path = "runtime_ops/file_achievements.rs"]
pub mod file_achievements;
#[path = "downloads/files.rs"]
mod files;
pub(crate) use irori_platform::follow;
#[path = "runtime_ops/frame_gen.rs"]
pub mod frame_gen;
pub mod game_settings_io;
#[path = "system/game_window.rs"]
pub mod game_window;
pub mod games;
#[path = "system/gamescope_atoms.rs"]
pub mod gamescope_atoms;
#[path = "system/github.rs"]
mod github;
pub use irori_services_hardware::gpu_hide;
#[path = "system/gpu_preference.rs"]
mod gpu_preference;
#[path = "library_ops/hidden_lock.rs"]
pub mod hidden_lock;
#[path = "system/hooks.rs"]
mod hooks;
pub(crate) use irori_platform::inhibit;
#[path = "launch_support/installer_run.rs"]
mod installer_run;
pub use irori_services_userdata::journal;
#[path = "system/keyring_unlock.rs"]
mod keyring_unlock;
mod library;
#[path = "downloads/local_tasks.rs"]
pub mod local_tasks;
pub use irori_services_metadata::logo_art;
pub mod mangohud;
pub(crate) use irori_platform::network;
pub use irori_services_hardware::now_playing;
pub use irori_services_metadata::media;
pub use irori_services_metadata::screenscraper;
pub use irori_services_userdata::play_status;
pub mod playtime_sync;
pub use playtime_sync::PlaytimeSyncReport;
#[path = "system/power.rs"]
pub mod power;
#[path = "launch_support/prefixes.rs"]
pub mod prefixes;
mod programs;
pub use irori_services_userdata::related;
#[path = "launch_support/running.rs"]
mod running;
pub use irori_services_hardware::sc_controller;
pub use irori_services_hardware::universal;
#[path = "system/satellite_wiring.rs"]
mod satellite_wiring;
#[path = "system/screen.rs"]
pub mod screen;
pub use irori_app_update::self_update;
pub use irori_services_hardware::screenshots;
pub use irori_services_userdata::search;
pub use irori_services_userdata::sessions;
pub use irori_services_userdata::settings;
pub use irori_services_userdata::settings_migration;
#[path = "system/sleep_watch.rs"]
mod sleep_watch;
pub use irori_services_userdata::smart_categories;
pub use irori_services_userdata::status;
pub mod steam_launch_compose;
pub use irori_services_metadata::steam_link;
#[path = "launch_support/steam_overlay.rs"]
mod steam_overlay;
pub use irori_services_metadata::steam_reception;
#[path = "launch_support/steam_shortcuts.rs"]
mod steam_shortcuts;
pub use irori_services_metadata::store_facts;
#[path = "system/store_registry.rs"]
mod store_registry;
pub use irori_platform::trash;
pub use irori_services_hardware::text_inject;
pub mod troubleshoot;
pub mod updates;
#[path = "library_ops/user_actions.rs"]
mod user_actions;
pub use irori_services_userdata::userdata;
pub use irori_services_userdata::userdata_collections;
#[path = "runtime_ops/vkbasalt.rs"]
pub mod vkbasalt;
pub use irori_services_hardware::wifi;
pub use irori_services_hardware::windows_sandbox;
pub use irori_services_web_downloads::web_downloads;

use std::collections::BTreeMap;
use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use irori_core::{Event, EventBus, Notice, NoticeLevel, Runner, SessionExpired};
use irori_settings_schema::{AppSettings, DynStore, SettingsFn, controller_prefs};
use parking_lot::{Mutex, RwLock};
use tokio::runtime::Runtime;
use tokio::sync::{Notify, broadcast};

pub use accounts::{MakeSlot, MultiAccountStore, SlotDirs};
pub use achievements::{
    AchievementIndex, AchievementTotals, GameAchievements, Unlock, unlock_notice,
};
pub use app_update::{AppUpdateStatus, InstallKind, Release, SelfInstall, SystemPackageManager};
pub use artwork_fill::{
    ArtworkFillKind, ArtworkFillProgress, ArtworkFillReport, ArtworkFillState, ArtworkFillSummary,
    ArtworkReviewAction, ArtworkUndoEntry, has_missing_artwork,
};
pub use audio::{GameAudio, Volume, VolumeTarget};
pub use backup_paths::Remap;
pub use download_power::{DOWNLOADS_FINISHED_NOTICE, POWER_COUNTDOWN, PowerCountdown};
pub use download_space::QueueDisk;
pub use downloads::{DownloadItem, DownloadKind, DownloadQueueSnapshot, DownloadState};
pub use drives::{
    DetectedDrive, InstallDriveProbe, detect_extra_drives, drive_label, probe_install_drives,
};
pub use engines::EngineStatus;
pub use extensions::{
    KeyringUnlockHook, LaunchHook, PeriodicTask, SaveSnapshotHook, SessionHandle, TuningSyncHook,
};
pub use files::{FileDownload, FileState, key_of as file_download_key};
pub use game_settings_io::*;
pub use games::{
    ExeStartDirInput, FirstLaunchOffer, GameExecutableCandidate, LaunchCancelled, LaunchParams,
    MoveReport, PrefixChoice, RunningGame, SAVE_SYNC_TIMEOUT, StreamClient, resolve_game_exe_path,
};
pub use installer_run::{InstallerFailure, analyze_installer_failure};
pub use irori_app_update::env_info::{self, DiagnosticEnv, install_format_label};
pub use irori_engines::rom_sources::{Plan as RomPlan, RomSource, SourceKind as RomSourceKind};
pub use irori_services_metadata::IgdbStatus;
pub use journal::{Journal, JournalEntry, LeftOff};
pub use keyring_unlock::LOGINS_LOCKED_NOTICE;
pub use library::{
    LibraryFilter, LibrarySnapshot, LibrarySort, ScoreProvider, StoreFilter, parse_date_time,
    recent_activity,
};
pub use local_tasks::*;
pub use play_status::{EffectiveStatus, PlayStatus, PlayStatusRecord, StatusChange, StatusHistory};
pub use power::{Permission, PowerAction, PowerSystem};
pub use prefixes::AffectedDefaultPrefixGame;
pub use screenshots::{Screenshot, ScreenshotIndex};
pub use self_update::SelfUpdateChannel;
pub use sessions::{Session, SessionPrecision};
pub use settings::SettingsService;
pub use smart_categories::{
    AchievementStatus, CategoryIndex, CategoryLook, CategoryRef, Condition, HltbTimes, Match, Rule,
    SmartCategory,
};
pub use status::StatusRegistry;
pub use steam_link::{STEAM_NONE, SteamAppMetadata, SteamLink, TitleLinkReport};
pub use steam_overlay::SteamLaunch;
pub use store_facts::{DetailsReport, FetchedApply, ScoreFetchProgress, ScoreFetchReport};
pub use store_registry::{StoreRegistryHandle, UnregisterStoreResult};
pub use updates::*;
pub use userdata::{BulkSnapshot, RemovedGame, UserData, UserDataService};
pub use userdata_collections::CollectionMergeSummary;
pub use web_downloads::{
    Aria2Status, DebridAccountInfo, DownloadSource, PostAction, SideloadBridge, SideloadCandidate,
    TorrentFileEntry, TorrentPreview, WebDownload, WebDownloadId, WebDownloadKind,
    WebDownloadRequest, WebDownloadSnapshot, WebDownloadState, WebDownloadTransport,
};
pub use windows_sandbox::SandboxStatus as WindowsSandboxStatus;

/// Whether the network mode settles being online without a probe: working
/// offline never is, "always online" always is; `None` probes.
fn decided_online(mode: irori_core::NetworkMode) -> Option<bool> {
    match mode {
        irori_core::NetworkMode::Offline => Some(false),
        irori_core::NetworkMode::Online => Some(true),
        irori_core::NetworkMode::Auto => None,
    }
}

/// How often connectivity is re-checked.
const CONNECTIVITY_INTERVAL: Duration = Duration::from_secs(60);

/// How long after an external client action (such as "Install in Steam")
/// returning to the main window triggers a lightweight local manifest rescan.
const CLIENT_ACTION_RESCAN_WINDOW_SECS: u64 = 30 * 60;

/// Minimum spacing between window-activation local rescans so rapid Alt-Tab
/// switching while a download runs does not repeat disk scans continuously.
const CLIENT_ACTION_RESCAN_COOLDOWN_SECS: u64 = 2;

/// Whether the third-party launchers' games are due a rescan
/// (`iroriLaunchersRescan` minutes since the last, while they are listed).
fn launchers_rescan_due(app: &AppSettings, since: Duration) -> bool {
    app.third_party_launchers
        && app.launchers_rescan > 0
        && since >= Duration::from_secs(u64::from(app.launchers_rescan) * 60)
}

/// Number of async worker threads on the `irori-io` Tokio runtime.
pub const IO_WORKER_THREADS: usize = 3;

/// Shared handle to the backend. Cheap to clone.
#[derive(Clone)]
pub struct Backend(Arc<Inner>);

pub struct Inner {
    rt: &'static Runtime,
    pub bus: EventBus,
    pub settings: Arc<SettingsService>,
    pub userdata: Arc<UserDataService>,
    pub metadata: irori_services_metadata::MetadataService,
    pub hw: irori_services_hardware::HardwareService,
    pub web: irori_services_web_downloads::WebDownloadsService,
    hidden_lock: hidden_lock::HiddenLock,
    pub statuses: StatusRegistry,
    stores: Arc<RwLock<BTreeMap<Runner, DynStore>>>,
    /// Extension IDs awaiting user consent (`PendingConsent`), held in
    /// `Paused` state by `download_worker` and preserved by shortcut/Sunshine sync.
    pending_consent_extensions: RwLock<std::collections::HashSet<String>>,
    library: Arc<RwLock<Arc<LibrarySnapshot>>>,
    /// Serializes snapshot assembly and publication in `rebuild_library_inner`
    /// so concurrent rebuilds cannot overwrite newer state with an older snapshot.
    library_rebuild: Mutex<()>,
    downloads: Mutex<downloads::QueueState>,
    downloads_wake: Notify,
    local_tasks: Mutex<local_tasks::LocalTasksState>,
    files: Mutex<files::FilesState>,
    files_wake: Notify,
    rate_limiter: irori_depot::SharedRateLimiter,
    running: Mutex<BTreeMap<irori_core::GameId, games::RunningGame>>,
    /// Per-prefix async locks so concurrent preparations never race on the
    /// same Wine prefix / wineserver.
    prefix_locks: Mutex<std::collections::HashMap<std::path::PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    /// Per-config serialization and debounced coalescing for live MangoHud updates.
    mangohud_sync: mangohud::LiveSyncCoordinator,
    /// Games currently running [`Backend::prepare_game`], notified when done so
    /// a `Play` click can wait and launch automatically ("Start when ready").
    preparing: Mutex<std::collections::HashMap<irori_core::GameId, Arc<Notify>>>,
    /// Most recent preparation report per game, surfaced by Troubleshooter.
    last_prepare_reports:
        Mutex<std::collections::HashMap<irori_core::GameId, irori_core::PrepareReport>>,
    /// Game sessions running or still ending (saves, mods), which powering
    /// off waits for ([`power::OpenSession`]).
    open_sessions: tokio::sync::watch::Sender<usize>,
    /// What powers the computer off ([`power`]).
    power_system: RwLock<Arc<dyn power::PowerSystem>>,
    updates: RwLock<Arc<std::collections::HashSet<irori_core::GameId>>>,
    /// Stores whose last update check failed; their earlier answer stands.
    update_check_failed: RwLock<Vec<Runner>>,
    /// New versions of Wine builds, translation layers and emulators.
    components: updates::ComponentUpdates,
    online: Arc<AtomicBool>,
    /// Started in interactive desktop mode (vs headless CLI).
    interactive: bool,
    /// Started for tests ([`Backend::start_for_tests`]): nothing reaches the
    /// network, the desktop or the system's settings.
    isolated: bool,
    sessions_adopted_tx: tokio::sync::watch::Sender<bool>,
    extensions: Arc<extensions::ExtensionHost>,
    auto_paused: AtomicBool,
    web_auto_paused: AtomicBool,
    screen_off_hold: AtomicBool,
    steam_shortcuts_shown: std::sync::atomic::AtomicUsize,
    dsu: dsu::DsuService,
    expired_logins: RwLock<BTreeMap<Runner, String>>,
    /// Already notified this session that Aurelia needs a Steam login during
    /// background update checks, so periodic checks do not repeat toasts.
    aurelia_auth_notified: AtomicBool,
    /// The update check ran at least once this session.
    updates_checked: AtomicBool,
    /// Every store has read its state from disk and the initial library snapshot
    /// has been built.
    stores_ready: Arc<AtomicBool>,
    /// Event-driven wakeup paired with `stores_ready` so callers never poll.
    stores_ready_tx: tokio::sync::watch::Sender<bool>,
    /// Stores whose initial `init()` failed, recorded in runner order.
    store_init_errors: Mutex<Vec<(Runner, String)>>,
    /// New versions of Irori itself.
    app_update: app_update::AppUpdater,
    /// Every game's achievements, summed up.
    achievement_store: achievements::AchievementStore,
    /// Fixes tried and exit codes, for launch troubleshooting.
    troubleshoot: troubleshoot::TroubleshootState,
    /// True while startup `Store::init` tasks are running; suppresses premature
    /// event-loop `rebuild_library` storms until the single initial snapshot is built.
    init_in_progress: AtomicBool,
    /// Number of active `refresh_all` calls; suppresses redundant event-loop
    /// `rebuild_library` calls until `refresh_all` performs a single rebuild.
    refresh_in_progress: std::sync::atomic::AtomicUsize,
    /// Set by the event loop when a `LibraryChanged`/`GameChanged` event is
    /// deferred to an in-flight `refresh_all` so no event is dropped across
    /// subscribe/drain/drop boundaries.
    refresh_dirty: AtomicBool,
    /// Library revision produced by the most recent `refresh_all` rebuild, so
    /// trailing `LibraryChanged` events from that refresh are not rebuilt twice
    /// without letting non-rebuild `LibraryUpdated` pokes suppress real changes.
    last_refresh_rev: std::sync::atomic::AtomicU64,
    github: github::GithubState,
    /// Unix timestamp (seconds) of the most recent external-client install,
    /// uninstall, or verify action (`0` when none is pending). Enables a
    /// lock-free fast path on window activation.
    last_client_action_at: std::sync::atomic::AtomicU64,
    /// Unix timestamp (seconds) of the last window-activation local rescan.
    last_client_rescan_at: std::sync::atomic::AtomicU64,
    /// Stores with a recent external client action and its unix timestamp.
    recent_client_actions: Mutex<BTreeMap<Runner, u64>>,
    sleep_state: Mutex<sleep_watch::SleepResumeState>,
    pub boot_guard: irori_extensions::BootGuard,
    pub ext_host: Arc<irori_extensions::ExtHostManager>,
    pub packs: irori_extensions::PacksService,
}

impl Deref for Backend {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Backend {
    /// Build the backend. `make_stores` receives the event bus and a settings
    /// accessor and returns the store backends to use. Loads settings and cached
    /// state synchronously; store initialisation and the first library build
    /// run in the background (watch for [`Event::LibraryUpdated`]).
    pub fn start(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
    ) -> anyhow::Result<Self> {
        Self::start_with(make_stores, true, false)
    }

    /// Like [`Backend::start`] for UI tests: the app's state, models and
    /// workers, without what would reach outside the test. No connectivity
    /// probe (the backend counts as online), no update, compatibility-data,
    /// sync or store refresh at start, no periodic tasks, no clip shortcut,
    /// Sunshine or graphics-preference watch. The first library build is the
    /// only one, so a test sees no second rebuild racing its assertions.
    pub fn start_for_tests(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
    ) -> anyhow::Result<Self> {
        Self::start_with(make_stores, true, true)
    }

    /// Like [`Backend::start`] for one-shot command-line use: no startup
    /// refresh, compatibility-data update or periodic checks.
    pub fn start_headless(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
    ) -> anyhow::Result<Self> {
        Self::start_with(make_stores, false, false)
    }

    fn start_with(
        make_stores: impl FnOnce(EventBus, SettingsFn) -> Vec<DynStore>,
        interactive: bool,
        isolated: bool,
    ) -> anyhow::Result<Self> {
        // This crate's own tests never reach the network either.
        let isolated = isolated || cfg!(test);
        let rt: &'static Runtime = Box::leak(Box::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(IO_WORKER_THREADS)
                .max_blocking_threads(6)
                .thread_name("irori-io")
                .enable_all()
                .build()?,
        ));
        let _guard = rt.enter();
        let bus = EventBus::new();
        let extensions = Arc::new(extensions::ExtensionHost::default());
        let ext_for_settings = extensions.clone();
        let settings = Arc::new(SettingsService::load(
            bus.clone(),
            Arc::new(move |app, id, o| {
                ext_for_settings
                    .extension::<extensions::PrefixHooks>()
                    .and_then(|h| (h.resolve_settings)(app, id, o))
            }),
        ));
        if !isolated {
            settings.drive_network_policy();
        }
        // On a brand-new desktop install (outside Steam Game Mode), keep local
        // Steam detection off until the user opts in during onboarding, Stores,
        // or Accounts. Existing configs, tests, and Game Mode stay unaffected.
        if interactive
            && !isolated
            && settings.is_fresh_install()
            && !irori_core::platform::in_steam_gamepad_ui()
        {
            settings.update_app(|s| s.steam_local = false);
        }
        let settings_fn: SettingsFn = {
            let settings = settings.clone();
            Arc::new(move || settings.app())
        };
        let ext_host = Arc::new(irori_extensions::ExtHostManager::for_paths(
            irori_core::Paths::get(),
        ));
        let stores = irori_extensions::ExtHostManager::scope_current(&ext_host, || {
            make_stores(bus.clone(), settings_fn)
        });
        let initial_speed_bps = u64::from(settings.app().max_download_speed) * 1024;
        let allow_web_auto_start = interactive && !isolated;
        let userdata = Arc::new(UserDataService::load(bus.clone()));
        let stores = Arc::new(RwLock::new(
            stores.into_iter().map(|s| (s.runner(), s)).collect(),
        ));
        let library = Arc::new(RwLock::new(Arc::new(LibrarySnapshot::default())));
        let online = Arc::new(AtomicBool::new(true));
        let stores_ready = Arc::new(AtomicBool::new(false));
        let metadata =
            irori_services_metadata::MetadataService::load(irori_services_metadata::MetadataDeps {
                rt,
                bus: bus.clone(),
                settings: settings.clone(),
                userdata: userdata.clone(),
                stores: stores.clone(),
                library: library.clone(),
                online: online.clone(),
                stores_ready: stores_ready.clone(),
                isolated,
                ext_host: ext_host.clone(),
            });
        let hw =
            irori_services_hardware::HardwareService::load(irori_services_hardware::HardwareDeps {
                rt,
                bus: bus.clone(),
                settings: settings.clone(),
                userdata: userdata.clone(),
                stores: stores.clone(),
                library: library.clone(),
                isolated,
            });
        let rate_limiter = irori_depot::SharedRateLimiter::new(initial_speed_bps);
        let web = irori_services_web_downloads::WebDownloadsService::load(
            irori_services_web_downloads::WebDownloadsDeps {
                rt,
                bus: bus.clone(),
                settings: settings.clone(),
                library: library.clone(),
                online: online.clone(),
                isolated,
                rate_limiter: rate_limiter.clone(),
                allow_auto_start: allow_web_auto_start,
            },
        );
        let backend = Backend(Arc::new(Inner {
            rt,
            settings,
            userdata,
            metadata,
            hw,
            web,
            hidden_lock: hidden_lock::HiddenLock::load(),
            statuses: StatusRegistry::new(bus.clone()),
            stores,
            pending_consent_extensions: RwLock::new(std::collections::HashSet::new()),
            library,
            library_rebuild: Mutex::new(()),
            downloads: Mutex::new(downloads::QueueState::load()),
            downloads_wake: Notify::new(),
            local_tasks: Mutex::new(local_tasks::LocalTasksState::default()),
            files: Mutex::new(files::FilesState::default()),
            files_wake: Notify::new(),
            rate_limiter,
            running: Mutex::new(BTreeMap::new()),
            prefix_locks: Mutex::new(std::collections::HashMap::new()),
            mangohud_sync: mangohud::LiveSyncCoordinator::default(),
            preparing: Mutex::new(std::collections::HashMap::new()),
            last_prepare_reports: Mutex::new(std::collections::HashMap::new()),
            open_sessions: tokio::sync::watch::Sender::new(0),
            power_system: RwLock::new(Arc::new(power::ThisSystem)),
            updates: RwLock::new(Arc::default()),
            update_check_failed: RwLock::new(Vec::new()),
            components: updates::ComponentUpdates::load(),
            online,
            interactive,
            isolated,
            sessions_adopted_tx: tokio::sync::watch::Sender::new(false),
            extensions,
            auto_paused: AtomicBool::new(false),
            web_auto_paused: AtomicBool::new(false),
            screen_off_hold: AtomicBool::new(false),
            steam_shortcuts_shown: std::sync::atomic::AtomicUsize::new(0),
            dsu: dsu::DsuService::default(),
            expired_logins: RwLock::new(BTreeMap::new()),
            aurelia_auth_notified: AtomicBool::new(false),
            updates_checked: AtomicBool::new(false),
            stores_ready,
            stores_ready_tx: tokio::sync::watch::Sender::new(false),
            store_init_errors: Mutex::new(Vec::new()),
            app_update: app_update::AppUpdater::load(interactive),
            achievement_store: achievements::AchievementStore::default(),
            troubleshoot: Default::default(),
            init_in_progress: AtomicBool::new(false),
            refresh_in_progress: std::sync::atomic::AtomicUsize::new(0),
            refresh_dirty: AtomicBool::new(false),
            last_refresh_rev: std::sync::atomic::AtomicU64::new(0),
            github: Default::default(),
            last_client_action_at: std::sync::atomic::AtomicU64::new(0),
            last_client_rescan_at: std::sync::atomic::AtomicU64::new(0),
            recent_client_actions: Mutex::new(BTreeMap::new()),
            sleep_state: Mutex::new(sleep_watch::SleepResumeState::default()),
            boot_guard: irori_extensions::BootGuard::new(irori_core::Paths::get().state_dir()),
            ext_host,
            packs: irori_extensions::PacksService::new(irori_core::Paths::get().data.join("packs")),
            bus,
        }));
        backend.wire_satellites();
        irori_runtime::set_hooks(Arc::new(hooks::KnownFixHooks {
            backend: backend.clone(),
        }));
        backend.register_launch_hook(Arc::new(games::ExtensionLaunchHook::default()));
        if !isolated {
            backend.metadata.refresh_launchbox_ready_async();
        }
        backend.spawn_background_tasks(interactive);
        backend.metadata.spawn_screenscraper_dev_load();
        if interactive && !isolated {
            backend.hw.start_now_playing_watcher();
            backend.start_sleep_watcher();
            backend.sync_dsu_server();
            let notices = backend.bus.clone();
            backend.spawn(async move {
                if let Err(err) = Box::pin(universal::recover()).await {
                    tracing::warn!("controller recovery: {err:#}");
                    notices.startup_notice(
                        irori_core::Notice::new(irori_core::NoticeLevel::Warning, "Controller")
                            .keys("shell.notice.controller_recovery", None, &[]),
                    );
                }
            });
        }
        Ok(backend)
    }

    /// Run a future on the backend runtime.
    /// Spawn a type-erased `()` future on the backend runtime without
    /// monomorphizing Tokio's task harness per call site.
    pub fn spawn_erased(
        &self,
        fut: irori_core::task::BoxFuture<()>,
    ) -> tokio::task::JoinHandle<()> {
        irori_core::task::spawn_erased_on(self.rt.handle(), fut)
    }

    /// Spawn a type-erased `()` blocking closure on the backend runtime's
    /// blocking pool without monomorphizing Tokio's blocking harness.
    pub fn spawn_blocking_erased(
        &self,
        f: Box<dyn FnOnce() + Send + 'static>,
    ) -> tokio::task::JoinHandle<()> {
        irori_core::task::spawn_blocking_erased_on(self.rt.handle(), f)
    }

    pub fn spawn<F>(&self, fut: F) -> irori_core::task::TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        irori_core::task::spawn_on(self.rt.handle(), fut)
    }

    /// Run blocking work (file scans, image decoding) on the blocking pool.
    pub fn spawn_blocking<F, R>(&self, f: F) -> irori_core::task::TaskHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        irori_core::task::spawn_blocking_on(self.rt.handle(), f)
    }

    pub fn runtime(&self) -> &'static Runtime {
        self.rt
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.bus.subscribe()
    }

    /// Whether every store has read its state from disk and the library holds
    /// what the user really has. An [`Event::LibraryUpdated`] follows it, so
    /// the UI can wait for that one.
    pub fn stores_ready(&self) -> bool {
        self.stores_ready.load(Ordering::Acquire)
    }

    /// Wait until every store has finished its initial load from disk and the
    /// initial library snapshot is built, or until `timeout` elapses.
    /// Returns `true` when ready and `false` on timeout.
    pub async fn wait_until_stores_ready(&self, timeout: Duration) -> bool {
        if self.stores_ready.load(Ordering::Acquire) {
            return true;
        }
        let mut rx = self.stores_ready_tx.subscribe();
        if *rx.borrow() {
            return true;
        }
        tokio::time::timeout(timeout, rx.wait_for(|&ready| ready))
            .await
            .is_ok_and(|res| res.is_ok())
    }

    /// Stores whose initial load from disk returned an error, with each error
    /// message.
    pub fn store_init_errors(&self) -> Vec<(Runner, String)> {
        self.store_init_errors.lock().clone()
    }

    pub fn store(&self, runner: &Runner) -> Option<DynStore> {
        self.stores.read().get(runner).cloned()
    }

    pub fn stores(&self) -> Vec<DynStore> {
        self.stores.read().values().cloned().collect()
    }

    /// Sub-handle for dynamic store registration, descriptors, and `PendingConsent` tracking.
    pub fn stores_registry(&self) -> StoreRegistryHandle {
        StoreRegistryHandle::new(self.clone())
    }

    pub(crate) fn store_capabilities(&self, runner: &Runner) -> irori_core::StoreCapabilities {
        self.store(runner)
            .map(|s| s.descriptor().capabilities)
            .unwrap_or_else(|| {
                irori_core::StoreDescriptor::native(
                    runner.clone(),
                    runner.manages_installs(),
                    false,
                    false,
                    false,
                )
                .capabilities
            })
    }

    pub(crate) fn store_display_name(&self, runner: &Runner) -> String {
        self.store(runner)
            .map(|s| s.descriptor().display_name)
            .unwrap_or_else(|| runner.store_name().to_string())
    }

    pub fn store_manages_installs_directly(&self, runner: &Runner) -> bool {
        let caps = self.store_capabilities(runner);
        caps.manages_installs && !caps.has_client
    }

    pub(crate) fn is_extension_download_held(&self, runner: &Runner) -> bool {
        let Some(ext_id) = runner.extension_id() else {
            return false;
        };
        self.boot_guard.is_suppressed()
            || self.ext_host.is_suppressed()
            || self.pending_consent_extensions.read().contains(ext_id)
    }

    /// Whether Irori may use the network now: the connection works and the
    /// user hasn't asked Irori to work offline (`iroriNetworkMode`).
    pub fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed) && !self.working_offline()
    }

    /// Whether the user asked Irori to work offline.
    pub fn working_offline(&self) -> bool {
        self.settings.app().network_mode == irori_core::NetworkMode::Offline
    }

    /// Shared Steam public API client (for news, releases, and store lookups).
    pub fn steam_client(&self) -> anyhow::Result<irori_steam_api::Client> {
        self.metadata.steam_links.client()
    }

    /// Record a PCGamingWiki-discovered Steam App ID link for `key`.
    pub fn note_steam_wiki_link(&self, key: &str, app_id: Option<u32>) {
        self.metadata.steam_links.note_wiki(key, app_id);
    }

    /// Fails with [`irori_core_io::net::WorkingOffline`] while working offline.
    pub fn ensure_online(&self) -> anyhow::Result<()> {
        if self.working_offline() {
            return Err(irori_core_io::net::WorkingOffline.into());
        }
        Ok(())
    }

    /// Work offline, or follow the connection again (`iroriNetworkMode`
    /// back to automatic), from the palette and the title bar.
    pub fn set_working_offline(&self, offline: bool) {
        self.settings.update_app(|s| {
            s.network_mode = if offline {
                irori_core::NetworkMode::Offline
            } else {
                irori_core::NetworkMode::Auto
            };
        });
    }

    /// Follow a changed `iroriNetworkMode` at once: probe (or not), pause
    /// downloads going offline and take them up again coming back.
    async fn follow_network_mode(&self) {
        let was_online = self.is_online_now();
        let online = self.check_connectivity().await;
        self.pause_downloads_while_offline(was_online, online);
        if self.working_offline() {
            self.web.aria2.shutdown().await;
        }
        if online && !was_online {
            self.downloads_wake.notify_one();
            self.web.notify_wake();
        }
    }

    /// Pause both store downloads and web/torrent downloads together.
    pub fn pause_all_downloads(&self) {
        self.auto_paused.store(false, Ordering::Relaxed);
        self.web_auto_paused.store(false, Ordering::Relaxed);
        if !self.downloads.lock().active.is_empty() {
            self.pause_downloads();
        }
        if self.web.has_active() {
            self.web.pause_web_downloads();
        }
    }

    /// Resume both store downloads and web/torrent downloads together.
    pub fn resume_all_downloads(&self) {
        self.auto_paused.store(false, Ordering::Relaxed);
        self.web_auto_paused.store(false, Ordering::Relaxed);
        self.resume_downloads();
        self.web.resume_web_downloads();
    }

    /// Whether ANY store download, file extra download, or web download /
    /// extraction / setup installation is actively running or unpaused in queue.
    pub fn has_active_transfers(&self) -> bool {
        let store_active = {
            let q = self.downloads.lock();
            !q.paused && !q.active.is_empty()
        };
        let files_active = self.files.lock().list.iter().any(FileDownload::is_active);
        let web_active = self.web.has_busy_or_unpaused_work();
        store_active || files_active || web_active
    }

    /// Gracefully stop active web downloads and shut down any on-demand `aria2c`
    /// daemon before application exit.
    pub async fn shutdown(&self) {
        self.web.cancel_torrent_preview();
        self.web.pause_web_downloads_for_shutdown();
        self.web.aria2.shutdown().await;
        self.ext_host.shutdown().await;
        self.boot_guard.clear_after_first_frame();
        for hook in self.extensions.launch_hooks() {
            hook.on_shutdown(self);
        }
    }

    /// Reconcile the dynamic bandwidth budget across `SharedRateLimiter` (`depot`)
    /// and `aria2c` so combined throughput stays within `1x maxDownloadSpeed`.
    pub(crate) fn reconcile_bandwidth_limits(&self) {
        let total_cap = u64::from(self.settings.app().max_download_speed) * 1024;
        let depot_active = {
            let store_running = self
                .downloads
                .lock()
                .active
                .iter()
                .any(|d| d.state == DownloadState::Running);
            let file_running = self
                .files
                .lock()
                .list
                .iter()
                .any(|f| f.state == FileState::Running);
            let direct_running = self.web.has_running_direct();
            store_running || file_running || direct_running
        };
        let aria2_active = self.web.has_running_bt() || self.web.aria2.has_active_leases();
        let (depot_cap, aria2_cap) = split_bandwidth_budget(total_cap, depot_active, aria2_active);
        self.rate_limiter.set_limit(depot_cap);
        if aria2_active {
            let aria2 = self.web.aria2.clone();
            self.spawn(async move {
                aria2.set_global_download_limit(aria2_cap).await;
            });
        }
    }

    pub(crate) fn current_aria2_cap(&self) -> u64 {
        let total_cap = u64::from(self.settings.app().max_download_speed) * 1024;
        let depot_active = self
            .downloads
            .lock()
            .active
            .iter()
            .any(|d| d.state == DownloadState::Running)
            || self
                .files
                .lock()
                .list
                .iter()
                .any(|f| f.state == FileState::Running)
            || self.web.has_running_direct();
        split_bandwidth_budget(total_cap, depot_active, true).1
    }

    /// The connection as last probed, whatever the network mode.
    fn is_online_now(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    /// What Irori knows about its own new versions.
    pub fn app_update(&self) -> AppUpdateStatus {
        self.app_update
            .status(self.settings.app().check_for_app_updates)
    }

    /// Ask GitHub for a new version of Irori now, however recent the last
    /// check ("Check now").
    pub async fn check_app_update(&self) -> anyhow::Result<AppUpdateStatus> {
        self.check_app_update_with_kind(irori_core_io::github_releases::CheckKind::Manual)
            .await
    }

    async fn check_app_update_with_kind(
        &self,
        check: irori_core_io::github_releases::CheckKind,
    ) -> anyhow::Result<AppUpdateStatus> {
        self.app_update.set_checking(true);
        self.bus.emit(Event::AppUpdateChanged);
        let result = self.app_update.check(check).await;
        self.app_update.set_checking(false);
        self.bus.emit(Event::AppUpdateChanged);
        result.map(|()| self.app_update())
    }

    /// Download the newer Irori, check it against the release's checksums
    /// and unpack it beside this install, to go in at the next restart
    /// ([`self_update`]). Only for installs no package manager updates.
    pub async fn install_app_update(&self) -> anyhow::Result<()> {
        use anyhow::Context as _;
        use std::sync::atomic::AtomicU8;
        if self.is_online() && self.app_update.kind().can_check_manually() {
            if let Err(e) = self
                .app_update
                .check(irori_core_io::github_releases::CheckKind::Manual)
                .await
            {
                tracing::debug!("refreshing latest release before install: {e:#}");
            } else {
                self.bus.emit(Event::AppUpdateChanged);
            }
        }
        let status = self.app_update();
        let Some(release) = status.available else {
            anyhow::bail!("There is no newer Irori to install");
        };
        let Some(layout) = self.app_update.layout().cloned() else {
            anyhow::bail!("This copy of Irori is updated another way");
        };
        if !self.app_update.try_begin_install() {
            return Ok(());
        }
        self.bus.emit(Event::AppUpdateChanged);
        // Only whole percents reach the UI.
        let shown = Arc::new(AtomicU8::new(u8::MAX));
        let (b, seen) = (self.clone(), shown.clone());
        let progress: irori_core::install::ProgressSink = Arc::new(move |p| {
            let Some(percent) = p.percent.map(|p| p.clamp(0., 100.) as u8) else {
                return;
            };
            if seen.swap(percent, Ordering::Relaxed) != percent {
                b.app_update.set_install(SelfInstall::Downloading {
                    percent: Some(percent),
                });
                b.bus.emit(Event::AppUpdateChanged);
            }
        });
        let staged = self_update::stage(
            &self_update::Source::default(),
            &layout,
            self.app_update.current(),
            &release.version,
            std::env::consts::ARCH,
            &progress,
            &irori_core::CancellationToken::new(),
        )
        .await
        .and_then(|staged| {
            irori_core_io::json_store::write(self.app_update.staged_record(), &staged)
                .context("Couldn't save the update")?;
            Ok(staged)
        });
        let result = match staged {
            Ok(staged) => {
                self.app_update.set_install(SelfInstall::Ready {
                    version: staged.version,
                });
                Ok(())
            }
            Err(e) => {
                tracing::warn!("installing Irori {}: {e:#}", release.version);
                self.app_update.set_install(SelfInstall::Failed {
                    error: format!("{e:#}"),
                });
                Err(e)
            }
        };
        self.bus.emit(Event::AppUpdateChanged);
        result
    }

    /// Start what puts the downloaded update in once Irori has quit; the
    /// caller quits right after. Blocking: it may copy the helper.
    pub fn restart_into_app_update(&self) -> anyhow::Result<()> {
        use anyhow::Context as _;
        if !self.app_update.try_begin_restart() {
            anyhow::bail!("Already restarting into the update");
        }
        let record = self.app_update.staged_record().to_path_buf();
        let result = (|| -> anyhow::Result<()> {
            let staged: self_update::Staged = irori_core_io::json_store::read(&record)?
                .context("No update is waiting for a restart")?;
            self_update::start_helper(&staged, &record)
        })();
        if result.is_err() {
            self.app_update.finish_restart_failed();
        }
        result
    }

    /// Launch the detected package manager's update command in a detached
    /// system terminal window (Linux).
    pub fn run_app_update_in_terminal(&self) -> anyhow::Result<()> {
        self.app_update.run_in_terminal()
    }

    /// Stop announcing `version` of Irori; a later one is announced again.
    pub fn dismiss_app_update(&self, version: &str) {
        self.app_update.dismiss(version);
        self.bus.emit(Event::AppUpdateChanged);
    }

    /// The daily check, for installs the system doesn't update, while online
    /// and with the setting on.
    async fn check_app_update_when_due(&self) {
        if !self.is_online()
            || !self.settings.app().check_for_app_updates
            || !self.app_update.kind().checks()
            || !self.app_update.due(irori_core::util::unix_now())
        {
            return;
        }
        if let Err(e) = self
            .check_app_update_with_kind(irori_core_io::github_releases::CheckKind::Automatic)
            .await
        {
            tracing::info!("checking for a new version of Irori: {e:#}");
        }
    }

    /// Update the anticheat and known-fixes databases when their published
    /// checksums change (at most once per 24 hours when both cache files exist).
    pub(crate) async fn refresh_compat_data(&self) {
        if cfg!(windows) || !self.is_online() {
            return;
        }
        const TTL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
        let cache = &irori_core::Paths::get().cache;
        let files = [
            cache.join("anticheat").join("areweanticheatyet.json"),
            cache.join("known_fixes").join("known_fixes.json"),
        ];
        let now = std::time::SystemTime::now();
        let all_fresh = files.iter().all(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age < TTL)
        });
        if all_fresh {
            return;
        }
        match irori_extras::releases::fetch().await {
            Ok(info) => {
                let ac_ok =
                    match irori_extras::anticheat::refresh(Some(&info.anticheat_files.sha_linux))
                        .await
                    {
                        Ok(_) => true,
                        Err(e) => {
                            tracing::warn!("anticheat data: {e:#}");
                            false
                        }
                    };
                let kf_ok =
                    match irori_extras::known_fixes::refresh(Some(&info.known_fixes_sha)).await {
                        Ok(_) => true,
                        Err(e) => {
                            tracing::warn!("known fixes data: {e:#}");
                            false
                        }
                    };
                if ac_ok && kf_ok {
                    let stamp = std::time::SystemTime::now();
                    for p in &files {
                        if let Ok(f) = std::fs::File::options().write(true).open(p)
                            && let Err(e) = f.set_modified(stamp)
                        {
                            tracing::warn!("updating compat cache mtime {}: {e}", p.display());
                        }
                    }
                }
            }
            Err(e) => tracing::info!("release data unavailable: {e:#}"),
        }
    }

    /// Pause store and web download queues when the connection drops and resume
    /// them when it returns, unless the user paused them themselves.
    fn pause_downloads_while_offline(&self, was_online: bool, online: bool) {
        if was_online && !online {
            let mut paused_any = false;
            if !self.downloads().paused && self.downloads().current().is_some() {
                self.auto_paused.store(true, Ordering::Relaxed);
                self.pause_downloads();
                paused_any = true;
            }
            let web_should_pause = self.web.has_offline_pausable_work();
            if web_should_pause {
                self.web_auto_paused.store(true, Ordering::Relaxed);
                self.web.pause_web_downloads_for_offline();
                paused_any = true;
            } else {
                let aria2 = self.web.aria2.clone();
                self.spawn(async move { aria2.shutdown().await });
            }
            if paused_any {
                let notice = if self.working_offline() {
                    irori_core::Notice::new(irori_core::NoticeLevel::Warning, "Downloads paused")
                        .message(
                            "Irori is working offline. Downloads resume when you work online again.",
                        )
                        .keys(
                            "shell.notice.downloads_paused",
                            Some("shell.notice.downloads_paused_working_offline"),
                            &[],
                        )
                } else {
                    irori_core::Notice::new(irori_core::NoticeLevel::Warning, "Downloads paused")
                        .message("You're offline. Downloads resume when the connection is back.")
                        .keys(
                            "shell.notice.downloads_paused",
                            Some("shell.notice.downloads_paused_message"),
                            &[],
                        )
                };
                self.bus.notice(notice);
            }
        } else if online && !was_online {
            if self.auto_paused.swap(false, Ordering::Relaxed) {
                self.resume_downloads();
            }
            if self.web_auto_paused.swap(false, Ordering::Relaxed) {
                self.web.resume_web_downloads_from_offline();
            }
        }
    }

    pub(crate) async fn check_connectivity(&self) -> bool {
        let ok = match decided_online(self.settings.app().network_mode) {
            Some(ok) => ok,
            None if self.isolated => return self.is_online_now(),
            None => match crate::network::is_online().await {
                Some(online) => online,
                None => irori_core_io::http::client()
                    .head("https://www.gstatic.com/generate_204")
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                    .is_ok(),
            },
        };
        if self.online.swap(ok, Ordering::Relaxed) != ok {
            if ok {
                self.metadata.queue_scores(false);
            }
            self.bus.emit(Event::Connectivity(ok));
        }
        ok
    }

    /// If a `refresh_all` is currently running, defer a library rebuild to it
    /// via `refresh_dirty` (`SeqCst`) so no `LibraryChanged`/`GameChanged` event
    /// is lost across subscribe, drain, or guard-drop boundaries. Returns `true`
    /// when the caller should skip calling `rebuild_library()`.
    fn defer_rebuild_to_refresh(&self) -> bool {
        if self.refresh_in_progress.load(Ordering::SeqCst) > 0 {
            self.refresh_dirty.store(true, Ordering::SeqCst);
            if self.refresh_in_progress.load(Ordering::SeqCst) > 0 {
                return true;
            }
            if !self.refresh_dirty.swap(false, Ordering::SeqCst) {
                return true;
            }
        }
        false
    }

    /// Refresh every logged-in store's catalogue.
    pub async fn refresh_all(&self, full: bool) {
        struct RefreshGuard<'a>(&'a std::sync::atomic::AtomicUsize);
        impl Drop for RefreshGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.refresh_in_progress.fetch_add(1, Ordering::SeqCst);
        let _guard = RefreshGuard(&self.refresh_in_progress);
        let mut rx = self.subscribe();

        let offline = self.working_offline();
        let stores = self.stores();
        let jobs = stores
            .into_iter()
            .filter(|s| s.is_logged_in() || s.runner() == Runner::Sideload)
            .filter(|s| !offline || s.descriptor().capabilities.refreshes_offline)
            .map(|s| {
                let b = self.clone();
                async move {
                    let runner = s.runner();
                    let result = s.refresh(full).await;
                    if let Err(e) = &result {
                        tracing::warn!("refreshing {}: {e:#}", s.descriptor().display_name);
                    }
                    b.note_login(&runner, result.as_ref().err());
                }
            });
        futures::future::join_all(jobs).await;
        let playtime_changed = self.sync_store_playtime(offline).await;
        let mut saw_change = full || playtime_changed;
        loop {
            match rx.try_recv() {
                Ok(Event::LibraryChanged(_) | Event::GameChanged(_)) => saw_change = true,
                Ok(_) => {}
                Err(broadcast::error::TryRecvError::Lagged(_)) => saw_change = true,
                Err(
                    broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed,
                ) => break,
            }
        }
        saw_change |= self.refresh_dirty.swap(false, Ordering::SeqCst);
        if saw_change {
            self.rebuild_library();
        }
        drop(_guard);
        if self.refresh_in_progress.load(Ordering::SeqCst) == 0
            && self.refresh_dirty.swap(false, Ordering::SeqCst)
        {
            self.rebuild_library();
        }
        if !offline {
            self.refresh_updates().await;
        }
        self.spawn_blocking(irori_core::util::release_freed_memory);
    }

    /// Games with a pending update (cached; refreshed with the library).
    pub fn updates(&self) -> Arc<std::collections::HashSet<irori_core::GameId>> {
        self.updates.read().clone()
    }

    /// Stores whose last update check failed.
    pub fn update_check_failures(&self) -> Vec<Runner> {
        self.update_check_failed.read().clone()
    }

    /// Stop offering updates for `id`, as its setting does.
    pub fn ignore_game_updates(&self, id: &irori_core::GameId) {
        self.settings
            .set_game_value(id, "ignoreGameUpdates", Some(serde_json::Value::Bool(true)));
        self.forget_update(id);
        self.bus
            .emit(Event::LibraryUpdated(self.library().revision));
    }

    /// `id` has no update to offer any more.
    fn forget_update(&self, id: &irori_core::GameId) {
        let mut set = (**self.updates.read()).clone();
        if set.remove(id) {
            *self.updates.write() = Arc::new(set);
        }
    }

    pub async fn refresh_store(&self, runner: &Runner, full: bool) -> anyhow::Result<()> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        let refreshes_offline = store.descriptor().capabilities.refreshes_offline;
        if !refreshes_offline {
            self.ensure_online()?;
        }
        let result = store.refresh(full).await;
        self.note_login(runner, result.as_ref().err());
        result?;
        if (!self.working_offline() || refreshes_offline) && store.is_logged_in() {
            self.sync_single_store_playtime(&store).await;
        }
        self.rebuild_library();
        Ok(())
    }

    /// Record that `runner` handed an install, uninstall, or verify request to
    /// its external client at unix timestamp `now`.
    pub(crate) fn note_client_action(&self, runner: Runner, now: u64) {
        self.recent_client_actions.lock().insert(runner, now);
        self.last_client_action_at.store(now, Ordering::Release);
        self.last_client_rescan_at.store(0, Ordering::Release);
    }

    /// Whether an external client install, uninstall, or verify action ran
    /// within the fallback rescan window. Lock-free so window activation incurs
    /// zero work on normal Alt-Tabs.
    pub fn has_recent_client_action(&self) -> bool {
        let last = self.last_client_action_at.load(Ordering::Acquire);
        if last == 0 {
            return false;
        }
        irori_core::util::unix_now().saturating_sub(last) <= CLIENT_ACTION_RESCAN_WINDOW_SECS
    }

    fn due_client_action_runners(&self, now: u64) -> Vec<Runner> {
        let mut map = self.recent_client_actions.lock();
        map.retain(|_, ts| now.saturating_sub(*ts) <= CLIENT_ACTION_RESCAN_WINDOW_SECS);
        if map.is_empty() {
            self.last_client_action_at.store(0, Ordering::Release);
            return Vec::new();
        }
        let prev = self.last_client_rescan_at.load(Ordering::Acquire);
        if prev != 0 && now.saturating_sub(prev) < CLIENT_ACTION_RESCAN_COOLDOWN_SECS {
            return Vec::new();
        }
        self.last_client_rescan_at.store(now, Ordering::Release);
        map.keys().cloned().collect()
    }

    /// Re-read local installation manifests for stores that recently handed an
    /// install, uninstall, or verify request to their external client (such as
    /// Steam). Runs disk-only with zero network requests.
    pub async fn rescan_after_client_action(&self) {
        let runners = self.due_client_action_runners(irori_core::util::unix_now());
        if runners.is_empty() {
            return;
        }
        let mut any_changed = false;
        for runner in runners {
            let Some(store) = self.store(&runner) else {
                continue;
            };
            match store.rescan_local().await {
                Ok(changed) => any_changed |= changed,
                Err(e) => tracing::warn!(
                    "rescanning {} after client action: {e:#}",
                    store.descriptor().display_name
                ),
            }
        }
        if any_changed {
            self.rebuild_library();
        }
    }

    /// Refresh one account of a store (`slot` from [`irori_core::Store<irori_settings_schema::GameSettings>::accounts`]).
    pub async fn refresh_account(
        &self,
        runner: &Runner,
        slot: &str,
        full: bool,
    ) -> anyhow::Result<()> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        self.ensure_online()?;
        let result = store.refresh_account(slot, full).await;
        self.note_login(runner, result.as_ref().err());
        result?;
        if store.is_logged_in() {
            self.sync_single_store_playtime(&store).await;
        }
        self.rebuild_library();
        Ok(())
    }

    /// Enable local Steam library detection (`iroriSteamLocal = true`), scan
    /// local Steam libraries, and report whether Steam is now available (local
    /// install found on disk or a Steam account signed in).
    pub async fn connect_steam_local(&self) -> anyhow::Result<bool> {
        self.settings.update_app(|s| s.steam_local = true);
        let Some(steam) = self.store(&Runner::Steam) else {
            return Ok(false);
        };
        steam.set_active(true).await?;
        if steam.is_logged_in() {
            self.sync_single_store_playtime(&steam).await;
        }
        self.rebuild_library();
        Ok(steam.is_logged_in())
    }

    /// Disconnect a single store: sign out every account, stop local Steam
    /// detection (for Steam), clear embedded store browser cookies, and
    /// rebuild the library. Installed game files on disk are never deleted.
    pub async fn disconnect_store(&self, runner: &Runner) -> anyhow::Result<()> {
        self.disconnect_one(runner).await?;
        self.rebuild_library();
        Ok(())
    }

    /// Disconnect every store in `runners` and rebuild the library once.
    /// Continues across stores if one fails, returning the combined error.
    pub async fn disconnect_all_stores(&self, runners: &[Runner]) -> anyhow::Result<()> {
        let mut errors: Vec<String> = Vec::new();
        for runner in runners {
            if let Err(e) = self.disconnect_one(runner).await {
                errors.push(format!("{}: {e:#}", self.store_display_name(runner)));
            }
        }
        self.rebuild_library();
        if errors.is_empty() {
            Ok(())
        } else {
            anyhow::bail!("{}", errors.join("; "))
        }
    }

    async fn disconnect_one(&self, runner: &Runner) -> anyhow::Result<()> {
        // Flip `steam_local` off before `disconnect()` so any internal scan
        // during optional-account logout skips disk scanning and watchers.
        if *runner == Runner::Steam {
            self.settings.update_app(|s| s.steam_local = false);
        }
        if let Some(store) = self.store(runner) {
            store.disconnect().await?;
        }
        self.forget_expired_login(runner);
        let profile = irori_core::Paths::get().store_window_dir(runner);
        let _ = self
            .spawn_blocking(
                move || match irori_core_io::fs_guard::remove_dir_all(&profile) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(e),
                },
            )
            .await;
        Ok(())
    }

    /// Tell the user about updates that appeared since the last check.
    fn notice_new_updates(&self, new: &[irori_core::GameId]) {
        let notice = match new {
            [] => return,
            [id] => {
                let title = self
                    .game(id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| id.app_name.to_string());
                Notice::new(NoticeLevel::Info, format!("Update available for {title}"))
                    .keys("shell.notice.update_available", None, &[("title", &title)])
                    .game(id.clone())
            }
            many => {
                let count = many.len().to_string();
                Notice::new(
                    NoticeLevel::Info,
                    format!("Updates available for {count} games"),
                )
                .keys("shell.notice.updates_available", None, &[("count", &count)])
            }
        };
        self.bus.notice(notice);
    }

    /// Stores whose saved login was refused and needs logging in again, with
    /// the store's reason.
    pub fn expired_logins(&self) -> BTreeMap<Runner, String> {
        self.expired_logins.read().clone()
    }

    /// Forget that a store's login was refused (the user logged in again or
    /// logged out).
    pub fn forget_expired_login(&self, runner: &Runner) {
        if self.expired_logins.write().remove(runner).is_some() {
            self.bus.emit(Event::AccountChanged(runner.clone()));
        }
    }

    /// Drop discardable backend and static helper caches (SearchIndex, Steam
    /// reception, AntiCheat DB, Known Fixes, and UMU database) and hibernate
    /// any idle `irori-ext-host` workers (`in_flight == 0`). All entries
    /// rebuild lazily from disk or in-memory library state on next use.
    pub fn clear_volatile_caches(&self) {
        self.library().clear_search_index();
        self.metadata.clear_volatile_caches();
        irori_extras::anticheat::clear_cache();
        irori_extras::known_fixes::clear_cache();
        irori_runtime::umu::clear_cache();
        if self.ext_host.has_active_workers() {
            let backend = self.clone();
            self.rt.spawn(async move {
                let hibernated = backend.ext_host.hibernate_idle().await;
                if hibernated > 0 {
                    tracing::debug!(hibernated, "hibernated idle extension workers");
                }
            });
        }
    }

    /// Discover external Linux SC Controller daemon and `.sccprofile` profiles.
    pub fn sc_controller_status(&self) -> sc_controller::ScControllerStatus {
        if self.isolated {
            return sc_controller::ScControllerStatus::default();
        }
        sc_controller::detect()
    }

    /// Sync SDL controller remap profile files to disk (skipped in isolated test backends).
    pub fn sync_controller_profiles(&self, prefs: &controller_prefs::ControllerPrefs) {
        if !self.isolated {
            prefs.sync_profile_files(irori_core::Paths::get());
        }
    }

    /// Record how a call to a store ended. A refused login is remembered and
    /// reported once; a call that worked clears it.
    fn note_login(&self, runner: &Runner, error: Option<&anyhow::Error>) {
        let Some(expired) = error.and_then(SessionExpired::of) else {
            if error.is_none() {
                self.forget_expired_login(runner);
            }
            return;
        };
        let first = self
            .expired_logins
            .write()
            .insert(runner.clone(), expired.reason.clone())
            .is_none();
        if !first {
            return;
        }
        let store = self.store_display_name(runner);
        self.bus.emit(Event::AccountChanged(runner.clone()));
        self.bus.notice(
            Notice::new(NoticeLevel::Warning, format!("Log in to {store} again"))
                .message(expired.reason.clone())
                .keys(
                    "shell.notice.login_expired",
                    Some("shell.notice.login_expired_message"),
                    &[("store", &store)],
                )
                .account(runner.clone()),
        );
    }
}

#[cfg(test)]
pub(crate) use background::drain_library_burst;
pub(crate) use downloads::split_bandwidth_budget;

#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "downloads/web_tests.rs"]
mod web_downloads_tests;
