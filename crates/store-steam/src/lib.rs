//! Steam library: the games the Steam client installed on this computer,
//! read from Steam's own files, plus — once the user signs in to Steam in
//! Irori — every game the account owns and the games its Steam Family
//! shares.
//!
//! Every Steam library folder (`steamapps/libraryfolders.vdf`) is scanned for
//! app manifests (`appmanifest_<id>.acf`); fully installed apps that are not
//! Steam tools (Proton, the Linux runtimes, redistributables) become library
//! entries keyed by their Steam app ID, and the folders are watched so
//! installs and removals made in Steam show at once. Playing hands the game
//! to Steam (`steam://rungameid/<id>`, or `-applaunch` with arguments), so
//! Steam starts it with its own compatibility settings, overlay and cloud
//! saves, and a [`watch`] follows the game until it ends. Installing,
//! uninstalling and verifying are handed to the Steam client
//! ([`Runner::manages_installs`] is false). Art comes from Steam's own cache,
//! else from the store. Playtime is the larger of what Steam recorded on this
//! computer (`localconfig.vdf`) and what the account reports. On Linux the
//! Proton build Steam runs a game with can be chosen ([`compat`]): only that
//! game's entry of Steam's settings is written, and only while Steam is
//! closed. Without an account, the user can let Irori read the whole
//! library from the running Steam client instead ([`client_library`]).
//! Games the user hid in Steam stay in the library, flagged
//! `store_hidden` so Irori hides them its own way ([`hidden`]).

mod account;
mod achievements;
pub mod aurelia;
pub mod bottle;
mod client;
mod client_library;
mod compat;
mod entries;
mod friends;
mod hidden;
mod library_watch;
mod scan;
pub mod signin;
mod stats_file;
mod watch;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    ClientAction, Event, EventBus, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, Paths,
    RemoveArgs, Runner, SessionExpired, Store, StoreAccount, UpdateRequest, UserInfo,
};
use irori_settings_schema::{LaunchRequest, OpContext, SettingsFn};
use irori_steam_api::{Client, Endpoints};
use parking_lot::{Mutex, RwLock};

use account::{AccountFiles, LibraryCache, LibraryGame, RemoteArt, Session};
pub use bottle::DetectedBottle;
use client::ClientLink;
use client_library::{ClientCache, ClientFiles, ClientSettings};
pub use client_library::{ClientLibraryError, ClientLibraryMode, ClientLibraryState};
pub use compat::login_switch::LocalSteamUser;
pub use compat::{
    COMMAND as LAUNCH_COMMAND, CompatTool, CompatToolState, LaunchOptionsState,
    SteamGuideOverlayState, SteamRunning, ToolSource, variable as launch_variable,
    with_dll_overrides, with_variable as with_launch_variable, without_dll_overrides,
};
pub use friends::{FriendLink, FriendState, Friends, SteamFriend};
pub use hidden::{SteamCollectionPreview, SteamCollections, SteamCollectionsInfo};

const NOT_MANAGED: &str =
    "Steam installs, updates and removes its own games. Use the Steam client for that.";

/// How long Steam's files must stay quiet before the library is read again:
/// an install or update rewrites a manifest many times.
const SETTLE: Duration = Duration::from_secs(2);

/// A refresh that isn't a full one asks Steam for the account's games at
/// most this often.
const LIBRARY_MAX_AGE: Duration = Duration::from_secs(15 * 60);

/// Heroic has no Steam library, so there is nothing to import.
pub fn import_from_heroic(_heroic_config_dir: &Path) -> Result<()> {
    Ok(())
}

#[derive(Default)]
struct Library {
    /// Steam's folder exists on this computer.
    found: bool,
    /// Existing Steam library roots from `steam_installs` and `libraryfolders.vdf`.
    libraries: Vec<PathBuf>,
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
    /// Manifest of each installed game, by app ID.
    manifests: HashMap<String, PathBuf>,
    /// Installed games Steam runs as Windows builds through Proton or a macOS
    /// Windows Steam bottle.
    windows_builds: HashSet<String>,
    /// Installed games located inside the configured macOS Windows Steam bottle.
    bottle_apps: HashSet<String>,
    /// Games Steam's cache has no cover for.
    missing_art: Vec<String>,
    /// Irori could read which games are hidden in Steam.
    hidden_known: bool,
    /// Favourites and manual collections read from Steam's local files or client.
    collections: SteamCollections,
}

/// What Irori knows about the games hidden in Steam, for the Steam card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SteamHiddenGames {
    /// Irori could read which games the user hid in Steam: from Steam's
    /// files on this computer, or from the Steam client.
    pub known: bool,
    /// Library games hidden in Steam.
    pub count: usize,
    /// A Steam account is signed in to Irori: its hidden games are read
    /// from its own files only.
    pub signed_in: bool,
    /// Steam's folder exists on this computer.
    pub steam_found: bool,
}

#[derive(Clone)]
struct AccountSlot {
    id: String,
    session: Session,
    library: Arc<LibraryCache>,
    fetched: Option<Instant>,
    expired: Option<String>,
}

mod details_cache;
use details_cache::DetailsCache;

/// Maximum number of Steam store-page `ExtraInfo` records retained in memory.
const DETAILS_CACHE_CAP: usize = 64;

/// The Steam library store.
pub struct SteamStore {
    bus: EventBus,
    settings: SettingsFn,
    /// Steam folder used instead of the configured one (tests).
    steam_dir: Option<PathBuf>,
    /// Cached resolved Steam dir (updated off UI thread) for memory-only reads.
    cached_steam_dir: RwLock<Option<PathBuf>>,
    files: AccountFiles,
    client: Option<Client>,
    library: RwLock<Arc<Library>>,
    /// Signed-in Steam accounts (`MAIN_ACCOUNT` first when present).
    account_slots: RwLock<Vec<AccountSlot>>,
    /// Cached libraries of accounts whose `session.json` exists on disk but
    /// could not be decrypted (keyring skipped or locked).
    locked_libraries: RwLock<Vec<Arc<LibraryCache>>>,
    /// True when at least one `session.json` exists on disk but could not be
    /// decrypted, keeping local manifest scanning active even if `steam_local`
    /// is disabled.
    has_locked_session: AtomicBool,
    /// Store-page remote art shared across accounts and local-only installs.
    remote_art: RwLock<Arc<HashMap<String, RemoteArt>>>,
    /// Cached `config/loginusers.vdf` entries so UI queries stay off disk.
    local_users: RwLock<HashMap<String, LocalSteamUser>>,
    /// Bounded cache of single-pass `localconfig.vdf` parses shared by
    /// `scan()`, `remote_playtime()`, and `remote_last_played()`.
    local_config_cache: Arc<Mutex<scan::LocalConfigCache>>,
    /// Serialises account add/remove operations.
    account_ops: tokio::sync::Mutex<()>,
    /// Count of currently watched Steam games started by Irori.
    active_watches: Arc<AtomicUsize>,
    /// Store pages already read, by app ID (LRU-bounded).
    details: Mutex<DetailsCache>,
    /// One refresh at a time.
    refreshing: tokio::sync::Mutex<()>,
    me: std::sync::Weak<SteamStore>,
    achievement_cache: irori_core_io::achievement_cache::AchievementCache,
    /// Watches Steam's library folders (the ones in the key).
    watcher: Mutex<Option<(Vec<PathBuf>, irori_core_io::fs_watch::WatchGuard)>>,
    /// Debounce quiet window for filesystem watch events, in milliseconds.
    watch_settle_ms: AtomicU64,
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    /// The account's friends as last read; one read at a time.
    friends: tokio::sync::Mutex<Friends>,
    client_files: ClientFiles,
    client_settings: RwLock<ClientSettings>,
    client_cache: RwLock<Arc<ClientCache>>,
    /// Steam's debugging file is in place.
    client_marker: RwLock<bool>,
    /// One read of the Steam client at a time.
    client_reading: tokio::sync::Mutex<()>,
    /// Hands links and launches to Steam.
    opener: client::Opener,
    /// Cached located optional Aurelia executable (updated off UI thread).
    aurelia_binary: RwLock<Option<aurelia::LocatedAurelia>>,
    /// Cached authentication status of the optional Aurelia CLI session.
    aurelia_session: RwLock<aurelia::AureliaSessionState>,
    /// Persisted custom Aurelia library roots outside Steam's `libraryfolders.vdf`.
    aurelia_libraries: Arc<aurelia::libraries::AureliaLibraries>,
    /// Whether this store evaluates Aurelia launches under Linux Flatpak sandbox rules.
    aurelia_in_flatpak: AtomicBool,
}

impl SteamStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        let (config, cache) = (
            paths.store_config_dir(&Runner::Steam),
            paths.store_cache_dir(&Runner::Steam),
        );
        Self::build(
            bus,
            settings,
            None,
            AccountFiles::new(&config, &cache),
            ClientFiles::new(&config, &cache),
            Endpoints::default(),
            client::Opener::System,
        )
    }

    /// A store reading the Steam installation at `steam_dir`, keeping its
    /// own files under `data` and talking to Steam at `endpoints` (tests).
    /// Links and launches are recorded, never handed to a Steam.
    pub fn with_layout(
        bus: EventBus,
        settings: SettingsFn,
        steam_dir: PathBuf,
        data: &Path,
        endpoints: Endpoints,
    ) -> Arc<Self> {
        Self::build(
            bus,
            settings,
            Some(steam_dir),
            AccountFiles::new(&data.join("config"), &data.join("cache")),
            ClientFiles::new(&data.join("config"), &data.join("cache")),
            endpoints,
            client::Opener::Recorded(Mutex::new(Vec::new())),
        )
    }

    fn build(
        bus: EventBus,
        settings: SettingsFn,
        steam_dir: Option<PathBuf>,
        files: AccountFiles,
        client_files: ClientFiles,
        endpoints: Endpoints,
        opener: client::Opener,
    ) -> Arc<Self> {
        let client = Client::with_endpoints(endpoints)
            .inspect_err(|e| tracing::warn!("Steam's web client: {e:#}"))
            .ok();
        let achievement_cache = irori_core_io::achievement_cache::AchievementCache::new(
            files.library.with_file_name("achievements.json"),
            achievements::MAX_AGE_SECS,
        );
        let aurelia_in_flatpak = matches!(opener, client::Opener::System)
            && cfg!(target_os = "linux")
            && irori_core_io::host::is_flatpak();
        let initial_steam_dir = steam_dir.clone();
        Arc::new_cyclic(|me| Self {
            achievement_cache,
            bus,
            settings,
            steam_dir,
            cached_steam_dir: RwLock::new(initial_steam_dir),
            files,
            client,
            library: RwLock::new(Arc::default()),
            account_slots: RwLock::new(Vec::new()),
            locked_libraries: RwLock::new(Vec::new()),
            has_locked_session: AtomicBool::new(false),
            remote_art: RwLock::new(Arc::new(HashMap::new())),
            local_users: RwLock::new(HashMap::new()),
            local_config_cache: Arc::new(Mutex::new(scan::LocalConfigCache::default())),
            account_ops: tokio::sync::Mutex::new(()),
            active_watches: Arc::new(AtomicUsize::new(0)),
            details: Mutex::new(DetailsCache::new(DETAILS_CACHE_CAP)),
            refreshing: tokio::sync::Mutex::new(()),
            me: me.clone(),
            watcher: Mutex::new(None),
            watch_settle_ms: AtomicU64::new(SETTLE.as_millis() as u64),
            runtime: Mutex::new(None),
            friends: tokio::sync::Mutex::new(Friends::default()),
            client_files,
            client_settings: RwLock::new(ClientSettings::default()),
            client_cache: RwLock::new(Arc::default()),
            client_marker: RwLock::new(false),
            client_reading: tokio::sync::Mutex::new(()),
            opener,
            aurelia_binary: RwLock::new(None),
            aurelia_session: RwLock::new(aurelia::AureliaSessionState::Unknown),
            aurelia_libraries: Arc::new(aurelia::libraries::AureliaLibraries::new()),
            aurelia_in_flatpak: AtomicBool::new(aurelia_in_flatpak),
        })
    }

    /// Drop cached Steam store-page details to release memory (e.g. on tray
    /// hide or logout).
    pub fn clear_details_cache(&self) {
        self.details.lock().clear();
        self.local_config_cache.lock().clear();
    }

    /// Whether reading Steam's local installation and watching `steamapps` is
    /// enabled (`iroriSteamLocal`).
    pub(crate) fn local_enabled(&self) -> bool {
        (self.settings)().steam_local
    }

    /// Whether Irori should scan and watch local Steam library manifests: true
    /// when local Steam detection is enabled or any Steam account is signed in
    /// (including when its saved session is currently sealed and unreadable).
    pub(crate) fn scans_local(&self) -> bool {
        self.local_enabled()
            || self.has_account()
            || self.has_locked_session.load(Ordering::Relaxed)
            || self.aurelia_enabled_and_available()
    }

    #[cfg(test)]
    pub(crate) fn set_watch_settle(&self, settle: Duration) {
        self.watch_settle_ms
            .store(settle.as_millis().max(1) as u64, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn watched_folders(&self) -> Vec<PathBuf> {
        self.watcher
            .lock()
            .as_ref()
            .map(|(folders, _)| folders.clone())
            .unwrap_or_default()
    }

    /// Steam's folder: the "Steam path" setting, Flatpak Steam, or the
    /// platform's default location.
    fn steam_dir(&self) -> PathBuf {
        self.steam_dir
            .clone()
            .unwrap_or_else(|| irori_runtime::locations::steam_path(&(self.settings)()))
    }

    /// Every Steam install whose libraries are read ([`scan::steam_installs`]):
    /// only the given folder for a test store.
    fn steam_installs(&self) -> Vec<PathBuf> {
        match &self.steam_dir {
            Some(dir) => vec![dir.clone()],
            None => scan::steam_installs(&self.steam_dir(), &irori_runtime::locations::home()),
        }
    }

    /// Steam's folder: the "Steam path" setting, Flatpak Steam, or the
    /// platform's default location.
    pub fn steam_dir_path(&self) -> PathBuf {
        self.steam_dir()
    }

    /// SteamID64s in Steam's local `loginusers.vdf` that have "Remember my
    /// password" enabled, read from memory cache (no UI-thread disk I/O).
    pub fn local_remembered_steamids(&self) -> HashSet<String> {
        self.local_users
            .read()
            .values()
            .filter(|u| u.remember_password)
            .map(|u| u.steamid.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn set_test_session(&self, session: Option<Session>) {
        let mut slots = self.account_slots.write();
        slots.clear();
        if let Some(session) = session {
            slots.push(AccountSlot {
                id: MAIN_ACCOUNT.to_string(),
                library: Arc::new(LibraryCache {
                    steamid: session.steamid.clone(),
                    ..Default::default()
                }),
                session,
                fetched: None,
                expired: None,
            });
        }
    }

    /// The primary/default signed-in Steam slot (honoring `store_default_accounts["steam"]`).
    fn primary_slot(&self) -> Option<AccountSlot> {
        let slots = self.account_slots.read();
        if slots.is_empty() {
            return None;
        }
        let default_id = (self.settings)()
            .store_default_accounts
            .get(Runner::Steam.id())
            .cloned();
        if let Some(default_id) = default_id
            && let Some(found) = slots.iter().find(|s| s.session.steamid == default_id)
        {
            return Some(found.clone());
        }
        slots.first().cloned()
    }

    /// Resolve which signed-in Steam account should handle `app_name`:
    /// 1. Per-game override (`game_accounts["steam:<id>"]`),
    /// 2. Sole signed-in owner,
    /// 3. Store default account (if it owns the game, or if no slot lists it),
    /// 4. Currently active Steam client account (`MostRecent` in `loginusers.vdf`) if it owns it,
    /// 5. First signed-in owner.
    pub(crate) fn resolve_launch_account(&self, app_name: &str) -> Option<AccountSlot> {
        let slots = self.account_slots.read().clone();
        if slots.is_empty() {
            return None;
        }
        let app_settings = (self.settings)();
        let key = GameId::new(Runner::Steam, app_name).key();
        if let Some(override_id) = app_settings.game_accounts.get(&key)
            && let Some(found) = slots.iter().find(|s| s.session.steamid == *override_id)
        {
            return Some(found.clone());
        }
        let owners: Vec<&AccountSlot> = slots
            .iter()
            .filter(|s| s.library.games.iter().any(|g| g.app_id == app_name))
            .collect();
        if owners.len() == 1 {
            return Some(owners[0].clone());
        }
        if let Some(default_id) = app_settings.store_default_accounts.get(Runner::Steam.id()) {
            if let Some(found) = owners.iter().find(|s| s.session.steamid == *default_id) {
                return Some((*found).clone());
            }
            if owners.is_empty()
                && let Some(found) = slots.iter().find(|s| s.session.steamid == *default_id)
            {
                return Some(found.clone());
            }
        }
        let active_local = self
            .local_users
            .read()
            .values()
            .find(|u| u.most_recent)
            .map(|u| u.steamid.clone());
        if let Some(active_id) = active_local
            && let Some(found) = owners.iter().find(|s| s.session.steamid == active_id)
        {
            return Some((*found).clone());
        }
        owners
            .first()
            .copied()
            .cloned()
            .or_else(|| slots.first().cloned())
    }

    pub(crate) fn session_for_app(&self, app_name: &str) -> Option<Session> {
        self.resolve_launch_account(app_name).map(|s| s.session)
    }

    async fn live_session_for_slot(&self, slot_id: &str) -> Option<Session> {
        let session = self
            .account_slots
            .read()
            .iter()
            .find(|s| s.id == slot_id)
            .map(|s| s.session.clone())?;
        let client = self.client().ok()?;
        match account::fresh(client, &session).await {
            Ok(Some(renewed)) => {
                if let Err(e) = self.keep_slot_session(slot_id, &renewed).await {
                    tracing::warn!("saving the Steam sign-in: {e:#}");
                }
                Some(renewed)
            }
            Ok(None) => Some(session),
            Err(e) => {
                tracing::debug!("renewing the Steam sign-in: {e:#}");
                None
            }
        }
    }

    /// The primary signed-in account with an access token that still works.
    async fn live_session(&self) -> Option<Session> {
        let slot = self.primary_slot()?;
        self.live_session_for_slot(&slot.id).await
    }

    pub(crate) async fn live_session_for_app(&self, app_name: &str) -> Option<Session> {
        let slot = self.resolve_launch_account(app_name)?;
        self.live_session_for_slot(&slot.id).await
    }

    /// Use a renewed session for `slot_id` from now on and save it.
    async fn keep_slot_session(&self, slot_id: &str, session: &Session) -> Result<()> {
        {
            let mut slots = self.account_slots.write();
            if let Some(slot) = slots.iter_mut().find(|s| s.id == slot_id) {
                slot.session = session.clone();
            }
        }
        let files = self.files.for_slot(slot_id);
        let to_save = session.clone();
        irori_core::task::spawn_blocking(move || files.write_session(&to_save)).await?
    }

    fn next_slot_id(&self) -> String {
        let existing = self.files.extra_slot_ids();
        let max_disk = existing
            .iter()
            .filter_map(|id| id.parse::<u32>().ok())
            .max()
            .unwrap_or(1);
        let max_mem = self
            .account_slots
            .read()
            .iter()
            .filter_map(|s| s.id.parse::<u32>().ok())
            .max()
            .unwrap_or(1);
        (max_disk.max(max_mem).max(1) + 1).to_string()
    }

    /// Union of games across all signed-in Steam accounts (and cached libraries
    /// of accounts whose session file is currently locked/skipped), preferring
    /// directly owned entries over family-shared entries and keeping the
    /// highest playtime.
    fn merged_account_games(&self) -> Vec<LibraryGame> {
        let slots = self.account_slots.read();
        let locked = self.locked_libraries.read();
        let mut by_app: HashMap<String, LibraryGame> = HashMap::new();
        for library in slots.iter().map(|s| &s.library).chain(locked.iter()) {
            for game in &library.games {
                match by_app.get_mut(&game.app_id) {
                    None => {
                        by_app.insert(game.app_id.clone(), game.clone());
                    }
                    Some(existing) => {
                        if existing.shared_by.is_some() && game.shared_by.is_none() {
                            existing.shared_by = None;
                        }
                        existing.playtime_minutes =
                            existing.playtime_minutes.max(game.playtime_minutes);
                        existing.playtime_windows_forever = existing
                            .playtime_windows_forever
                            .max(game.playtime_windows_forever);
                        existing.playtime_mac_forever =
                            existing.playtime_mac_forever.max(game.playtime_mac_forever);
                        existing.last_played = existing.last_played.max(game.last_played);
                        existing.last_activity = existing.last_activity.max(game.last_activity);
                        existing.hidden |= game.hidden;
                    }
                }
            }
        }
        let mut games: Vec<LibraryGame> = by_app.into_values().collect();
        irori_core::util::sort_by(&mut games, |a, b| a.app_id.cmp(&b.app_id));
        games
    }

    fn steamids(&self) -> Vec<String> {
        self.account_slots
            .read()
            .iter()
            .map(|s| s.session.steamid.clone())
            .collect()
    }

    async fn read_local_config(&self) -> Result<Arc<scan::LocalConfigData>> {
        if !self.local_enabled() {
            return Ok(Arc::default());
        }
        let cache = self.local_config_cache.clone();
        let dir = self.steam_dir();
        let steamids = self.steamids();
        Ok(irori_core::task::spawn_blocking(move || {
            scan::read_cached_for_accounts(&cache, &dir, &steamids)
        })
        .await?)
    }

    fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .context("Irori couldn't set up its connection to Steam")
    }

    pub(crate) fn publish(&self, scanned: bottle::LocalScanResult) -> bool {
        let bottle::LocalScanResult {
            found,
            libraries,
            apps,
            art,
            collections,
            local_config,
            ..
        } = scanned;
        let (local_collections, local_activity) =
            (collections.as_ref(), &local_config.last_activity);
        let account_games = self.merged_account_games();
        let client = self.client_games();
        let remote = self.remote_art.read().clone();
        let (acquired, activity) =
            scan::activity_maps(local_activity, &account_games, &client.games);
        let client_hidden: HashSet<&str> = client
            .games
            .iter()
            .filter_map(|g| g.hidden.then_some(g.app_id.as_str()))
            .collect();
        let hidden = local_collections.map(|c| &c.hidden);
        let is_hidden =
            |id: &str| hidden.is_some_and(|h| h.contains(id)) || client_hidden.contains(id);
        let hidden_known = hidden.is_some() || (client.hidden_known && !client.games.is_empty());
        let collections = hidden::merge_with_client(local_collections, &client);
        let workshop_apps: HashSet<&str> = account_games
            .iter()
            .filter_map(|g| g.has_workshop.then_some(g.app_id.as_str()))
            .collect();
        let mut games: Vec<Arc<GameInfo>> = apps
            .iter()
            .map(|a| {
                let mut game = entries::installed(a, art.get(&a.app_id), remote.get(&a.app_id));
                game.store_hidden = is_hidden(&a.app_id);
                game.date_added = scan::rfc3339_from_map(&acquired, &a.app_id);
                game.last_activity = scan::rfc3339_from_map(&activity, &a.app_id);
                game.has_workshop = workshop_apps.contains(a.app_id.as_str());
                Arc::new(game)
            })
            .collect();
        let installed: HashSet<&str> = apps.iter().map(|a| a.app_id.as_str()).collect();
        games.extend(
            account_games
                .iter()
                .chain(&client.games)
                .filter(|g| !installed.contains(g.app_id.as_str()))
                .map(|g| {
                    let mut game = entries::owned(g, art.get(&g.app_id), remote.get(&g.app_id));
                    game.store_hidden = is_hidden(&g.app_id);
                    game.date_added = scan::rfc3339_from_map(&acquired, &g.app_id);
                    game.last_activity = scan::rfc3339_from_map(&activity, &g.app_id);
                    Arc::new(game)
                }),
        );
        irori_core::util::sort_by(&mut games, |a, b| a.app_name.cmp(&b.app_name));
        let missing_art = entries::missing_remote_art(&games, &remote);
        let old = self.library.read().clone();
        for g in &mut games {
            if let Some(prev) = old.by_app.get(&g.app_name).filter(|p| entries::same(p, g)) {
                *g = Arc::clone(prev);
            }
        }
        let changed = old.found != found
            || old.hidden_known != hidden_known
            || old.collections != collections
            || old.games.len() != games.len()
            || old
                .games
                .iter()
                .zip(&games)
                .any(|(a, b)| !Arc::ptr_eq(a, b));
        let (mut manifests, mut windows_builds, mut bottle_apps) = (
            HashMap::with_capacity(apps.len()),
            HashSet::new(),
            HashSet::new(),
        );
        for a in apps {
            manifests.insert(a.app_id.clone(), a.manifest.clone());
            a.windows_build
                .then(|| windows_builds.insert(a.app_id.clone()));
            a.in_bottle.then(|| bottle_apps.insert(a.app_id.clone()));
        }
        if !changed
            && old.libraries == libraries
            && old.manifests == manifests
            && old.windows_builds == windows_builds
            && old.bottle_apps == bottle_apps
            && old.missing_art == missing_art
        {
            return false;
        }
        let by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        *self.library.write() = Arc::new(Library {
            found,
            libraries,
            games,
            by_app,
            manifests,
            windows_builds,
            bottle_apps,
            missing_art,
            hidden_known,
            collections,
        });
        changed
    }

    /// Whether Irori could read the games hidden in Steam, and how many of
    /// the library's are. Reads memory only.
    pub fn hidden_games(&self) -> SteamHiddenGames {
        let library = self.library.read();
        SteamHiddenGames {
            known: library.hidden_known,
            count: library.games.iter().filter(|g| g.store_hidden).count(),
            signed_in: self.has_account(),
            steam_found: library.found,
        }
    }

    /// Refresh one Steam account slot, updating its saved cache and tracking
    /// session expiry. Reports whether its game list changed.
    async fn refresh_slot(&self, slot_id: &str, full: bool) -> Result<bool> {
        let slot = self
            .account_slots
            .read()
            .iter()
            .find(|s| s.id == slot_id)
            .cloned()
            .context("This Steam account is no longer here")?;
        let stale = slot
            .fetched
            .is_none_or(|at| at.elapsed() >= LIBRARY_MAX_AGE);
        if !full && !stale {
            return Ok(false);
        }
        let client = self.client()?;
        let fetched = async {
            let session = match account::fresh(client, &slot.session).await? {
                Some(renewed) => {
                    self.keep_slot_session(slot_id, &renewed).await?;
                    renewed
                }
                None => slot.session.clone(),
            };
            let (games, renewed) = account::fetch_library_renewing(client, &session).await?;
            if let Some(renewed) = &renewed {
                self.keep_slot_session(slot_id, renewed).await?;
            }
            Ok::<_, anyhow::Error>((session.steamid, games))
        }
        .await;

        let (steamid, mut games) = match fetched {
            Ok(v) => {
                if let Some(s) = self
                    .account_slots
                    .write()
                    .iter_mut()
                    .find(|s| s.id == slot_id)
                {
                    s.expired = None;
                }
                v
            }
            Err(e) => {
                if let Some(expired) = SessionExpired::of(&e) {
                    if let Some(s) = self
                        .account_slots
                        .write()
                        .iter_mut()
                        .find(|s| s.id == slot_id)
                    {
                        s.expired = Some(expired.reason.clone());
                    }
                    let several = self.account_slots.read().len() > 1;
                    if several {
                        let name = self.display_name(&slot.session);
                        return Err(SessionExpired::new(
                            Runner::Steam,
                            format!("{name}: {}", expired.reason),
                        )
                        .into());
                    }
                }
                return Err(e);
            }
        };

        // Saving an empty list would lose the activity times `keep_activity`
        // recorded.
        if games.is_empty() && !slot.library.games.is_empty() && slot.library.steamid == steamid {
            tracing::warn!("Steam listed no games for an account; keeping its last list");
            return Ok(false);
        }
        account::keep_activity(
            &mut games,
            &slot.library,
            &steamid,
            irori_core::util::unix_now(),
        );
        let mut cache = (*slot.library).clone();
        let changed = cache.games != games || cache.steamid != steamid;
        cache.steamid = steamid;
        cache.games = games;
        cache.art = HashMap::new();
        if changed {
            let files = self.files.for_slot(slot_id);
            let mut to_write = cache.clone();
            if slot_id == MAIN_ACCOUNT {
                to_write.art = (**self.remote_art.read()).clone();
            }
            irori_core::task::spawn_blocking(move || files.write_library(&to_write)).await??;
        }
        if let Some(s) = self
            .account_slots
            .write()
            .iter_mut()
            .find(|s| s.id == slot_id)
        {
            s.library = Arc::new(cache);
            s.fetched = Some(Instant::now());
        }
        Ok(changed)
    }

    /// Fetch missing store-page art once per app and persist in main library cache.
    async fn refresh_missing_art(&self) -> Result<bool> {
        let app = (self.settings)();
        if app.network_mode == irori_core::net_mode::NetworkMode::Offline {
            return Ok(false);
        }
        let missing: Vec<u32> = self
            .library
            .read()
            .missing_art
            .iter()
            .filter_map(|id| id.parse().ok())
            .collect();
        if missing.is_empty() {
            return Ok(false);
        }
        let Some(client) = &self.client else {
            return Ok(false);
        };
        let language = entries::store_language(&app.ui_language);
        let found = match entries::fetch_store_assets(client, &missing, language).await {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!("reading Steam store art: {e:#}");
                return Ok(false);
            }
        };
        let mut updated_art = (**self.remote_art.read()).clone();
        let mut changed = false;
        for id in missing {
            let key = id.to_string();
            let art = match found.get(&id) {
                Some(assets) => entries::remote_art(assets),
                None => {
                    let mut existing = updated_art.get(&key).cloned().unwrap_or_default();
                    existing.platforms = Some(irori_steam_api::Platforms::default());
                    existing.hires_checked = true;
                    existing
                }
            };
            if updated_art.get(&key) != Some(&art) {
                updated_art.insert(key, art);
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        *self.remote_art.write() = Arc::new(updated_art.clone());
        let main_cache = {
            let slots = self.account_slots.read();
            if let Some(main) = slots.iter().find(|s| s.id == MAIN_ACCOUNT) {
                let mut c = (*main.library).clone();
                c.art = updated_art;
                c
            } else {
                LibraryCache {
                    art: updated_art,
                    ..Default::default()
                }
            }
        };
        let files = self.files.for_slot(MAIN_ACCOUNT);
        irori_core::task::spawn_blocking(move || files.write_library(&main_cache)).await??;
        Ok(true)
    }

    /// Refresh every signed-in account and any missing store art.
    async fn refresh_all_accounts(&self, full: bool) -> Result<bool> {
        let slot_ids: Vec<String> = self
            .account_slots
            .read()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let mut changed = false;
        let mut first_error: Option<anyhow::Error> = None;
        let results =
            futures::future::join_all(slot_ids.iter().map(|id| self.refresh_slot(id, full))).await;
        for result in results {
            match result {
                Ok(c) => changed |= c,
                Err(e) => {
                    let replaces = match &first_error {
                        None => true,
                        Some(old) => {
                            SessionExpired::of(old).is_none() && SessionExpired::of(&e).is_some()
                        }
                    };
                    if replaces {
                        first_error = Some(e);
                    } else {
                        tracing::warn!("refreshing Steam account: {e:#}");
                    }
                }
            }
        }
        if let Ok(art_changed) = self.refresh_missing_art().await {
            changed |= art_changed;
        }
        match first_error {
            Some(e) if !changed => Err(e),
            Some(e) => {
                // Still report session expiry even if another account changed.
                if SessionExpired::of(&e).is_some() {
                    Err(e)
                } else {
                    tracing::warn!("refreshing Steam: {e:#}");
                    Ok(true)
                }
            }
            None => Ok(changed),
        }
    }

    fn require_game(&self, app_name: &str) -> Result<Arc<GameInfo>> {
        match self.game(app_name) {
            Some(g) => Ok(g),
            None => bail!("{app_name} is not in your Steam library"),
        }
    }

    /// The signed-in account's name as Steam shows it on this computer, else
    /// its remembered persona name, else its SteamID64. Reads memory cache only.
    fn display_name(&self, session: &Session) -> String {
        if let Some(u) = self.local_users.read().get(&session.steamid)
            && !u.persona_name.trim().is_empty()
        {
            return u.persona_name.clone();
        }
        let name = session.account_name.trim();
        if !name.is_empty() {
            return name.to_string();
        }
        session.steamid.clone()
    }

    /// The Steam Play compatibility tools installed and the one Steam runs
    /// `app_name` with. Steam Play is Linux's; elsewhere the list is what
    /// the folders hold, usually nothing.
    pub async fn compat_tools(&self, app_name: &str) -> Result<CompatToolState> {
        compat::state(&self.steam_dir(), app_name).await
    }

    /// Make Steam run `app_name` with the compatibility tool named `tool`
    /// (a [`CompatTool::name`]), or with Steam's default for `None`. Only
    /// that game's entry of Steam's settings changes. Fails with
    /// [`SteamRunning`] while Steam runs: Steam would overwrite the change.
    pub async fn set_compat_tool(&self, app_name: &str, tool: Option<&str>) -> Result<()> {
        compat::set_compat_tool(&self.steam_dir(), app_name, tool).await
    }

    /// The game's launch options in Steam (the account's `localconfig.vdf`)
    /// and whether they can be changed now.
    pub async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState> {
        let steamid = self.session_for_app(app_name).map(|s| s.steamid);
        compat::launch_options_state(
            &self.steam_dir(),
            steamid,
            app_name,
            &self.files.config_root,
        )
        .await
    }

    /// Set the game's launch options in Steam to `line`, or clear them for
    /// `None`. Only that value of Steam's account settings changes. Fails
    /// with [`SteamRunning`] while Steam runs: Steam would overwrite it.
    pub async fn set_launch_options(&self, app_name: &str, line: Option<String>) -> Result<()> {
        let steamid = self.session_for_app(app_name).map(|s| s.steamid);
        compat::set_launch_options(&self.steam_dir(), steamid, app_name, line).await
    }

    /// Ask the Steam client to close, and wait until it has. Games Steam
    /// runs close with it, so ask the user first.
    pub async fn close_steam(&self) -> Result<()> {
        compat::close_steam(&self.steam_dir()).await
    }

    /// Whether any Steam account is signed in to Irori, which friends need.
    pub fn has_account(&self) -> bool {
        !self.account_slots.read().is_empty()
    }

    /// Switch the local Steam client to the account resolved for `app_name`
    /// when more than one Steam account is signed in to Irori.
    async fn prepare_account_for_app(&self, app_name: &str) -> Result<()> {
        if self.account_slots.read().len() > 1
            && matches!(self.opener, client::Opener::System)
            && let Some(target_slot) = self.resolve_launch_account(app_name)
        {
            let other_running = self.active_watches.load(Ordering::SeqCst) > 0;
            compat::prepare_account_for_launch(
                &self.steam_dir(),
                &target_slot.session.steamid,
                other_running,
            )
            .await?;
        }
        Ok(())
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for SteamStore {
    fn runner(&self) -> Runner {
        Runner::Steam
    }

    fn manages_installs(&self) -> bool {
        self.aurelia_ready()
    }

    fn supports_cloud_saves(&self) -> bool {
        self.aurelia_ready()
    }

    /// Reads Steam's files and every saved Steam account (no network).
    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        if (self.settings)().steam_use_aurelia
            && self.refresh_aurelia_binary().await.is_some()
            && let Some(weak) = self.me.upgrade()
        {
            irori_core::task::spawn(async move {
                let _ = weak.refresh_aurelia_session().await;
            });
        }
        let files = self.files.clone();
        let explicit_dir = self.steam_dir.clone();
        let app_settings = (self.settings)();
        let aurelia_libraries = self.aurelia_libraries.clone();
        let (slots, locked_libraries, has_locked_session, art, local_users, resolved_dir) =
            irori_core::task::spawn_blocking(move || {
                let dir = explicit_dir
                    .unwrap_or_else(|| irori_runtime::locations::steam_path(&app_settings));
                aurelia_libraries.load(&files.config_root);
                let local_users: HashMap<String, LocalSteamUser> =
                    compat::login_switch::local_users(&dir)
                        .into_iter()
                        .map(|u| (u.steamid.clone(), u))
                        .collect();
                let mut slots = Vec::new();
                let mut locked_libraries = Vec::new();
                let mut has_locked_session = false;
                let main_files = files.for_slot(MAIN_ACCOUNT);
                let main_session = main_files.read_session();
                let mut main_cache = main_files.read_library();
                let art = std::mem::take(&mut main_cache.art);
                if let Some(session) = main_session {
                    let library = if session.steamid == main_cache.steamid {
                        main_cache
                    } else {
                        LibraryCache {
                            steamid: session.steamid.clone(),
                            ..Default::default()
                        }
                    };
                    slots.push(AccountSlot {
                        id: MAIN_ACCOUNT.to_string(),
                        session,
                        library: Arc::new(library),
                        fetched: None,
                        expired: None,
                    });
                } else if main_files.session.is_file() {
                    has_locked_session = true;
                    if !main_cache.games.is_empty() {
                        locked_libraries.push(Arc::new(main_cache));
                    }
                }
                for id in files.extra_slot_ids() {
                    let slot_files = files.for_slot(&id);
                    let Some(session) = slot_files.read_session() else {
                        if slot_files.session.is_file() {
                            has_locked_session = true;
                            let mut cache = slot_files.read_library();
                            cache.art = HashMap::new();
                            if !cache.games.is_empty() {
                                locked_libraries.push(Arc::new(cache));
                            }
                        }
                        continue;
                    };
                    let mut cache = slot_files.read_library();
                    cache.art = HashMap::new();
                    let library = if session.steamid == cache.steamid {
                        cache
                    } else {
                        LibraryCache {
                            steamid: session.steamid.clone(),
                            ..Default::default()
                        }
                    };
                    slots.push(AccountSlot {
                        id,
                        session,
                        library: Arc::new(library),
                        fetched: None,
                        expired: None,
                    });
                }
                (
                    slots,
                    locked_libraries,
                    has_locked_session,
                    art,
                    local_users,
                    dir,
                )
            })
            .await?;
        self.load_client_library().await?;
        *self.cached_steam_dir.write() = Some(resolved_dir);
        *self.local_users.write() = local_users;
        *self.remote_art.write() = Arc::new(art);
        *self.account_slots.write() = slots;
        *self.locked_libraries.write() = locked_libraries;
        self.has_locked_session
            .store(has_locked_session, Ordering::Relaxed);
        if self.scans_local() {
            self.scan().await?;
        }
        self.watch_libraries();
        Ok(())
    }

    /// The primary signed-in Steam account, else a local "account" while Steam
    /// local detection is enabled and Steam is installed; none otherwise.
    fn user(&self) -> Option<UserInfo> {
        if let Some(slot) = self.primary_slot() {
            return Some(UserInfo {
                account_id: slot.session.steamid.clone(),
                display_name: self.display_name(&slot.session),
            });
        }
        (self.local_enabled() && self.library.read().found).then(|| UserInfo {
            account_id: "local".into(),
            display_name: String::new(),
        })
    }

    /// Every signed-in Steam account; installed games need none.
    fn accounts(&self) -> Vec<StoreAccount> {
        let slots = self.account_slots.read();
        if slots.is_empty() {
            return Vec::new();
        }
        let library = self.library.read();
        let single = slots.len() == 1;
        slots
            .iter()
            .map(|slot| {
                let installed = if single {
                    library.games.iter().filter(|g| g.is_installed).count()
                } else {
                    slot.library
                        .games
                        .iter()
                        .filter(|g| library.manifests.contains_key(&g.app_id))
                        .count()
                };
                StoreAccount {
                    slot: slot.id.clone(),
                    account_id: slot.session.steamid.clone(),
                    display_name: self.display_name(&slot.session),
                    signed_in: true,
                    games: slot.library.games.len(),
                    installed,
                    expired: slot.expired.clone(),
                }
            })
            .collect()
    }

    fn can_add_account(&self) -> bool {
        true
    }

    fn account_login_flow(&self, _slot: Option<&str>) -> LoginFlow {
        LoginFlow::InApp
    }

    /// Irori draws Steam's sign-in itself ([`signin`]).
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::InApp
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        self.account_login(None, input).await
    }

    /// Completes a connection with the payload [`signin::web_login_input`] or
    /// [`signin::api_key_login_input`] built: reads the account's games (which
    /// proves the credentials work), then keeps them in `slot` or a new slot.
    async fn account_login(&self, slot: Option<&str>, input: &str) -> Result<UserInfo> {
        let _ops = self.account_ops.lock().await;
        let session = account::parse_login_input(input)?;
        let client = self.client()?;
        let session = account::fresh(client, &session).await?.unwrap_or(session);
        let (mut games, renewed) = account::fetch_library_renewing(client, &session).await?;
        let mut session = renewed.unwrap_or(session);
        if session.account_name.trim().is_empty()
            && let Some(auth) = session.auth()
            && let Ok(steamid) = session.steamid()
            && let Ok(players) = client.player_summaries(auth, &[steamid]).await
            && let Some(me) = players.into_iter().next()
            && !me.personaname.trim().is_empty()
        {
            session.account_name = me.personaname;
        }

        // Refresh local_users cache before checking display name.
        let dir = self.steam_dir();
        if let Ok(local_users) = irori_core::task::spawn_blocking(move || {
            compat::login_switch::local_users(&dir)
                .into_iter()
                .map(|u| (u.steamid.clone(), u))
                .collect::<HashMap<String, LocalSteamUser>>()
        })
        .await
        {
            *self.local_users.write() = local_users;
        }

        let target_slot = {
            let slots = self.account_slots.read();
            if let Some(id) = slot {
                // Reject switching an existing slot to a SteamID already in another slot.
                if let Some(other) = slots
                    .iter()
                    .find(|s| s.id != id && s.session.steamid == session.steamid)
                {
                    let name = self.display_name(&other.session);
                    bail!("“{name}” is already logged in to Steam.");
                }
                id.to_string()
            } else if let Some(existing) =
                slots.iter().find(|s| s.session.steamid == session.steamid)
            {
                if existing.expired.is_some() {
                    existing.id.clone()
                } else {
                    let name = self.display_name(&existing.session);
                    bail!("“{name}” is already logged in to Steam.");
                }
            } else if !slots.iter().any(|s| s.id == MAIN_ACCOUNT) {
                MAIN_ACCOUNT.to_string()
            } else {
                drop(slots);
                self.next_slot_id()
            }
        };

        // Signing in again to an account that expired keeps what its
        // refreshes noticed.
        let old = self
            .account_slots
            .read()
            .iter()
            .find(|s| s.id == target_slot)
            .map(|s| s.library.clone());
        if let Some(old) = old {
            account::keep_activity(
                &mut games,
                &old,
                &session.steamid,
                irori_core::util::unix_now(),
            );
        }
        let files = self.files.for_slot(&target_slot);
        let cache = LibraryCache {
            steamid: session.steamid.clone(),
            games,
            art: HashMap::new(),
        };
        let mut cache_to_save = cache.clone();
        if target_slot == MAIN_ACCOUNT {
            cache_to_save.art = (**self.remote_art.read()).clone();
        }
        let to_save = session.clone();
        irori_core::task::spawn_blocking(move || -> Result<()> {
            files.write_session(&to_save)?;
            files.write_library(&cache_to_save)
        })
        .await??;

        {
            let mut slots = self.account_slots.write();
            let new_slot = AccountSlot {
                id: target_slot.clone(),
                session: session.clone(),
                library: Arc::new(cache),
                fetched: Some(Instant::now()),
                expired: None,
            };
            if let Some(existing) = slots.iter_mut().find(|s| s.id == target_slot) {
                *existing = new_slot;
            } else if target_slot == MAIN_ACCOUNT {
                slots.insert(0, new_slot);
            } else {
                slots.push(new_slot);
            }
        }

        self.scan().await?;
        let _ = self.refresh_missing_art().await;
        let _ = self.scan().await;
        self.watch_libraries();
        self.bus.emit(Event::AccountChanged(Runner::Steam));
        self.bus.emit(Event::LibraryChanged(Runner::Steam));
        Ok(UserInfo {
            account_id: session.steamid.clone(),
            display_name: self.display_name(&session),
        })
    }

    /// Forgets every signed-in Steam account; installed games stay.
    async fn logout(&self) -> Result<()> {
        let slot_ids: Vec<String> = self
            .account_slots
            .read()
            .iter()
            .map(|s| s.id.clone())
            .collect();
        for id in slot_ids {
            self.account_logout(&id).await?;
        }
        self.clear_details_cache();
        self.achievement_cache.clear().await;
        Ok(())
    }

    /// Forgets one signed-in Steam account; other accounts and installed games stay.
    async fn account_logout(&self, slot: &str) -> Result<()> {
        let _ops = self.account_ops.lock().await;
        let files = self.files.for_slot(slot);
        let root_files = self.files.clone();
        let art = (**self.remote_art.read()).clone();
        let slot_owned = slot.to_string();
        irori_core::task::spawn_blocking(move || -> Result<()> {
            if slot_owned == MAIN_ACCOUNT {
                files.remove_session()?;
                let cache = LibraryCache {
                    art,
                    ..Default::default()
                };
                files.write_library(&cache)?;
            } else {
                files.remove_session()?;
                root_files.remove_slot_dirs(&slot_owned);
            }
            Ok(())
        })
        .await??;
        self.account_slots.write().retain(|s| s.id != slot);
        if !self.has_account() {
            *self.friends.lock().await = Friends::default();
            self.clear_details_cache();
        }
        self.scan().await?;
        self.watch_libraries();
        self.bus.emit(Event::AccountChanged(Runner::Steam));
        self.bus.emit(Event::LibraryChanged(Runner::Steam));
        Ok(())
    }

    async fn refresh_account(&self, slot: &str, full: bool) -> Result<()> {
        let changed = self.refresh_slot(slot, full).await?;
        if changed {
            let _ = self.refresh_missing_art().await;
            self.scan().await?;
            self.bus.emit(Event::LibraryChanged(Runner::Steam));
        }
        Ok(())
    }

    fn game_account(&self, app_name: &str) -> Option<UserInfo> {
        if self.account_slots.read().len() < 2 {
            return None;
        }
        let slot = self.resolve_launch_account(app_name)?;
        Some(UserInfo {
            account_id: slot.session.steamid.clone(),
            display_name: self.display_name(&slot.session),
        })
    }

    fn game_owners(&self) -> HashMap<String, Vec<String>> {
        let slots = self.account_slots.read();
        let mut owners: HashMap<String, Vec<String>> = HashMap::new();
        if slots.len() < 2 {
            return owners;
        }
        for slot in slots.iter() {
            for game in &slot.library.games {
                owners
                    .entry(game.app_id.clone())
                    .or_default()
                    .push(slot.session.steamid.clone());
            }
        }
        owners
    }

    /// Disconnect Steam completely: sign out every optional account, stop and
    /// forget Steam client library reading, stop watching `steamapps`, and
    /// clear the in-memory library. Installed games on disk stay untouched.
    async fn disconnect(&self) -> Result<()> {
        if self.has_account() {
            self.logout().await?;
        }
        let client_state = self.client_library_state();
        if (client_state.mode != ClientLibraryMode::Off || client_state.own_marker)
            && let Err(e) = self.disable_client_library().await
        {
            tracing::warn!("disabling Steam client library reader: {e:#}");
        }
        if (client_state.read_at.is_some() || client_state.games > 0)
            && let Err(e) = self.forget_client_library().await
        {
            tracing::warn!("forgetting Steam client library cache: {e:#}");
        }
        *self.watcher.lock() = None;
        *self.library.write() = Arc::default();
        self.clear_details_cache();
        self.bus.emit(Event::AccountChanged(Runner::Steam));
        self.bus.emit(Event::LibraryChanged(Runner::Steam));
        Ok(())
    }

    async fn set_active(&self, active: bool) -> Result<()> {
        if !active && !self.has_account() {
            *self.watcher.lock() = None;
            *self.library.write() = Arc::default();
        } else {
            self.scan().await?;
            self.watch_libraries();
        }
        self.bus.emit(Event::AccountChanged(Runner::Steam));
        self.bus.emit(Event::LibraryChanged(Runner::Steam));
        Ok(())
    }

    /// Reads Steam's files again and, when signed in, each account's games
    /// (every [`LIBRARY_MAX_AGE`], or now when `full`). The installed games
    /// are published even when Steam can't be reached.
    async fn refresh(&self, full: bool) -> Result<()> {
        let _one = self.refreshing.lock().await;
        if !self.scans_local() {
            *self.watcher.lock() = None;
            return Ok(());
        }
        let found = self.library.read().found;
        let mut changed = self.scan().await?;
        // Working offline, the accounts' libraries stay as last read.
        let account = if irori_core_io::net::working_offline() {
            Ok(false)
        } else {
            self.refresh_all_accounts(full).await
        };
        if matches!(account, Ok(true)) {
            changed |= self.scan().await?;
        }
        changed |= self.refresh_client_library(full).await;
        if self.library.read().found != found {
            self.bus.emit(Event::AccountChanged(Runner::Steam));
        }
        if changed {
            self.bus.emit(Event::LibraryChanged(Runner::Steam));
        }
        // A library added or removed in Steam changes what is watched.
        self.watch_libraries();
        account.map(|_| ())
    }

    async fn rescan_local(&self) -> Result<bool> {
        if !self.scans_local() {
            *self.watcher.lock() = None;
            return Ok(false);
        }
        let found = self.library.read().found;
        let changed = self.scan().await?;
        if self.library.read().found != found {
            self.bus.emit(Event::AccountChanged(Runner::Steam));
        }
        if changed {
            self.bus.emit(Event::LibraryChanged(Runner::Steam));
        }
        self.watch_libraries();
        Ok(changed)
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.library.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.library.read().by_app.get(app_name).cloned()
    }

    fn remote_cover_url(&self, app_name: &str) -> Option<String> {
        let remote = self.remote_art.read();
        RemoteArt::remote_cover_url(app_name, remote.get(app_name))
    }

    /// The store page's description, requirements, genres and
    /// screenshots, in Irori's language when Steam has it.
    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let game = self.require_game(app_name)?;
        if let Some(known) = self.details.lock().get(app_name) {
            return Ok(known);
        }
        let fallback = ExtraInfo {
            store_url: game.store_url.clone(),
            ..Default::default()
        };
        let (Ok(appid), Ok(client)) = (app_name.parse::<u32>(), self.client()) else {
            return Ok(fallback);
        };
        let language = entries::store_language(&(self.settings)().ui_language);
        let info = match client.app_details(appid, language).await {
            Ok(Some(details)) => entries::extra_info(app_name, &details),
            // Apps the store no longer lists (delisted, tools) have no page.
            Ok(None) => fallback,
            Err(e) => return Err(e).context("Couldn't read the game's Steam store page"),
        };
        self.details
            .lock()
            .insert(app_name.to_string(), info.clone());
        Ok(info)
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        if let Some(client) = self.aurelia_client() {
            return self
                .aurelia_install_info(&client, app_name, platform, query)
                .await;
        }
        bail!(NOT_MANAGED)
    }

    /// Steam keeps its games up to date itself unless optional Aurelia is active.
    async fn updatable_games(&self) -> Result<Vec<String>> {
        if let Some(client) = self.aurelia_client() {
            return self.aurelia_updatable_games(&client).await;
        }
        Ok(Vec::new())
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if let Some(client) = self.aurelia_client() {
            return self.aurelia_install(&client, app_name, request, ctx).await;
        }
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn update(
        &self,
        app_name: &str,
        request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if let Some(client) = self.aurelia_client() {
            return self.aurelia_update(&client, app_name, request, ctx).await;
        }
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        if let Some(client) = self.aurelia_client() {
            return self.aurelia_repair(&client, app_name, ctx).await;
        }
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        if let Some(client) = self.aurelia_client() {
            return self.aurelia_uninstall(&client, app_name, args).await;
        }
        bail!(NOT_MANAGED)
    }

    async fn sync_saves(
        &self,
        app_name: &str,
        direction: irori_core::SyncDirection,
        save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        if let Some(client) = self.aurelia_client() {
            return self
                .aurelia_sync_saves(&client, app_name, direction, save_path, ctx)
                .await;
        }
        bail!("cloud saves are not supported by this store")
    }

    async fn import(
        &self,
        _app_name: &str,
        _path: &Path,
        _platform: InstallPlatform,
    ) -> Result<()> {
        bail!(NOT_MANAGED)
    }

    async fn set_install_path(&self, _app_name: &str, _path: &Path) -> Result<()> {
        bail!(NOT_MANAGED)
    }

    async fn forget_install(&self, _app_name: &str) -> Result<()> {
        bail!(NOT_MANAGED)
    }

    /// Hands the game to Steam, which applies its own launch options, Proton
    /// version and overlay; the game's arguments in Irori (and any given for
    /// this launch) are added to them. Irori's Wine and wrapper settings don't
    /// apply. The session follows the game's processes, not the opener.
    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let game = self.require_game(app_name)?;
        if !game.is_installed {
            bail!("{} isn't installed. Install it in Steam first.", game.title);
        }
        if let Some(plan) = self.try_aurelia_launch(&game, request, &ctx).await? {
            return Ok(plan);
        }
        let (manifest, windows_build, in_bottle) = {
            let library = self.library.read();
            (
                library.manifests.get(app_name).cloned().unwrap_or_default(),
                library.windows_builds.contains(app_name),
                library.bottle_apps.contains(app_name),
            )
        };
        let args = self
            .launch_args_once(
                app_name,
                &request.settings.launcher_args,
                &request.extra_args,
                cfg!(windows) || windows_build,
            )
            .await;
        let install_path = game.install.as_ref().map(|i| i.install_path.clone());
        let silent = (self.settings)().steam_silent_launch;
        let client_args = self.steam_client_args();
        let commands = if in_bottle {
            self.prepare_bottle_launch_commands(&game.app_name, &args)
                .await?
        } else {
            self.prepare_account_for_app(app_name).await?;
            // Steam is handed the game here, detached, rather than started as the
            // session's program: a Steam this starts must not end with the
            // session or depend on Irori.
            client::launch_commands(
                &self.steam_dir(),
                &game.app_name,
                &args,
                silent,
                &client_args,
            )
            .await
        };
        let command = self
            .opener
            .hand_over(commands)
            .await
            .context("Steam didn't open")?;
        client::log_handover(&request.log_file, &command).await;
        let host_processes = !cfg!(target_os = "linux")
            || !irori_core_io::host::is_flatpak()
            || irori_core_io::host::can_spawn_host().await;
        Ok(LaunchPlan {
            command: client::handed_over(),
            track_wineserver: false,
            watch: Some(Arc::new(
                watch::SteamGameWatch::new(
                    game.app_name.to_string(),
                    install_path.unwrap_or_default(),
                    manifest,
                )
                .with_host_processes(host_processes)
                .with_active_counter(self.active_watches.clone()),
            )),
        })
    }

    /// Opens the matching `steam://` link; Steam asks the user itself. On macOS,
    /// games installed in (or Windows-only installs targeting) the configured
    /// Windows Steam bottle route through the bottle's Windows Steam client.
    async fn client_action(&self, app_name: &str, action: ClientAction) -> Result<()> {
        self.prepare_account_for_app(app_name).await?;
        if matches!(
            action,
            ClientAction::Install | ClientAction::Uninstall | ClientAction::Verify
        ) {
            self.watch_libraries();
        }
        let link = match action {
            ClientAction::Install => ClientLink::Install,
            ClientAction::Uninstall => ClientLink::Uninstall,
            ClientAction::Verify => ClientLink::Verify,
            ClientAction::Show => ClientLink::Details,
        };
        let url = link.url(app_name);
        if self
            .try_bottle_client_action(app_name, action, &url)
            .await?
        {
            return Ok(());
        }
        self.prepare_native_for_action(app_name, action).await?;
        self.opener
            .open_link(&self.steam_dir(), &url, &self.steam_client_args())
            .await
            .context("Steam didn't open")
    }

    async fn install_in_bottle(&self, app_name: &str) -> Result<()> {
        self.install_in_mac_bottle(app_name).await
    }

    /// The larger of what Steam recorded on this computer and what the
    /// account reports, per game.
    async fn achievements(
        &self,
        app_name: &str,
        language: &str,
    ) -> Result<Vec<irori_core::Achievement>> {
        self.game_achievements(app_name, language).await
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.achievement_cache.forget(app_name).await
    }

    /// Steam writes the game's stats file on every unlock.
    async fn achievement_signal(&self, app_name: &str) -> irori_core::AchievementSignal {
        let files = self.achievement_files(app_name).await;
        if files.is_empty() {
            irori_core::AchievementSignal::None
        } else {
            irori_core::AchievementSignal::Files(files)
        }
    }

    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        if (self.settings)().disable_playtime_sync {
            return Ok(HashMap::new());
        }
        let mut minutes = self.read_local_config().await?.playtime_minutes.clone();
        self.merge_bottle_playtime(&mut minutes).await?;
        let account_games = self.merged_account_games();
        let client = self.client_games();
        for game in account_games.iter().chain(client.games.iter()) {
            if game.playtime_minutes > 0 {
                let entry = minutes.entry(game.app_id.clone()).or_default();
                *entry = (*entry).max(game.playtime_minutes);
            }
        }
        Ok(minutes)
    }

    async fn remote_last_played(&self) -> Result<HashMap<String, String>> {
        if (self.settings)().disable_playtime_sync {
            return Ok(HashMap::new());
        }
        let mut times = self.read_local_config().await?.last_played.clone();
        let horizon = scan::plausibility_horizon();
        let account_games = self.merged_account_games();
        let client = self.client_games();
        for game in account_games.iter().chain(client.games.iter()) {
            if scan::is_plausible_at(game.last_played, horizon) {
                let entry = times.entry(game.app_id.clone()).or_default();
                *entry = (*entry).max(game.last_played);
            }
        }
        Ok(times
            .into_iter()
            .filter_map(|(app, at)| {
                let at = i64::try_from(at).ok()?;
                let at = irori_core::util::rfc3339_from_unix(at)?;
                Some((app, at))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests;
