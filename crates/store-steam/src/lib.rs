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
mod client;
mod client_library;
mod compat;
mod entries;
mod friends;
mod hidden;
mod scan;
pub mod signin;
mod stats_file;
mod watch;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    ClientAction, Event, EventBus, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, MAIN_ACCOUNT, OpContext,
    Outcome, Paths, RemoveArgs, Runner, SessionExpired, SettingsFn, Store, StoreAccount,
    UpdateRequest, UserInfo,
};
use irori_steam_api::{Client, Endpoints};
use parking_lot::{Mutex, RwLock};

use account::{AccountFiles, LibraryCache, LibraryGame, RemoteArt, Session};
use client::ClientLink;
use client_library::{ClientCache, ClientFiles, ClientSettings};
pub use client_library::{ClientLibraryError, ClientLibraryMode, ClientLibraryState};
pub use compat::login_switch::LocalSteamUser;
pub use compat::{
    COMMAND as LAUNCH_COMMAND, CompatTool, CompatToolState, LaunchOptionsState, SteamRunning,
    ToolSource, variable as launch_variable, with_dll_overrides,
    with_variable as with_launch_variable, without_dll_overrides,
};
pub use friends::{FriendLink, FriendState, Friends, SteamFriend};
use scan::{InstalledApp, LocalArt};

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
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
    /// Manifest of each installed game, by app ID.
    manifests: HashMap<String, PathBuf>,
    /// Installed games Steam runs as Windows builds through Proton.
    windows_builds: HashSet<String>,
    /// Games Steam's cache has no cover for.
    missing_art: Vec<String>,
    /// Irori could read which games are hidden in Steam.
    hidden_known: bool,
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

/// The Steam library store.
pub struct SteamStore {
    bus: EventBus,
    settings: SettingsFn,
    /// Steam folder used instead of the configured one (tests).
    steam_dir: Option<PathBuf>,
    files: AccountFiles,
    client: Option<Client>,
    library: RwLock<Arc<Library>>,
    /// Signed-in Steam accounts (`MAIN_ACCOUNT` first when present).
    account_slots: RwLock<Vec<AccountSlot>>,
    /// Store-page remote art shared across accounts and local-only installs.
    remote_art: RwLock<HashMap<String, RemoteArt>>,
    /// Cached `config/loginusers.vdf` entries so UI queries stay off disk.
    local_users: RwLock<HashMap<String, LocalSteamUser>>,
    /// Serialises account add/remove operations.
    account_ops: tokio::sync::Mutex<()>,
    /// Count of currently watched Steam games started by Irori.
    active_watches: Arc<AtomicUsize>,
    /// Store pages already read, by app ID.
    details: Mutex<HashMap<String, ExtraInfo>>,
    /// One refresh at a time.
    refreshing: tokio::sync::Mutex<()>,
    me: std::sync::Weak<SteamStore>,
    achievement_cache: irori_core::achievement_cache::AchievementCache,
    /// Watches Steam's library folders (the ones in the key).
    watcher: Mutex<Option<(Vec<PathBuf>, notify::RecommendedWatcher)>>,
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
}

impl SteamStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        let (config, cache) = (
            paths.store_config_dir(Runner::Steam),
            paths.store_cache_dir(Runner::Steam),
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
        let achievement_cache = irori_core::achievement_cache::AchievementCache::new(
            files.library.with_file_name("achievements.json"),
            achievements::MAX_AGE_SECS,
        );
        Arc::new_cyclic(|me| Self {
            achievement_cache,
            bus,
            settings,
            steam_dir,
            files,
            client,
            library: RwLock::new(Arc::default()),
            account_slots: RwLock::new(Vec::new()),
            remote_art: RwLock::new(HashMap::new()),
            local_users: RwLock::new(HashMap::new()),
            account_ops: tokio::sync::Mutex::new(()),
            active_watches: Arc::new(AtomicUsize::new(0)),
            details: Mutex::new(HashMap::new()),
            refreshing: tokio::sync::Mutex::new(()),
            me: me.clone(),
            watcher: Mutex::new(None),
            runtime: Mutex::new(None),
            friends: tokio::sync::Mutex::new(Friends::default()),
            client_files,
            client_settings: RwLock::new(ClientSettings::default()),
            client_cache: RwLock::new(Arc::default()),
            client_marker: RwLock::new(false),
            client_reading: tokio::sync::Mutex::new(()),
            opener,
        })
    }

    /// Whether reading Steam's local installation and watching `steamapps` is
    /// enabled (`iroriSteamLocal`).
    pub(crate) fn local_enabled(&self) -> bool {
        (self.settings)().steam_local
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
        tokio::task::spawn_blocking(move || files.write_session(&to_save)).await?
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

    /// Union of games across all signed-in Steam accounts, preferring directly
    /// owned entries over family-shared entries and keeping the highest playtime.
    fn merged_account_games(&self) -> Vec<LibraryGame> {
        let slots = self.account_slots.read();
        let mut by_app: HashMap<String, LibraryGame> = HashMap::new();
        for slot in slots.iter() {
            for game in &slot.library.games {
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
                        existing.last_played = existing.last_played.max(game.last_played);
                        existing.hidden |= game.hidden;
                    }
                }
            }
        }
        let mut games: Vec<LibraryGame> = by_app.into_values().collect();
        games.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        games
    }

    fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .context("Irori couldn't set up its connection to Steam")
    }

    /// Re-read Steam's files and publish the installed games together with
    /// the accounts'. Reports whether the library changed.
    async fn scan(&self) -> Result<bool> {
        if !self.local_enabled() && !self.has_account() {
            return Ok(self.publish(false, &[], &HashMap::new(), None));
        }
        let dir = self.steam_dir();
        let local_enabled = self.local_enabled();
        let installs = self.steam_installs();
        let account_games = self.merged_account_games();
        let client = self.client_games();
        let steamids: Vec<String> = self
            .account_slots
            .read()
            .iter()
            .map(|s| s.session.steamid.clone())
            .collect();
        let (found, apps, art, hidden, local_users) = tokio::task::spawn_blocking(move || {
            let local_users: HashMap<String, LocalSteamUser> =
                compat::login_switch::local_users(&dir)
                    .into_iter()
                    .map(|u| (u.steamid.clone(), u))
                    .collect();
            if !local_enabled {
                return (false, Vec::new(), HashMap::new(), None, local_users);
            }
            let found = dir.join("steamapps").is_dir();
            let hidden = if steamids.is_empty() {
                hidden::user_dir(&dir, None).and_then(|u| hidden::hidden_apps(&u))
            } else {
                let mut combined: Option<HashSet<String>> = None;
                for sid in &steamids {
                    if let Some(u) = hidden::user_dir(&dir, Some(sid))
                        && let Some(set) = hidden::hidden_apps(&u)
                    {
                        combined.get_or_insert_with(HashSet::new).extend(set);
                    }
                }
                combined
            };
            let apps = scan::installed_apps(&installs);
            let ids = apps
                .iter()
                .map(|a| a.app_id.as_str())
                .chain(account_games.iter().map(|g| g.app_id.as_str()))
                .chain(client.games.iter().map(|g| g.app_id.as_str()));
            let art: HashMap<String, LocalArt> = ids
                .map(|id| (id.to_string(), scan::local_art(&dir, id)))
                .collect();
            (found, apps, art, hidden, local_users)
        })
        .await?;
        *self.local_users.write() = local_users;
        Ok(self.publish(found, &apps, &art, hidden.as_ref()))
    }

    /// Build and keep the library. `hidden` is what Steam's files say the
    /// user hid, `None` when they couldn't say.
    fn publish(
        &self,
        found: bool,
        apps: &[InstalledApp],
        art: &HashMap<String, LocalArt>,
        hidden: Option<&HashSet<String>>,
    ) -> bool {
        let account_games = self.merged_account_games();
        let client = self.client_games();
        let remote = self.remote_art.read().clone();
        let client_hidden: HashSet<&str> = client
            .games
            .iter()
            .filter(|g| g.hidden)
            .map(|g| g.app_id.as_str())
            .collect();
        let is_hidden =
            |id: &str| hidden.is_some_and(|h| h.contains(id)) || client_hidden.contains(id);
        let hidden_known = hidden.is_some() || (client.hidden_known && !client.games.is_empty());
        let mut games: Vec<Arc<GameInfo>> = apps
            .iter()
            .map(|a| {
                let mut game = entries::installed(a, art.get(&a.app_id), remote.get(&a.app_id));
                game.store_hidden = is_hidden(&a.app_id);
                Arc::new(game)
            })
            .collect();
        let installed: HashSet<&str> = apps.iter().map(|a| a.app_id.as_str()).collect();
        // Without an account, the games read from the Steam client stand in
        // for the account's ([`client_library`]).
        games.extend(
            account_games
                .iter()
                .chain(client.games.iter())
                .filter(|g| !installed.contains(g.app_id.as_str()))
                .map(|g| {
                    let mut game = entries::owned(g, art.get(&g.app_id), remote.get(&g.app_id));
                    game.store_hidden = is_hidden(&g.app_id);
                    Arc::new(game)
                }),
        );
        games.sort_by(|a, b| a.app_name.cmp(&b.app_name));
        let missing_art = games
            .iter()
            .map(|g| g.app_name.clone())
            .filter(|id| !remote.contains_key(id) && entries::needs_remote_art(art.get(id)))
            .collect();
        let changed = {
            let old = self.library.read();
            old.found != found
                || old.hidden_known != hidden_known
                || old.games.len() != games.len()
                || old
                    .games
                    .iter()
                    .zip(&games)
                    .any(|(a, b)| !entries::same(a, b))
        };
        let by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        let manifests = apps
            .iter()
            .map(|a| (a.app_id.clone(), a.manifest.clone()))
            .collect();
        let windows_builds = apps
            .iter()
            .filter(|a| a.windows_build)
            .map(|a| a.app_id.clone())
            .collect();
        *self.library.write() = Arc::new(Library {
            found,
            games,
            by_app,
            manifests,
            windows_builds,
            missing_art,
            hidden_known,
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

        let (steamid, games) = match fetched {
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

        let mut cache = (*slot.library).clone();
        let changed = cache.games != games || cache.steamid != steamid;
        cache.steamid = steamid;
        cache.games = games;
        if slot_id == MAIN_ACCOUNT {
            cache.art = self.remote_art.read().clone();
        }
        if changed {
            let files = self.files.for_slot(slot_id);
            let to_write = cache.clone();
            tokio::task::spawn_blocking(move || files.write_library(&to_write)).await??;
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
        let language = entries::store_language(&(self.settings)().ui_language);
        let found = match client.store_assets(&missing, language, "US").await {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!("reading Steam store art: {e:#}");
                return Ok(false);
            }
        };
        let mut updated_art = self.remote_art.read().clone();
        let mut changed = false;
        for id in missing {
            let key = id.to_string();
            let art = found.get(&id).map(entries::remote_art).unwrap_or_default();
            if updated_art.get(&key) != Some(&art) {
                updated_art.insert(key, art);
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        *self.remote_art.write() = updated_art.clone();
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
        tokio::task::spawn_blocking(move || files.write_library(&main_cache)).await??;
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

    /// Watch the `steamapps` folders of every Steam library and read the
    /// library again once they settle, so installs and removals made in Steam
    /// show without a refresh. Re-armed when the libraries change.
    fn watch_libraries(&self) {
        use notify::{RecursiveMode, Watcher as _};
        if !self.local_enabled() {
            *self.watcher.lock() = None;
            return;
        }
        let folders: Vec<PathBuf> = scan::libraries(&self.steam_installs())
            .into_iter()
            .map(|l| l.join("steamapps"))
            .collect();
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(f, _)| *f == folders) {
            return;
        }
        *slot = None;
        if folders.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Only manifests and the library list matter; game files
            // changing under `common/` are not watched.
            let relevant = event.is_ok_and(|e| {
                !e.kind.is_access()
                    && e.paths
                        .iter()
                        .any(|p| p.extension().is_some_and(|x| x == "acf" || x == "vdf"))
            });
            if relevant {
                let _ = tx.send(());
            }
        });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("watching Steam libraries: {e}");
                return;
            }
        };
        for folder in &folders {
            if let Err(e) = watcher.watch(folder, RecursiveMode::NonRecursive) {
                tracing::warn!("watching {}: {e}", folder.display());
            }
        }
        let me = self.me.clone();
        runtime.spawn(async move {
            while rx.recv().await.is_some() {
                loop {
                    match tokio::time::timeout(SETTLE, rx.recv()).await {
                        Ok(Some(())) => continue,
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                let Some(store) = me.upgrade() else { return };
                if !store.local_enabled() {
                    return;
                }
                match store.scan().await {
                    Ok(true) => store.bus.emit(Event::LibraryChanged(Runner::Steam)),
                    Ok(false) => {}
                    Err(e) => tracing::warn!("reading the Steam library again: {e:#}"),
                }
            }
        });
        *slot = Some((folders, watcher));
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
        compat::launch_options_state(&self.steam_dir(), steamid, app_name).await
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

    /// The account's friends, with what they are playing; `None` without a
    /// signed-in account. A list read within [`friends::MAX_AGE`] is reused
    /// unless `force`.
    pub async fn friends(&self, force: bool) -> Result<Option<Friends>> {
        if !self.has_account() {
            return Ok(None);
        }
        let mut cached = self.friends.lock().await;
        if !force && cached.is_fresh() {
            return Ok(Some(cached.clone()));
        }
        let session = self
            .live_session()
            .await
            .context("Steam couldn't renew your sign-in. Check your connection and try again.")?;
        let auth = session
            .auth()
            .context("Steam sign-in changed. Sign in to Steam again.")?;
        let client = self.client()?;
        let read = async {
            let ids = client.friend_list(auth, session.steamid()?).await?;
            client.player_summaries(auth, &ids).await
        };
        let players = read.await.map_err(|e| {
            if e.downcast_ref() == Some(&irori_steam_api::SteamError::NotShared) {
                e.context("Steam didn't share your friends list with Irori's sign-in")
            } else {
                e.context("Couldn't read your Steam friends")
            }
        })?;
        *cached = Friends {
            list: friends::from_summaries(players),
            read_at: Some(Instant::now()),
        };
        Ok(Some(cached.clone()))
    }

    /// Open `link` in the Steam client.
    pub async fn open_friend_link(&self, link: FriendLink) -> Result<()> {
        self.opener
            .open_link(&self.steam_dir(), &link.url())
            .await
            .context("Steam didn't open")
    }
}

#[async_trait]
impl Store for SteamStore {
    fn runner(&self) -> Runner {
        Runner::Steam
    }

    /// Reads Steam's files and every saved Steam account (no network).
    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        let files = self.files.clone();
        let dir = self.steam_dir();
        let (slots, art, local_users) = tokio::task::spawn_blocking(move || {
            let local_users: HashMap<String, LocalSteamUser> =
                compat::login_switch::local_users(&dir)
                    .into_iter()
                    .map(|u| (u.steamid.clone(), u))
                    .collect();
            let mut slots = Vec::new();
            let main_files = files.for_slot(MAIN_ACCOUNT);
            let main_session = main_files.read_session();
            let main_cache = main_files.read_library();
            let art = main_cache.art.clone();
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
            }
            for id in files.extra_slot_ids() {
                let slot_files = files.for_slot(&id);
                let Some(session) = slot_files.read_session() else {
                    continue;
                };
                let cache = slot_files.read_library();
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
            (slots, art, local_users)
        })
        .await?;
        self.load_client_library().await?;
        *self.local_users.write() = local_users;
        *self.remote_art.write() = art;
        *self.account_slots.write() = slots;
        if self.local_enabled() || self.has_account() {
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
        let (games, renewed) = account::fetch_library_renewing(client, &session).await?;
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
        if let Ok(local_users) = tokio::task::spawn_blocking(move || {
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

        let files = self.files.for_slot(&target_slot);
        let cache = LibraryCache {
            steamid: session.steamid.clone(),
            games,
            art: if target_slot == MAIN_ACCOUNT {
                self.remote_art.read().clone()
            } else {
                HashMap::new()
            },
        };
        let (to_save, cache_to_save) = (session.clone(), cache.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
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
        Ok(())
    }

    /// Forgets one signed-in Steam account; other accounts and installed games stay.
    async fn account_logout(&self, slot: &str) -> Result<()> {
        let _ops = self.account_ops.lock().await;
        let files = self.files.for_slot(slot);
        let root_files = self.files.clone();
        let art = self.remote_art.read().clone();
        let slot_owned = slot.to_string();
        tokio::task::spawn_blocking(move || -> Result<()> {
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
        }
        self.scan().await?;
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
        if !self.local_enabled() && !self.has_account() {
            *self.watcher.lock() = None;
            return Ok(());
        }
        let found = self.library.read().found;
        let mut changed = self.scan().await?;
        // Working offline, the accounts' libraries stay as last read.
        let account = if irori_core::net::working_offline() {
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

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.library.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.library.read().by_app.get(app_name).cloned()
    }

    /// The store page's description, requirements, genres and
    /// screenshots, in Irori's language when Steam has it.
    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let game = self.require_game(app_name)?;
        if let Some(known) = self.details.lock().get(app_name) {
            return Ok(known.clone());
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
        _app_name: &str,
        _platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!(NOT_MANAGED)
    }

    /// Steam keeps its games up to date itself.
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(
        &self,
        _app_name: &str,
        _request: &InstallRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn update(
        &self,
        _app_name: &str,
        _request: &UpdateRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn repair(&self, _app_name: &str, _ctx: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_MANAGED.into()))
    }

    async fn uninstall(&self, _app_name: &str, _args: RemoveArgs) -> Result<()> {
        bail!(NOT_MANAGED)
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
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let game = self.require_game(app_name)?;
        if !game.is_installed {
            bail!("{} isn't installed. Install it in Steam first.", game.title);
        }
        let (manifest, windows_build) = {
            let library = self.library.read();
            (
                library.manifests.get(app_name).cloned().unwrap_or_default(),
                library.windows_builds.contains(app_name),
            )
        };
        let args = client::game_args(
            &request.settings.launcher_args,
            &request.extra_args,
            cfg!(windows) || windows_build,
        );
        let install_path = game.install.as_ref().map(|i| i.install_path.clone());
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
        // Steam is handed the game here, detached, rather than started as the
        // session's program: a Steam this starts must not end with the
        // session or depend on Irori.
        let commands = client::launch_commands(&self.steam_dir(), &game.app_name, &args).await;
        let command = self
            .opener
            .hand_over(commands)
            .await
            .context("Steam didn't open")?;
        client::log_handover(&request.log_file, &command).await;
        Ok(LaunchPlan {
            command: client::handed_over(),
            track_wineserver: false,
            watch: Some(Arc::new(
                watch::SteamGameWatch::new(
                    game.app_name.to_string(),
                    install_path.unwrap_or_default(),
                    manifest,
                )
                .with_active_counter(self.active_watches.clone()),
            )),
        })
    }

    /// Opens the matching `steam://` link; Steam asks the user itself.
    async fn client_action(&self, app_name: &str, action: ClientAction) -> Result<()> {
        let link = match action {
            ClientAction::Install => ClientLink::Install,
            ClientAction::Uninstall => ClientLink::Uninstall,
            ClientAction::Verify => ClientLink::Verify,
            ClientAction::Show => ClientLink::Details,
        };
        self.opener
            .open_link(&self.steam_dir(), &link.url(app_name))
            .await
            .context("Steam didn't open")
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
        let dir = self.steam_dir();
        let steamids: Vec<String> = self
            .account_slots
            .read()
            .iter()
            .map(|s| s.session.steamid.clone())
            .collect();
        let mut minutes = tokio::task::spawn_blocking(move || {
            if steamids.is_empty() {
                return scan::playtime_minutes(&dir, None);
            }
            let mut combined: HashMap<String, u64> = HashMap::new();
            for sid in &steamids {
                for (app, mins) in scan::playtime_minutes(&dir, Some(sid)) {
                    let entry = combined.entry(app).or_default();
                    *entry = (*entry).max(mins);
                }
            }
            combined
        })
        .await?;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{AppSettings, HostPlatform};

    fn write_manifest(lib: &Path, id: &str, name: &str) {
        std::fs::create_dir_all(lib.join("steamapps/common").join(name)).unwrap();
        std::fs::write(
            lib.join(format!("steamapps/appmanifest_{id}.acf")),
            format!(
                "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"4\" \"installdir\" \"{name}\" \"SizeOnDisk\" \"2048\" \"buildid\" \"7\" }}"
            ),
        )
        .unwrap();
    }

    /// Nothing listens there, so store art requests fail at once.
    fn offline() -> Endpoints {
        let dead = "http://127.0.0.1:9".to_string();
        Endpoints {
            api: dead.clone(),
            store: dead.clone(),
            login: dead.clone(),
            assets: dead,
        }
    }

    fn store(steam: &Path, settings: AppSettings) -> Arc<SteamStore> {
        store_at(steam, settings, offline())
    }

    fn store_at(steam: &Path, settings: AppSettings, endpoints: Endpoints) -> Arc<SteamStore> {
        let settings = Arc::new(settings);
        SteamStore::with_layout(
            EventBus::new(),
            Arc::new(move || settings.clone()),
            steam.to_path_buf(),
            &steam.join("irori"),
            endpoints,
        )
    }

    /// An access token valid for an hour.
    fn token(steamid: u64) -> String {
        use base64::Engine as _;
        let b64 = |v: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        let exp = irori_core::util::unix_now() + 3600;
        format!(
            "{}.{}.sig",
            b64(r#"{"alg":"EdDSA"}"#),
            b64(&format!(
                r#"{{"sub":"{steamid}","exp":{exp},"aud":["web","client"]}}"#
            ))
        )
    }

    #[tokio::test]
    async fn signs_in_lists_owned_and_family_games_and_signs_out() {
        use irori_depot::test_server::{Resp, TestServer};
        let server = TestServer::start(|req| {
            let path = req.path.as_str();
            if path.starts_with("/IPlayerService/GetOwnedGames/") {
                Resp::json(serde_json::json!({"response": {"game_count": 2, "games": [
                    {"appid": 620, "name": "Portal 2", "playtime_forever": 300},
                    {"appid": 70, "name": "Half-Life", "playtime_forever": 42}
                ]}}))
            } else if path.starts_with("/IFamilyGroupsService/GetFamilyGroupForUser/") {
                Resp::json(serde_json::json!({"response": {"family_groupid": "9"}}))
            } else if path.starts_with("/IFamilyGroupsService/GetSharedLibraryApps/") {
                Resp::json(serde_json::json!({"response": {"apps": [
                    {"appid": 400, "name": "Portal", "owner_steamids": ["2"]}
                ]}}))
            } else if path.starts_with("/IStoreBrowseService/GetItems/") {
                Resp::json(serde_json::json!({"response": {"store_items": [
                    {"appid": 70, "assets": {
                        "asset_url_format": "steam/apps/70/abc/${FILENAME}",
                        "library_capsule": "library_capsule.jpg"
                    }}
                ]}}))
            } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
                Resp::json(serde_json::json!({"response": {"accounts": [{
                    "public_data": {"steamid": "76561197960265729", "persona_name": "player"}
                }]}}))
            } else {
                Resp::status(404)
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        write_manifest(&steam, "620", "Portal 2");
        let endpoints = Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        };
        let s = store_at(&steam, AppSettings::default(), endpoints.clone());
        s.init().await.unwrap();
        assert_eq!(s.games().len(), 1);
        assert!(s.accounts().is_empty());
        assert_eq!(s.login_flow(), LoginFlow::InApp);

        let input = account::web_login_input(&format!(
            r#"{{"steamid":"76561197960265729","accessToken":"{}","refreshCookie":"76561197960265729%7C%7C{}"}}"#,
            token(76561197960265729),
            token(76561197960265729)
        ))
        .unwrap();
        let user = s.login(&input).await.unwrap();
        assert_eq!(user.account_id, "76561197960265729");
        assert_eq!(user.display_name, "player");
        let ids: Vec<String> = s.games().iter().map(|g| g.app_name.clone()).collect();
        assert_eq!(ids, ["400", "620", "70"]);
        assert!(s.game("620").unwrap().is_installed);
        let half_life = s.game("70").unwrap();
        assert!(!half_life.is_installed && half_life.installable);
        // Newer apps' art comes from the store's hashed address.
        assert!(
            half_life
                .cover_art()
                .unwrap()
                .ends_with("/steam/apps/70/abc/library_capsule.jpg")
        );
        let accounts = s.accounts();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].games, 3);
        assert_eq!(accounts[0].installed, 1);
        // The account's playtime counts where this computer has none.
        assert_eq!(s.remote_playtime().await.unwrap()["70"], 42);
        assert!(
            s.launch(
                "70",
                &LaunchRequest {
                    settings: Default::default(),
                    environment: Default::default(),
                    option: None,
                    extra_args: Vec::new(),
                    offline: false,
                    skip_version_check: false,
                    log_file: dir.path().join("log"),
                },
                OpContext::detached()
            )
            .await
            .is_err(),
            "games that aren't installed don't start"
        );

        // A new start reads the account from disk without the network.
        let again = store(&steam, AppSettings::default());
        again.init().await.unwrap();
        assert_eq!(again.games().len(), 3);
        assert_eq!(again.user().unwrap().display_name, "player");

        s.logout().await.unwrap();
        assert_eq!(s.games().len(), 1);
        assert!(s.accounts().is_empty());
        assert_eq!(s.user().unwrap().account_id, "local");
        assert!(s.login("a pasted code").await.is_err());
    }

    /// The arguments after `-applaunch <id>` of what Steam was last handed,
    /// or those of Steam's `run` link when Steam's program isn't found.
    fn launched_args(s: &SteamStore) -> Vec<String> {
        let argv: Vec<String> = s
            .opener
            .opened()
            .last()
            .expect("Steam was handed the game")
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        if let Some(i) = argv.iter().position(|a| a == "-applaunch") {
            return argv[i + 2..].to_vec();
        }
        let link = argv.last().unwrap();
        let encoded = link
            .strip_prefix("steam://run/620//")
            .and_then(|l| l.strip_suffix('/'))
            .unwrap_or_else(|| panic!("{link}"));
        let joined: String = url::form_urlencoded::parse(format!("a={encoded}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        irori_core::process::split_program_args(true, &joined)
    }

    #[tokio::test]
    async fn launch_options_reach_a_windows_build_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("steamapps/common/Portal 2")).unwrap();
        // A game Steam runs through Proton, as its manifest says.
        std::fs::write(
            steam.join("steamapps/appmanifest_620.acf"),
            "\"AppState\" { \"appid\" \"620\" \"name\" \"Portal 2\" \"StateFlags\" \"4\" \"installdir\" \"Portal 2\" \"UserConfig\" { \"platform_override_dest\" \"linux\" \"platform_override_source\" \"windows\" } }",
        )
        .unwrap();
        let s = store(&steam, AppSettings::default());
        s.init().await.unwrap();
        let request = LaunchRequest {
            settings: irori_core::GameSettings {
                launcher_args: r#"-savedir C:\Users\me\saves "+connect 10.0.0.2:27015""#.into(),
                ..Default::default()
            },
            environment: Default::default(),
            option: None,
            extra_args: vec!["-novid".into()],
            offline: false,
            skip_version_check: false,
            log_file: dir.path().join("log"),
        };
        s.launch("620", &request, OpContext::detached())
            .await
            .unwrap();
        assert_eq!(
            launched_args(&s),
            [
                "-savedir",
                r"C:\Users\me\saves",
                "+connect 10.0.0.2:27015",
                "-novid"
            ]
        );
    }

    #[tokio::test]
    async fn flags_the_games_hidden_in_steam() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        write_manifest(&steam, "620", "Portal 2");
        write_manifest(&steam, "400", "Portal");
        let user = steam.join("userdata/5/config");
        std::fs::create_dir_all(user.join("cloudstorage")).unwrap();
        std::fs::write(user.join("localconfig.vdf"), "\"UserLocalConfigStore\" { }").unwrap();
        let write_hidden = |ids: &str| {
            let value = serde_json::to_string(&format!(
                r#"{{"id":"hidden","added":[{ids}],"removed":[]}}"#
            ))
            .unwrap();
            std::fs::write(
                user.join("cloudstorage/cloud-storage-namespace-1.json"),
                format!(
                    r#"[["user-collections.hidden", {{"key": "user-collections.hidden", "timestamp": 1, "value": {value}, "version": "1"}}]]"#
                ),
            )
            .unwrap();
        };

        // Without the files Irori can't tell, and says so.
        let s = store(&steam, AppSettings::default());
        s.init().await.unwrap();
        assert!(s.games().iter().all(|g| !g.store_hidden));
        assert!(!s.hidden_games().known);

        write_hidden("620");
        let mut events = s.bus.subscribe();
        s.refresh(false).await.unwrap();
        assert!(s.game("620").unwrap().store_hidden, "still listed, flagged");
        assert!(!s.game("400").unwrap().store_hidden);
        assert_eq!(
            s.hidden_games(),
            SteamHiddenGames {
                known: true,
                count: 1,
                signed_in: false,
                steam_found: true,
            }
        );
        assert!(matches!(
            events.try_recv(),
            Ok(Event::LibraryChanged(Runner::Steam))
        ));

        // Unhidden in Steam: the flag goes, and the library changes.
        write_hidden("");
        s.refresh(false).await.unwrap();
        assert!(!s.game("620").unwrap().store_hidden);
        assert!(matches!(
            events.try_recv(),
            Ok(Event::LibraryChanged(Runner::Steam))
        ));

        // A signed-in account never takes another user's hidden games.
        write_hidden("620");
        s.set_test_session(Some(
            account::parse_login_input(&account::api_key_login_input(
                76_561_197_960_265_728u64 + 9,
                "0123456789abcdef0123456789abcdef",
            ))
            .unwrap(),
        ));
        s.scan().await.unwrap();
        assert!(!s.game("620").unwrap().store_hidden);
        let state = s.hidden_games();
        assert!(!state.known && state.signed_in);
    }

    #[tokio::test]
    async fn reads_friends_briefly_cached_and_only_with_an_account() {
        use irori_depot::test_server::{Resp, TestServer};
        let refuse = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refusing = refuse.clone();
        let server = TestServer::start(move |req| {
            let path = req.path.as_str();
            if path.starts_with("/IPlayerService/GetOwnedGames/") {
                Resp::json(serde_json::json!({"response": {"games": []}}))
            } else if path.starts_with("/IFriendsListService/GetFriendsList/") {
                if refusing.load(std::sync::atomic::Ordering::SeqCst) {
                    return Resp::status(401);
                }
                Resp::json(serde_json::json!({"response": {"friendslist": {"friends": [
                    {"ulfriendid": "76561197960265730", "efriendrelationship": 3}
                ]}}}))
            } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
                Resp::json(serde_json::json!({"response": {"accounts": [{
                    "public_data": {"steamid": "76561197960265730", "persona_name": "Ada"},
                    "private_data": {"persona_state": 1, "game_id": "620",
                                     "game_extra_info": "Portal 2"}
                }]}}))
            } else {
                Resp::json(serde_json::json!({"response": {}}))
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let endpoints = Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        };
        let s = store_at(&steam, AppSettings::default(), endpoints);
        s.init().await.unwrap();
        assert!(s.friends(false).await.unwrap().is_none());
        let asked = |server: &TestServer| {
            server
                .requests()
                .iter()
                .filter(|r| r.path.starts_with("/IFriendsListService/GetFriendsList/"))
                .count()
        };
        assert_eq!(asked(&server), 0, "no account, no request");

        let input = account::web_login_input(&format!(
            r#"{{"steamid":"76561197960265729","accessToken":"{}"}}"#,
            token(76561197960265729)
        ))
        .unwrap();
        s.login(&input).await.unwrap();
        let friends = s.friends(false).await.unwrap().unwrap();
        assert_eq!(friends.list.len(), 1);
        assert_eq!(friends.list[0].name, "Ada");
        assert_eq!(friends.playing(620).count(), 1);
        s.friends(false).await.unwrap();
        assert_eq!(asked(&server), 1, "a fresh list is reused");
        s.friends(true).await.unwrap();
        assert_eq!(asked(&server), 2);

        // Steam refusing the friends list leaves the sign-in alone.
        refuse.store(true, std::sync::atomic::Ordering::SeqCst);
        let e = s.friends(true).await.unwrap_err();
        assert!(e.downcast_ref::<irori_core::SessionExpired>().is_none());
        assert!(format!("{e:#}").contains("didn't share"), "{e:#}");
        assert!(s.has_account());

        s.logout().await.unwrap();
        assert!(s.friends(false).await.unwrap().is_none());
    }

    /// The Web API refusing an access token whose claims still look valid
    /// renews it with the web refresh cookie instead of asking to sign in again
    /// (issue #165), and a refresh cookie Steam replaced is kept.
    #[tokio::test]
    async fn renews_a_refused_access_token_instead_of_signing_out() {
        use irori_depot::test_server::{Resp, TestServer};
        let steamid = 76561197960265729u64;
        let old = token(steamid);
        // Another token: same claims, another signature.
        let new = old.replace(".sig", ".renewed");
        let rotated_jwt = old.replace(".sig", ".rot");
        let rotated_cookie = format!("{steamid}%7C%7C{rotated_jwt}");
        let (old_t, new_t, rot_c) = (old.clone(), new.clone(), rotated_cookie.clone());
        let server = TestServer::start(move |req| {
            let path = req.path.as_str();
            if path.starts_with("/jwt/refresh") {
                Resp {
                    status: 302,
                    headers: vec![
                        ("location".into(), "/login/settoken?nonce=1".into()),
                        (
                            "set-cookie".into(),
                            format!("steamRefresh_steam={rot_c}; Path=/; HttpOnly"),
                        ),
                    ],
                    ..Default::default()
                }
            } else if path.starts_with("/login/settoken") {
                Resp {
                    status: 302,
                    headers: vec![
                        ("location".into(), "/".into()),
                        (
                            "set-cookie".into(),
                            format!("steamLoginSecure={steamid}%7C%7C{new_t}; Path=/; HttpOnly"),
                        ),
                    ],
                    ..Default::default()
                }
            } else if path.starts_with("/IPlayerService/GetOwnedGames/") {
                if path.contains(&old_t) {
                    Resp::status(401)
                } else {
                    Resp::json(serde_json::json!({"response": {"games": [
                        {"appid": 620, "name": "Portal 2", "playtime_forever": 300}
                    ]}}))
                }
            } else if path.starts_with("/IFamilyGroupsService/GetFamilyGroupForUser/") {
                Resp::json(serde_json::json!({"response": {}}))
            } else if path.starts_with("/IPlayerService/GetPlayerLinkDetails/") {
                Resp::json(serde_json::json!({"response": {"accounts": [{
                    "public_data": {"steamid": steamid.to_string(), "persona_name": "player"}
                }]}}))
            } else {
                Resp::status(404)
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let endpoints = Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        };
        let s = store_at(&steam, AppSettings::default(), endpoints.clone());
        s.init().await.unwrap();
        let initial_refresh = format!("{steamid}%7C%7C{old}");
        let input = account::web_login_input(&format!(
            r#"{{"steamid":"{steamid}","accessToken":"{old}","refreshCookie":"{initial_refresh}"}}"#
        ))
        .unwrap();
        s.login(&input).await.unwrap();
        assert_eq!(s.merged_account_games().len(), 1);
        let saved = s.files.read_session().unwrap();
        assert_eq!(
            saved.auth(),
            Some(irori_steam_api::SteamAuth::WebSession(&new))
        );
        match &saved.auth {
            account::SessionAuth::WebSession { refresh_cookie, .. } => {
                assert_eq!(refresh_cookie.as_deref(), Some(rotated_cookie.as_str()));
            }
            other => panic!("expected WebSession, got {other:?}"),
        }

        // After a restart, the saved (now refused) token is renewed too.
        s.files
            .write_session(&Session {
                auth: account::SessionAuth::WebSession {
                    access_token: old.clone(),
                    refresh_cookie: Some(rotated_cookie.clone()),
                },
                ..saved
            })
            .unwrap();
        let again = store_at(&steam, AppSettings::default(), endpoints);
        again.init().await.unwrap();
        again.refresh(true).await.unwrap();
        assert!(again.has_account());
        assert_eq!(
            again.files.read_session().unwrap().auth(),
            Some(irori_steam_api::SteamAuth::WebSession(&new))
        );
    }

    #[tokio::test]
    async fn connects_with_api_key_and_reads_library_and_friends() {
        use irori_depot::test_server::{Resp, TestServer};
        let steamid = 76561197960265729u64;
        let key = "0123456789ABCDEF0123456789ABCDEF";
        let server = TestServer::start(move |req| {
            let path = req.path.as_str();
            if path.starts_with("/IPlayerService/GetOwnedGames/")
                && path.contains(&format!("key={key}"))
            {
                Resp::json(serde_json::json!({"response": {"game_count": 1, "games": [
                    {"appid": 620, "name": "Portal 2", "playtime_forever": 120}
                ]}}))
            } else if path.starts_with("/ISteamUser/GetFriendList/v1/") {
                Resp::json(serde_json::json!({"friendslist": {"friends": [
                    {"steamid": "76561197960265730", "relationship": "friend"}
                ]}}))
            } else if path.starts_with("/ISteamUser/GetPlayerSummaries/v2/") {
                if path.contains("76561197960265730") {
                    Resp::json(serde_json::json!({"response": {"players": [{
                        "steamid": "76561197960265730",
                        "personaname": "Ada",
                        "personastate": 1,
                        "gameid": "620",
                        "gameextrainfo": "Portal 2"
                    }]}}))
                } else {
                    Resp::json(serde_json::json!({"response": {"players": [{
                        "steamid": steamid.to_string(),
                        "personaname": "KeyPlayer",
                        "personastate": 1
                    }]}}))
                }
            } else {
                Resp::status(404)
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let endpoints = Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        };
        let s = store_at(&steam, AppSettings::default(), endpoints);
        s.init().await.unwrap();

        let input = account::api_key_login_input(steamid, key);
        let user = s.login(&input).await.unwrap();
        assert_eq!(user.display_name, "KeyPlayer");
        assert_eq!(s.games().len(), 1);
        assert_eq!(s.games()[0].title, "Portal 2");

        let friends = s.friends(false).await.unwrap().unwrap();
        assert_eq!(friends.list.len(), 1);
        assert_eq!(friends.list[0].name, "Ada");
        assert_eq!(friends.playing(620).count(), 1);
    }

    #[tokio::test]
    async fn legacy_session_expires_cleanly_on_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let s = store(&steam, AppSettings::default());
        std::fs::create_dir_all(s.files.session.parent().unwrap()).unwrap();
        std::fs::write(
            &s.files.session,
            r#"{"accountName":"legacy","steamid":"76561197960265729","refreshToken":"old","accessToken":"old"}"#,
        )
        .unwrap();
        s.init().await.unwrap();
        assert!(s.has_account());
        let err = s.refresh(true).await.unwrap_err();
        assert!(err.downcast_ref::<irori_core::SessionExpired>().is_some());
    }

    #[tokio::test]
    async fn lists_and_launches_installed_games() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        let s = store(&steam, AppSettings::default());
        s.init().await.unwrap();
        assert!(s.user().is_none(), "no Steam folder, no local account");
        assert!(s.games().is_empty());

        write_manifest(&steam, "620", "Portal 2");
        let mut events = s.bus.subscribe();
        s.refresh(false).await.unwrap();
        assert!(matches!(
            events.try_recv(),
            Ok(Event::AccountChanged(Runner::Steam))
        ));
        assert!(matches!(
            events.try_recv(),
            Ok(Event::LibraryChanged(Runner::Steam))
        ));
        assert!(s.is_logged_in());
        let game = s.game("620").unwrap();
        assert_eq!(game.title, "Portal 2");
        assert!(game.is_installed && !game.installable);
        assert_eq!(
            game.installed_platform(),
            Some(HostPlatform::current().native())
        );
        assert_eq!(
            game.install_path().unwrap(),
            steam.join("steamapps/common/Portal 2")
        );
        assert!(s.is_available("620").await);
        assert!(
            game.cover_art()
                .unwrap()
                .ends_with("/620/library_600x900_2x.jpg")
        );

        // A refresh that finds nothing new stays quiet.
        s.refresh(false).await.unwrap();
        assert!(events.try_recv().is_err());

        let request = LaunchRequest {
            settings: Default::default(),
            environment: Default::default(),
            option: None,
            extra_args: vec!["-novid".into()],
            offline: false,
            skip_version_check: false,
            log_file: dir.path().join("log"),
        };
        let plan = s
            .launch("620", &request, OpContext::detached())
            .await
            .unwrap();
        let opened = |s: &SteamStore| -> Vec<String> {
            s.opener
                .opened()
                .last()
                .unwrap()
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let args = opened(&s);
        // Steam was handed the game; the plan's own command only exits.
        assert_eq!(plan.command.to_string(), client::handed_over().to_string());
        // Arguments go through `-applaunch`, or Steam's `run` link when its
        // program isn't found.
        assert!(
            args.ends_with(&["-applaunch".into(), "620".into(), "-novid".into()])
                || args.last().unwrap() == "steam://run/620//-novid/",
            "{args:?}"
        );
        assert!(plan.watch.is_some(), "the session follows the game");
        let plain = LaunchRequest {
            extra_args: Vec::new(),
            ..request.clone()
        };
        let plan = s
            .launch("620", &plain, OpContext::detached())
            .await
            .unwrap();
        assert_eq!(opened(&s).last().unwrap(), "steam://rungameid/620");
        assert_eq!(plan.command.to_string(), client::handed_over().to_string());
        assert!(
            s.launch("1", &request, OpContext::detached())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn leaves_installs_to_steam() {
        let dir = tempfile::tempdir().unwrap();
        write_manifest(dir.path(), "400", "Portal");
        let s = store(dir.path(), AppSettings::default());
        s.init().await.unwrap();
        assert!(s.uninstall("400", RemoveArgs::default()).await.is_err());
        assert!(s.forget_install("400").await.is_err());
        assert!(
            s.set_install_path("400", Path::new("/elsewhere"))
                .await
                .is_err()
        );
        assert!(matches!(
            s.repair("400", OpContext::detached()).await.unwrap(),
            Outcome::Error(_)
        ));
        assert!(s.updatable_games().await.unwrap().is_empty());
        assert!(s.game("400").unwrap().is_installed);
    }

    /// Client links go through the opener, which starts them detached from
    /// Irori, never through a run that waits on Steam's output.
    #[tokio::test]
    async fn client_links_go_through_the_opener() {
        let dir = tempfile::tempdir().unwrap();
        write_manifest(dir.path(), "400", "Portal");
        let s = store(dir.path(), AppSettings::default());
        s.init().await.unwrap();
        s.client_action("400", ClientAction::Verify).await.unwrap();
        s.open_friend_link(FriendLink::FriendsList).await.unwrap();
        let links: Vec<String> = s
            .opener
            .opened()
            .iter()
            .map(|c| c.args.last().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(links, ["steam://validate/400", "steam://open/friends"]);
    }

    #[tokio::test]
    async fn playtime_follows_the_sync_setting() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("userdata/42/config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \"400\" { \"Playtime\" \"61\" } } } } } }",
        )
        .unwrap();
        let s = store(dir.path(), AppSettings::default());
        assert_eq!(s.remote_playtime().await.unwrap()["400"], 61);
        let off = store(
            dir.path(),
            AppSettings {
                disable_playtime_sync: true,
                ..Default::default()
            },
        );
        assert!(off.remote_playtime().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn steam_local_off_skips_scan_until_activated_and_disconnect_clears() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        write_manifest(&steam, "620", "Portal 2");
        let app = Arc::new(RwLock::new(Arc::new(AppSettings {
            steam_local: false,
            ..Default::default()
        })));
        let app_reader = app.clone();
        let s = SteamStore::with_layout(
            EventBus::new(),
            Arc::new(move || app_reader.read().clone()),
            steam.clone(),
            &steam.join("irori"),
            offline(),
        );
        s.init().await.unwrap();
        assert!(s.user().is_none(), "no local user when steam_local is off");
        assert!(
            s.games().is_empty(),
            "no local scan when steam_local is off"
        );

        *app.write() = Arc::new(AppSettings {
            steam_local: true,
            ..Default::default()
        });
        s.set_active(true).await.unwrap();
        assert!(
            s.user().is_some(),
            "local Steam user appears once activated"
        );
        assert_eq!(s.games().len(), 1);

        *app.write() = Arc::new(AppSettings {
            steam_local: false,
            ..Default::default()
        });
        s.disconnect().await.unwrap();
        assert!(s.user().is_none(), "disconnect clears local Steam user");
        assert!(s.games().is_empty(), "disconnect clears local Steam games");
        assert!(
            steam.join("steamapps/appmanifest_620.acf").is_file(),
            "disconnect never deletes installed game files on disk"
        );
    }

    #[tokio::test]
    async fn multi_account_login_dedup_persistence_and_resolution() {
        use irori_depot::test_server::{Resp, TestServer};

        let alice_id = 76_561_198_000_000_001u64;
        let bob_id = 76_561_198_000_000_002u64;
        let server = TestServer::start(move |req| {
            let path = req.path.as_str();
            if path.starts_with("/IPlayerService/GetOwnedGames/v1") {
                if path.contains(&alice_id.to_string()) {
                    return Resp::json(serde_json::json!({
                        "response": {
                            "games": [
                                { "appid": 620, "name": "Portal 2", "playtime_forever": 100 },
                                { "appid": 400, "name": "Portal", "playtime_forever": 20 }
                            ]
                        }
                    }));
                }
                if path.contains(&bob_id.to_string()) {
                    return Resp::json(serde_json::json!({
                        "response": {
                            "games": [
                                { "appid": 620, "name": "Portal 2", "playtime_forever": 50 },
                                { "appid": 70, "name": "Half-Life", "playtime_forever": 80 }
                            ]
                        }
                    }));
                }
            }
            if path.starts_with("/ISteamUser/GetPlayerSummaries/v2") {
                let name = if path.contains(&alice_id.to_string()) {
                    "Alice"
                } else {
                    "Bob"
                };
                let sid = if path.contains(&alice_id.to_string()) {
                    alice_id.to_string()
                } else {
                    bob_id.to_string()
                };
                return Resp::json(serde_json::json!({
                    "response": {
                        "players": [{ "steamid": sid, "personaname": name }]
                    }
                }));
            }
            Resp::status(404)
        });

        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("Steam");
        std::fs::create_dir_all(steam.join("config")).unwrap();
        std::fs::write(
            steam.join("config/loginusers.vdf"),
            format!(
                "\"users\"\n{{\n\t\"{alice_id}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"Alice\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}}\n\t\"{bob_id}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"Bob\"\n\t\t\"RememberPassword\"\t\t\"1\"\n\t\t\"MostRecent\"\t\t\"0\"\n\t}}\n}}\n"
            ),
        )
        .unwrap();
        write_manifest(&steam, "620", "Portal 2");

        let app_settings = Arc::new(RwLock::new(AppSettings::default()));
        let settings_reader: SettingsFn = {
            let app_settings = app_settings.clone();
            Arc::new(move || Arc::new(app_settings.read().clone()))
        };
        let endpoints = Endpoints {
            api: server.base(),
            store: server.base(),
            login: server.base(),
            assets: server.base(),
        };
        let s = SteamStore::with_layout(
            EventBus::new(),
            settings_reader.clone(),
            steam.clone(),
            &steam.join("irori"),
            endpoints.clone(),
        );
        s.init().await.unwrap();
        assert!(s.can_add_account());
        assert_eq!(s.local_remembered_steamids().len(), 2);

        let alice_in = account::api_key_login_input(alice_id, "0123456789abcdef0123456789abcdef");
        let bob_in = account::api_key_login_input(bob_id, "fedcba9876543210fedcba9876543210");
        s.account_login(None, &alice_in).await.unwrap();
        assert_eq!(s.accounts().len(), 1);
        assert!(s.game_owners().is_empty());

        // Duplicate SteamID is refused.
        assert!(s.account_login(None, &alice_in).await.is_err());

        // Second Steam account lands in slot "2" and merges libraries.
        s.account_login(None, &bob_in).await.unwrap();
        let accts = s.accounts();
        assert_eq!(accts.len(), 2);
        assert_eq!(accts[0].slot, MAIN_ACCOUNT);
        assert_eq!(accts[1].slot, "2");
        assert!(s.game("400").is_some());
        assert!(s.game("70").is_some());

        let owners = s.game_owners();
        assert_eq!(
            owners["620"],
            vec![alice_id.to_string(), bob_id.to_string()]
        );
        assert_eq!(owners["400"], vec![alice_id.to_string()]);
        assert_eq!(owners["70"], vec![bob_id.to_string()]);

        // Sole owner wins regardless of store default.
        assert_eq!(s.game_account("70").unwrap().account_id, bob_id.to_string());
        assert_eq!(
            s.game_account("400").unwrap().account_id,
            alice_id.to_string()
        );

        // Store default breaks ties for shared game 620.
        app_settings
            .write()
            .store_default_accounts
            .insert(Runner::Steam.id().to_string(), bob_id.to_string());
        assert_eq!(
            s.game_account("620").unwrap().account_id,
            bob_id.to_string()
        );

        // Per-game override beats store default.
        app_settings.write().game_accounts.insert(
            GameId::new(Runner::Steam, "620").key(),
            alice_id.to_string(),
        );
        assert_eq!(
            s.game_account("620").unwrap().account_id,
            alice_id.to_string()
        );

        // Reloading from disk preserves both accounts (main at root, slot 2 under accounts/2).
        let reloaded = SteamStore::with_layout(
            EventBus::new(),
            settings_reader,
            steam.clone(),
            &steam.join("irori"),
            endpoints,
        );
        reloaded.init().await.unwrap();
        assert_eq!(reloaded.accounts().len(), 2);
        assert!(reloaded.game("70").is_some());
        assert!(reloaded.game("400").is_some());

        // Logging out slot 2 leaves Alice intact.
        reloaded.account_logout("2").await.unwrap();
        assert_eq!(reloaded.accounts().len(), 1);
        assert_eq!(reloaded.accounts()[0].account_id, alice_id.to_string());
    }
}
