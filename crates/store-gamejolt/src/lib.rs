//! Game Jolt store backend (opt-in through `iroriGameJolt`, off by default).
//!
//! * Login: `frontend` session cookie captured via `irori-sign-in --gamejolt-account`
//!   (or manual fallback), verified against `/site-api/web/touch` and saved via
//!   `irori-secrets` in `auth.json`.
//! * Library: owned, developer, followed (optional), and personal playlists
//!   (`!from_subscription`, optional), cached in `library.json`.
//! * Install, update and repair: accessible builds (filtered through `sellables`)
//!   downloaded via [`irori_depot`] and unpacked into the store's install folder.
//! * Updates: single batch `/web/client/sync` grouped by installed platform.
//! * Launch: official `launchOptions.executable_path` (fallback heuristic scan +
//!   executable picker), with ephemeral `.gj-credentials` (`0600`) written on
//!   online launch and deleted on exit/logout.
//! * Achievements: trophies and user unlocks from `/web/discover/games/trophies/{id}`.

#![forbid(unsafe_code)]

mod catalog;
mod detect;
mod extract;
mod install;
mod launch;
mod records;
mod trophies;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Achievement, Event, EventBus, ExtraFile, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
    Paths, RemoveArgs, Runner, SessionExpired, SettingsFn, Store, UpdateRequest, UserInfo,
};
use irori_gamejolt_api::{ApiError, Client, Os};
use parking_lot::RwLock;

use catalog::State;
pub use records::Layout;
use records::{Auth, InstalledRecord, LibraryCache};
use trophies::TrophyCache;

const TURNED_OFF: &str = "Game Jolt support is turned off in the Stores Hub";

pub(crate) fn os_of(platform: InstallPlatform) -> Result<Os> {
    Ok(match platform {
        InstallPlatform::Windows => Os::Windows,
        InstallPlatform::Linux => Os::Linux,
        InstallPlatform::Mac => Os::Mac,
        InstallPlatform::Browser => bail!("Game Jolt browser games open on their Game Jolt page"),
    })
}

pub(crate) fn session_error(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<ApiError>() {
        Some(api) if api.unauthorized => {
            let reason = api.message.clone();
            e.context(SessionExpired::new(Runner::GameJolt, reason))
        }
        _ => e,
    }
}

/// The Game Jolt store backend.
pub struct GameJoltStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    api_base: String,
    state: RwLock<State>,
    files_lock: tokio::sync::Mutex<()>,
    trophies: RwLock<TrophyCache>,
}

impl GameJoltStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_layout(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(Runner::GameJolt),
                cache: paths.store_cache_dir(Runner::GameJolt),
            },
            irori_gamejolt_api::API_BASE,
        )
    }

    pub fn for_account(
        bus: EventBus,
        settings: SettingsFn,
        config: PathBuf,
        cache: PathBuf,
    ) -> Arc<Self> {
        Self::with_layout(
            bus,
            settings,
            Layout { config, cache },
            irori_gamejolt_api::API_BASE,
        )
    }

    pub fn with_layout(
        bus: EventBus,
        settings: SettingsFn,
        layout: Layout,
        api_base: &str,
    ) -> Arc<Self> {
        Arc::new(Self {
            bus,
            settings,
            layout,
            api_base: api_base.to_string(),
            state: RwLock::new(State::default()),
            files_lock: tokio::sync::Mutex::new(()),
            trophies: RwLock::new(TrophyCache::default()),
        })
    }

    fn enabled(&self) -> bool {
        (self.settings)().game_jolt
    }

    fn visible(&self, g: &GameInfo) -> bool {
        g.is_installed || g.installable || (self.settings)().game_jolt_show_browser_only
    }

    fn api(&self) -> Result<Client> {
        let cookie = self
            .state
            .read()
            .auth
            .as_ref()
            .map(|a| a.frontend_cookie.clone())
            .context("Log in to Game Jolt first")?;
        Client::with_base(&self.api_base, &cookie)
    }

    fn parse_game_id(&self, app: &str) -> Result<u64> {
        app.trim()
            .parse::<u64>()
            .ok()
            .filter(|&id| id > 0)
            .with_context(|| format!("invalid Game Jolt game id: {app}"))
    }

    fn record(&self, app: &str) -> Option<InstalledRecord> {
        self.state.read().installed.get(app).cloned()
    }

    fn require_record(&self, app: &str) -> Result<InstalledRecord> {
        self.record(app)
            .with_context(|| format!("{app} is not installed"))
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        tokio::task::spawn_blocking(f)
            .await
            .context("a background task failed")
    }

    async fn update_installed(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, InstalledRecord>),
    ) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        change(&mut installed);
        let layout = self.layout.clone();
        let snapshot = installed.clone();
        Self::blocking(move || records::save_installed(&layout, &snapshot)).await??;
        {
            let mut state = self.state.write();
            state.installed = installed;
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::GameJolt));
        Ok(())
    }

    fn base_dir(&self, request: &InstallRequest) -> PathBuf {
        if request.path.as_os_str().is_empty() {
            irori_core::paths::expand_home(&(self.settings)().install_folder(Runner::GameJolt))
        } else {
            irori_core::paths::expand_home(&request.path.to_string_lossy())
        }
    }
}

#[async_trait]
impl Store for GameJoltStore {
    fn runner(&self) -> Runner {
        Runner::GameJolt
    }

    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (auth, library, installed) = Self::blocking(move || {
            (
                records::load_auth(&layout),
                records::load_library(&layout),
                records::load_installed(&layout),
            )
        })
        .await?;
        let mut state = self.state.write();
        state.auth = auth;
        state.raw_games = library
            .games
            .into_iter()
            .filter(|g| g.id > 0)
            .map(|g| (g.id.to_string(), g))
            .collect();
        state.installed = installed;
        state.recompose();
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        if !self.enabled() {
            return None;
        }
        let state = self.state.read();
        let auth = state.auth.as_ref()?;
        Some(UserInfo {
            account_id: auth.user.id.to_string(),
            display_name: auth.user.name().to_string(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::Browser {
            url: irori_gamejolt_api::LOGIN_URL.into(),
            capture: irori_gamejolt_api::LOGIN_CAPTURE.into(),
            instructions: "Sign in to Game Jolt in the sign-in window. If using an external browser, copy your `frontend` cookie value from gamejolt.com (Developer Tools -> Application -> Cookies) and paste it here.".into(),
        }
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let cookie = irori_gamejolt_api::extract_frontend_cookie(input)
            .context("No Game Jolt session cookie found. Sign in through the sign-in window or paste your `frontend` cookie value.")?;
        let api = Client::with_base(&self.api_base, &cookie)?;
        let user = match api.touch().await {
            Ok(u) => u,
            Err(e) if e.downcast_ref::<ApiError>().is_some_and(|a| a.unauthorized) => {
                bail!("Game Jolt did not accept this session. Sign in again.")
            }
            Err(e) => return Err(e.context("Could not log in to Game Jolt")),
        };
        let auth = Auth {
            frontend_cookie: cookie,
            user,
        };
        let layout = self.layout.clone();
        let saved = auth.clone();
        Self::blocking(move || records::save_auth(&layout, &saved)).await??;
        self.state.write().auth = Some(auth);
        self.trophies.write().clear();
        self.bus.emit(Event::AccountChanged(Runner::GameJolt));
        self.user().context("the login was not kept")
    }

    async fn logout(&self) -> Result<()> {
        let layout = self.layout.clone();
        let installed_snapshot: Vec<InstalledRecord> =
            self.state.read().installed.values().cloned().collect();
        Self::blocking(move || {
            for rec in &installed_snapshot {
                launch::remove_credentials(rec);
            }
            for file in [layout.auth_file(), layout.library_file()] {
                match std::fs::remove_file(&file) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(e).with_context(|| format!("removing {}", file.display()));
                    }
                }
            }
            Ok(())
        })
        .await??;
        {
            let mut state = self.state.write();
            state.auth = None;
            state.raw_games.clear();
            state.recompose();
        }
        self.trophies.write().clear();
        self.bus.emit(Event::AccountChanged(Runner::GameJolt));
        self.bus.emit(Event::LibraryChanged(Runner::GameJolt));
        Ok(())
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let username = {
            let state = self.state.read();
            let Some(auth) = state.auth.as_ref() else {
                return Ok(());
            };
            auth.user.username.clone()
        };
        let app_settings = (self.settings)();
        let api = self.api()?;
        let collections = api
            .library_collections()
            .await
            .map_err(session_error)
            .context("Could not refresh the Game Jolt library")?;

        let targets = catalog::collection_targets(&collections, &username, &app_settings);
        let games_vec = catalog::fetch_collection_games(&api, targets).await?;
        let cache = LibraryCache {
            games: games_vec.clone(),
        };
        let layout = self.layout.clone();
        Self::blocking(move || records::save_library(&layout, &cache)).await??;
        {
            let mut state = self.state.write();
            state.raw_games = games_vec
                .into_iter()
                .map(|g| (g.id.to_string(), g))
                .collect();
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::GameJolt));
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        if !self.enabled() {
            return Vec::new();
        }
        let show_browser = (self.settings)().game_jolt_show_browser_only;
        let state = self.state.read();
        if show_browser {
            state.games.clone()
        } else {
            state
                .games
                .iter()
                .filter(|g| g.is_installed || g.installable)
                .cloned()
                .collect()
        }
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        if !self.enabled() {
            return None;
        }
        let g = self.state.read().by_app.get(app_name).cloned()?;
        self.visible(&g).then_some(g)
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let game_id = self.parse_game_id(app_name)?;
        let api = self.api()?;
        let (header, overview) = tokio::join!(api.game_header(game_id), api.game_overview(game_id));
        let fallback_url = self.game(app_name).and_then(|g| g.store_url.clone());
        Ok(catalog::build_extra_info(
            header.ok().as_ref(),
            overview.ok().as_ref(),
            fallback_url,
        ))
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let game_id = self.parse_game_id(app_name)?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        let os = os_of(platform)?;
        let overview = self
            .api()?
            .game_overview(game_id)
            .await
            .map_err(session_error)?;
        let resumable = self.has_partial_download(app_name).await;
        catalog::build_install_info(app_name, title, platform, os, &overview, query, resumable)
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        if !self.enabled() || self.state.read().auth.is_none() {
            return Ok(Vec::new());
        }
        let records: Vec<(String, InstalledRecord)> = self
            .state
            .read()
            .installed
            .iter()
            .filter(|(_, r)| !r.pinned_version && r.package_id > 0 && r.build_id > 0)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let api = self.api()?;
        catalog::check_updates(&api, records).await
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        let folder_name = irori_core::paths::sanitize(&title);
        let install_dir = self.base_dir(request).join(folder_name);
        if let Some(installer) = &request.installer {
            return self
                .run_offline_install(
                    app_name,
                    &title,
                    installer,
                    install_dir,
                    request.platform,
                    &ctx,
                )
                .await;
        }
        let preferred_package = request.build.as_deref().and_then(|s| s.parse::<u64>().ok());
        self.run_pipeline(
            app_name,
            install_dir,
            request.platform,
            preferred_package,
            install::Mode::Install,
            &ctx,
        )
        .await
    }

    async fn update(
        &self,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let rec = self.require_record(app_name)?;
        self.run_pipeline(
            app_name,
            PathBuf::from(&rec.install_path),
            rec.platform,
            (rec.package_id > 0).then_some(rec.package_id),
            install::Mode::Update,
            &ctx,
        )
        .await
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let rec = self.require_record(app_name)?;
        self.run_pipeline(
            app_name,
            PathBuf::from(&rec.install_path),
            rec.platform,
            (rec.package_id > 0).then_some(rec.package_id),
            install::Mode::Update,
            &ctx,
        )
        .await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let Some(rec) = self.record(app_name) else {
            return Ok(());
        };
        let app_settings = (self.settings)();
        let delete_files = args.delete_files;
        let rec_clone = rec.clone();
        Self::blocking(move || -> Result<()> {
            launch::remove_credentials(&rec_clone);
            if delete_files {
                let path = Path::new(&rec_clone.install_path);
                if path.exists() {
                    irori_core::fs_guard::ensure_deletable(path, &app_settings)?;
                    std::fs::remove_dir_all(path)
                        .with_context(|| format!("removing {}", path.display()))?;
                }
            }
            Ok(())
        })
        .await??;
        self.update_installed(|m| {
            m.remove(app_name);
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        if !path.is_dir() {
            bail!("{} is not a folder", path.display());
        }
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        let game_id = self.parse_game_id(app_name).unwrap_or(0);
        let dir = path.to_path_buf();
        let detect_title = title.clone();
        let (detected, size) = Self::blocking(move || {
            (
                detect::detect_executable(&dir, platform, &detect_title),
                install::folder_size(&dir),
            )
        })
        .await?;
        let mut rec = InstalledRecord {
            title,
            install_path: path.to_string_lossy().into_owned(),
            platform,
            game_id,
            size,
            ..Default::default()
        };
        detect::apply_detection(&mut rec, &detected);
        self.update_installed(|m| {
            m.insert(app_name.to_string(), rec);
        })
        .await
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        let _ = self.require_record(app_name)?;
        let new_path = path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.install_path = new_path;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        let _ = self.require_record(app_name)?;
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.pinned_version = pinned;
            }
        })
        .await
    }

    fn supports_executable_picker(&self) -> bool {
        true
    }

    async fn executable_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<irori_core::ExecutableCandidate>> {
        let rec = self.require_record(app_name)?;
        let dir = PathBuf::from(&rec.install_path);
        let platform = rec.platform;
        let title = rec.title.clone();
        Self::blocking(move || detect::detect_executable(&dir, platform, &title).candidates).await
    }

    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        let rec = self.require_record(app_name)?;
        match executable {
            Some(chosen) => {
                self.update_installed(|m| {
                    if let Some(r) = m.get_mut(app_name) {
                        detect::apply_user_choice(r, chosen);
                    }
                })
                .await
            }
            None => {
                let dir = PathBuf::from(&rec.install_path);
                let platform = rec.platform;
                let title = rec.title.clone();
                let detected =
                    Self::blocking(move || detect::detect_executable(&dir, platform, &title))
                        .await?;
                self.update_installed(|m| {
                    if let Some(r) = m.get_mut(app_name) {
                        detect::apply_detection(r, &detected);
                    }
                })
                .await
            }
        }
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let rec = self.require_record(app_name)?;
        if !request.offline
            && let Ok(api) = self.api()
            && let Ok(game_id) = self.parse_game_id(app_name)
        {
            match api.game_token(game_id).await {
                Ok(token) => {
                    let rec_clone = rec.clone();
                    if let Err(e) =
                        Self::blocking(move || launch::write_credentials(&rec_clone, &token))
                            .await
                            .and_then(|r| r)
                    {
                        tracing::warn!("Could not write Game Jolt .gj-credentials: {e:#}");
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "Could not fetch Game Jolt game token for {app_name} (launching anyway): {e:#}"
                    );
                }
            }
        }
        launch::build_plan(&rec, request)
    }

    async fn after_exit(&self, app_name: &str, _played_secs: u64) -> Result<()> {
        if let Some(rec) = self.record(app_name) {
            let _ = Self::blocking(move || launch::remove_credentials(&rec)).await;
        }
        Ok(())
    }

    async fn achievements(&self, app_name: &str, _language: &str) -> Result<Vec<Achievement>> {
        if !self.enabled() || self.state.read().auth.is_none() {
            return Ok(Vec::new());
        }
        if let Some(cached) = self.trophies.read().get(app_name) {
            return Ok(cached);
        }
        let game_id = self.parse_game_id(app_name)?;
        let resp = self
            .api()?
            .game_trophies(game_id)
            .await
            .map_err(session_error)?;
        let mapped = trophies::map_trophies(&resp);
        self.trophies
            .write()
            .insert(app_name.to_string(), mapped.clone());
        Ok(mapped)
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.trophies.write().forget(app_name);
    }

    async fn extras(&self, app_name: &str) -> Result<Vec<ExtraFile>> {
        if !self.enabled() || self.state.read().auth.is_none() {
            return Ok(Vec::new());
        }
        let game_id = self.parse_game_id(app_name)?;
        let overview = self
            .api()?
            .game_overview(game_id)
            .await
            .map_err(session_error)?;
        Ok(catalog::build_extras(&overview))
    }

    async fn extra_url(&self, _app_name: &str, file: &ExtraFile) -> Result<(String, String)> {
        let build_id: u64 = file
            .id
            .parse()
            .with_context(|| format!("invalid Game Jolt extra build id: {}", file.id))?;
        let url = self
            .api()?
            .download_url(build_id)
            .await
            .map_err(session_error)?;
        let filename = url
            .split(['?', '#'])
            .next()
            .and_then(|u| u.rsplit('/').next())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}.zip", irori_core::paths::sanitize(&file.name)));
        Ok((url, filename))
    }
}

#[cfg(test)]
mod tests;
