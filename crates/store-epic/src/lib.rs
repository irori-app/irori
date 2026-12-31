//! Epic Games Store backend, built on the native [`irori_epic_api`] client
//! and the [`irori_depot`] download engine.
//!
//! State lives in `Paths::store_config_dir(Runner::Legendary)` (see
//! [`state`]): the signed-in session, the account's apps, the install
//! records and the installed builds' manifests. API responses are cached in
//! `Paths::store_cache_dir(Runner::Legendary)`.

mod achievements;
mod builds;
mod cache;
mod deploy;
mod egl_sync;
mod extra;
mod heroic_import;
mod install_info;
mod launch;
mod metadata;
mod overlay;
mod playtime;
mod prepare;
mod refresh;
mod rockstar;
mod run;
mod saves;
mod state;
mod store_impl;
mod ubisoft;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use irori_core::{
    Event, EventBus, GameInfo, Paths, Runner, SessionExpired, Store as _, UserInfo, util,
};
use irori_epic_api::library::GameRecord;
use irori_epic_api::{Client, Endpoints, Identity, Manifest, ManifestInfo, Session};
use irori_settings_schema::SettingsFn;
use parking_lot::{Mutex, RwLock};
use serde_json::Value;

use crate::cache::TimedCache;
use crate::state::{InstalledGame, InstalledMap, Layout};

pub(crate) use prepare::FirstLaunchInputs;

/// Name of the second Epic Games Launcher's data folder under `%LOCALAPPDATA%`.
pub use irori_epic_api::egl::V2_DATA_DIR as EGL2_DATA_DIR;
pub use overlay::{EOS_OVERLAY_APP_NAME, EosOverlayStatus};

const SIX_HOURS: Duration = Duration::from_secs(6 * 3600);
const SEVEN_DAYS: Duration = Duration::from_secs(7 * 24 * 3600);
const STATUS_TTL: Duration = Duration::from_secs(60);
/// Manifests fetched for the install dialog are reused by the install.
const BUILD_TTL: Duration = Duration::from_secs(10 * 60);
/// Maximum number of parsed manifests kept in memory at once.
const MAX_CACHED_BUILDS: usize = 8;
const SETUP_MARKER: &str = ".irori-legendary-setup.json";
const EA_INSTALLER: (&str, &str) = (
    "EAappInstaller.exe",
    "https://origin-a.akamaihd.net/EA-Desktop-Client-Download/installer-releases/EAappInstaller.exe",
);
const UBISOFT_INSTALLER: (&str, &str) = (
    "UbisoftConnectInstaller.exe",
    "https://static3.cdn.ubi.com/orbit/launcher_installer/UbisoftConnectInstaller.exe",
);
/// Ubisoft Connect inside a prefix's `drive_c`.
const UBISOFT_CONNECT_EXE: &str =
    r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe";
const OVERRIDES_URL: &str = "https://heroic.legendary.gl/v1/version.json";
const SDL_URL: &str = "https://heroic.legendary.gl/v1/sdl";
const UMU_API: &str = "https://umu.openwinecomponents.org/umu_api.php";

/// A build's manifest as downloaded.
pub(crate) struct FetchedBuild {
    pub info: ManifestInfo,
    pub bytes: Vec<u8>,
    pub manifest: Manifest,
}

/// Cached manifest entry with fetch time (TTL) and last-use time (LRU).
struct CachedBuild {
    fetched_at: Instant,
    last_used: Instant,
    build: Arc<FetchedBuild>,
}

#[derive(Default)]
struct State {
    /// Compact per-platform build versions (`platform -> app_name -> build_version`)
    /// retained in RAM so update checks and EGL sync stay O(1) without per-game
    /// `BTreeMap` nodes or holding full [`GameRecord`] trees permanently in memory.
    versions: metadata::Assets,
    /// Lightweight digest of the persisted `library.json` records used to skip
    /// reloading `library.json` on unchanged incremental refreshes.
    sync_fingerprint: Option<refresh::SyncFingerprint>,
    installed: InstalledMap,
    games: HashMap<String, Arc<GameInfo>>,
}

impl State {
    fn version(&self, app: &str, platform: &str) -> Option<&str> {
        self.versions
            .get(platform)
            .and_then(|apps| apps.get(app))
            .map(String::as_str)
    }

    /// Publish fresh `GameInfo`s and compact version index from `records`,
    /// letting callers drop the full `GameRecord` list immediately afterward.
    fn recompose_from<'a>(&mut self, records: impl IntoIterator<Item = &'a GameRecord> + Clone) {
        let owned: HashSet<&str> = records
            .clone()
            .into_iter()
            .map(|r| r.app_name.as_str())
            .collect();
        let assets = metadata::assets_of(records.clone());
        let sync_fingerprint = refresh::SyncFingerprint::from_records(records.clone());
        let mut games: HashMap<String, Arc<GameInfo>> = HashMap::with_capacity(owned.len());
        for rec in records {
            if let Some(g) = metadata::compose_record(rec, &self.installed, &owned, &assets) {
                games.insert(rec.app_name.clone(), Arc::new(g));
            }
        }
        self.versions = assets;
        self.sync_fingerprint = sync_fingerprint;
        self.games = games;
    }

    fn clear_library(&mut self) {
        self.versions.clear();
        self.sync_fingerprint = None;
        self.games.clear();
    }
}

/// The Epic Games Store. Construct with [`EpicStore::new`]; the EOS overlay
/// and EGL sync functions are exposed for the settings UI.
pub struct EpicStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    weak: Weak<EpicStore>,
    endpoints: Endpoints,
    state: RwLock<State>,
    user: RwLock<Option<UserInfo>>,
    /// The session, locked while a token refresh is in flight.
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    client: Mutex<Option<Client>>,
    install_info: TimedCache,
    extra_info: TimedCache,
    overrides: TimedCache,
    umu: TimedCache,
    achievement_cache: irori_core_io::achievement_cache::AchievementCache,
    builds: Mutex<HashMap<String, CachedBuild>>,
    service_status: Mutex<Option<(Instant, bool)>>,
    list_lock: tokio::sync::Mutex<()>,
    /// Serialises read-modify-write of the install records.
    files_lock: tokio::sync::Mutex<()>,
    /// Serialises the playtime upload queue.
    playtime_lock: tokio::sync::Mutex<()>,
}

impl EpicStore {
    /// Create the store using Irori's standard directories.
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_layout(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(&Runner::Legendary),
                cache: paths.store_cache_dir(&Runner::Legendary),
                tools: paths.tools_dir(),
            },
            Endpoints::default(),
        )
    }

    /// The store of one more account, keeping its login, installs and
    /// caches in `config` and `cache`; shared tools stay in Irori's
    /// directories.
    pub fn for_account(
        bus: EventBus,
        settings: SettingsFn,
        config: PathBuf,
        cache: PathBuf,
    ) -> Arc<Self> {
        Self::with_layout(
            bus,
            settings,
            Layout {
                config,
                cache,
                tools: Paths::get().tools_dir(),
            },
            Endpoints::default(),
        )
    }

    fn with_layout(
        bus: EventBus,
        settings: SettingsFn,
        layout: Layout,
        endpoints: Endpoints,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            bus,
            settings,
            install_info: TimedCache::new(layout.install_info_cache(), Some(SIX_HOURS)),
            extra_info: TimedCache::new(layout.extra_info_cache(), Some(SIX_HOURS)),
            overrides: TimedCache::new(layout.overrides_cache(), Some(SEVEN_DAYS)),
            umu: TimedCache::new(layout.umu_cache(), Some(SIX_HOURS)),
            achievement_cache: irori_core_io::achievement_cache::AchievementCache::new(
                layout.cache.join("achievements.json"),
                achievements::MAX_AGE_SECS,
            ),
            layout,
            weak: weak.clone(),
            endpoints,
            state: RwLock::new(State::default()),
            user: RwLock::new(None),
            session: tokio::sync::Mutex::new(None),
            client: Mutex::new(None),
            builds: Mutex::new(HashMap::new()),
            service_status: Mutex::new(None),
            list_lock: tokio::sync::Mutex::new(()),
            files_lock: tokio::sync::Mutex::new(()),
            playtime_lock: tokio::sync::Mutex::new(()),
        })
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        irori_core_io::store_helpers::blocking(f).await
    }

    // ---- clients and sessions -----------------------------------------

    /// The API client, with the launcher identity the overrides service
    /// publishes (its user agent and label; sign-in always uses the
    /// built-in client so tokens stay valid).
    async fn client(&self) -> Result<Client> {
        let timeout = irori_core_io::net::timeout_or(irori_epic_api::DEFAULT_TIMEOUT);
        if let Some(c) = self.client.lock().clone() {
            // A changed `iroriNetworkTimeout` takes effect on the next call.
            if c.timeout() == timeout {
                return Ok(c);
            }
            let c = c.with_timeout(timeout)?;
            *self.client.lock() = Some(c.clone());
            return Ok(c);
        }
        let mut identity = Identity::default();
        if let Some(Value::Object(mut egl)) = self.egl_config().await {
            egl.remove("client_id");
            egl.remove("client_secret");
            identity.apply_overrides(&Value::Object(egl));
        }
        let mut client =
            Client::with_endpoints(identity, self.endpoints.clone())?.with_timeout(timeout)?;
        let language = (self.settings)().ui_language.clone();
        if let Some((lang, country)) = language.split_once(['-', '_']) {
            client.language = lang.to_string();
            client.country = country.to_uppercase();
        } else if !language.is_empty() {
            client.language = language;
        }
        *self.client.lock() = Some(client.clone());
        Ok(client)
    }

    /// A valid session, refreshing the access token when it is about to
    /// expire.
    async fn session(&self) -> Result<Arc<Session>> {
        let mut guard = self.session.lock().await;
        let session = guard
            .clone()
            .context("You are not signed in to Epic Games")?;
        if !session.needs_refresh(util::unix_now()) {
            return Ok(session);
        }
        let fresh = match self.client().await?.refresh(&session).await {
            Ok(s) => Arc::new(s),
            Err(e) => {
                // The launcher tells the user once and offers to log in again.
                if let Some(rejected) = e.downcast_ref::<irori_epic_api::SignInRejected>() {
                    return Err(SessionExpired::new(Runner::Legendary, rejected.0.clone()).into());
                }
                return Err(e.context("Your Epic Games session could not be renewed"));
            }
        };
        let layout = self.layout.clone();
        let saved = Arc::clone(&fresh);
        Self::blocking(move || state::write_session(&layout, &saved)).await??;
        *guard = Some(Arc::clone(&fresh));
        Ok(fresh)
    }

    /// Hands out fresh sessions to long downloads (chunk signing).
    fn session_source(&self) -> irori_epic_api::install::SessionSource {
        let weak = self.weak.clone();
        Arc::new(move || {
            let weak = weak.clone();
            Box::pin(async move {
                let this = weak.upgrade().context("the Epic store was closed")?;
                this.session().await.map(|s| (*s).clone())
            })
        })
    }

    // ---- state ---------------------------------------------------------

    /// Load the session, library and install state from disk.
    async fn load(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (session, session_on_disk, records, installed) = Self::blocking(move || {
            let session = state::read_session(&layout);
            let session_on_disk = layout.session_json().is_file();
            let records = if session.is_some() || session_on_disk {
                state::read_library(&layout)
            } else {
                Vec::new()
            };
            let installed = state::read_installed(&layout);
            (session, session_on_disk, records, installed)
        })
        .await
        .context("loading the Epic library")?;
        *self.user.write() = session.as_ref().map(|s| UserInfo {
            account_id: s.account_id.clone(),
            display_name: s.display_name.clone(),
        });
        let show_library = session.is_some() || session_on_disk;
        *self.session.lock().await = session.map(Arc::new);
        let mut state = self.state.write();
        state.installed = installed;
        if show_library {
            state.recompose_from(records.iter());
        } else {
            state.clear_library();
        }
        Ok(())
    }

    /// Re-read the install records and publish them.
    async fn reload_installed(&self) {
        let layout = self.layout.clone();
        let signed_in = self.user.read().is_some();
        let Ok((installed, records, show_library)) = Self::blocking(move || {
            let show_library = signed_in || layout.session_json().is_file();
            let installed = state::read_installed(&layout);
            let records = if show_library {
                state::read_library(&layout)
            } else {
                Vec::new()
            };
            (installed, records, show_library)
        })
        .await
        else {
            return;
        };
        {
            let mut state = self.state.write();
            state.installed = installed;
            if show_library {
                state.recompose_from(records.iter());
            } else {
                state.clear_library();
            }
        }
        self.bus.emit(Event::LibraryChanged(Runner::Legendary));
    }

    /// Change the install records, persist them and publish the result.
    async fn update_installed(&self, change: impl FnOnce(&mut InstalledMap)) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        change(&mut installed);
        let layout = self.layout.clone();
        let signed_in = self.user.read().is_some();
        let (installed, records, show_library) =
            Self::blocking(move || -> Result<(InstalledMap, Vec<GameRecord>, bool)> {
                let show_library = signed_in || layout.session_json().is_file();
                state::write_installed(&layout, &installed)?;
                let records = if show_library {
                    state::read_library(&layout)
                } else {
                    Vec::new()
                };
                Ok((installed, records, show_library))
            })
            .await??;
        {
            let mut state = self.state.write();
            state.installed = installed;
            if show_library {
                state.recompose_from(records.iter());
            } else {
                state.clear_library();
            }
        }
        self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        Ok(())
    }

    fn installed_entry(&self, app: &str) -> Option<InstalledGame> {
        self.state.read().installed.get(app).cloned()
    }

    fn require_game(&self, app: &str) -> Result<Arc<GameInfo>> {
        self.game(app)
            .with_context(|| format!("{app} is not in your Epic Games library"))
    }

    fn require_installed(&self, app: &str) -> Result<(Arc<GameInfo>, InstalledGame)> {
        let game = self.require_game(app)?;
        let installed = self
            .installed_entry(app)
            .with_context(|| format!("{} is not installed", game.title))?;
        Ok((game, installed))
    }

    // ---- extras for the UI -------------------------------------------

    /// Drop Irori's Epic API caches.
    pub async fn clear_cache(&self) -> Result<()> {
        for cache in [&self.install_info, &self.extra_info, &self.overrides] {
            cache.clear().await;
        }
        self.builds.lock().clear();
        *self.client.lock() = None;
        Ok(())
    }
}

/// Carry a Heroic user's Epic login and installs over into Irori's format:
/// converts Heroic's `legendaryConfig/legendary` directory. An existing
/// Irori login is kept; library records and installs are merged.
pub fn import_from_heroic(heroic_config_dir: &Path) -> Result<()> {
    let src = heroic_config_dir.join("legendaryConfig").join("legendary");
    let paths = Paths::get();
    let layout = Layout {
        config: paths.store_config_dir(&Runner::Legendary),
        cache: paths.store_cache_dir(&Runner::Legendary),
        tools: paths.tools_dir(),
    };
    let imported = heroic_import::import_legendary_dir(&src, &layout)
        .context("importing the Epic Games login and installs from Heroic")?;
    tracing::info!(
        "Imported from Heroic: Epic login {}, {} installs, {} library entries",
        imported.login,
        imported.installs,
        imported.records
    );
    Ok(())
}

/// Background sync: add the Epic games installed with Heroic since the last
/// read, noting them in `seen`. Returns how many were added; re-initialise
/// the store afterwards so it sees them.
pub fn import_unseen_installs_from_heroic(
    heroic_config_dir: &Path,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<usize> {
    let src = heroic_config_dir.join("legendaryConfig").join("legendary");
    let paths = Paths::get();
    let layout = Layout {
        config: paths.store_config_dir(&Runner::Legendary),
        cache: paths.store_cache_dir(&Runner::Legendary),
        tools: paths.tools_dir(),
    };
    heroic_import::import_unseen_installs(&src, &layout, seen)
        .context("reading the Epic Games installs from Heroic")
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ubisoft_tests;
