//! PlayStation Network read-only store backend (opt-in through `iroriPsn`).
//!
//! * Login: Sony NPSSO 64-character cookie token (via `irori-sign-in` on
//!   `https://ca.account.sony.com/api/v1/ssocookie` or pasted JSON/raw token),
//!   exchanged for OAuth JWT access and refresh tokens stored via `irori-secrets`.
//! * Library: played PS4/PS5 titles cached in `library.json` so the library
//!   remains browsable offline.
//! * Read-only: games cannot be installed, updated, or launched from Irori;
//!   playtime, last-played timestamps, and play counts sync into Irori's stats.

#![forbid(unsafe_code)]

mod records;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, EventBus, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs,
    Runner, SessionExpired, SettingsFn, Store, UpdateRequest, UserInfo,
};
use irori_psn_api::{Client, Endpoints, PsnError, Title, Tokens, identity_from_jwt};
use parking_lot::RwLock;

pub use records::Layout;
use records::{Auth, LibraryCache};

const TURNED_OFF: &str = "PlayStation Network support is turned off in the settings";
const READ_ONLY: &str = "PlayStation Network is a read-only library source";

/// Refresh access tokens 2 minutes before expiry.
const REFRESH_LEEWAY_SECS: i64 = 120;

/// Heroic has no PlayStation Network library, so there is nothing to import.
pub fn import_from_heroic(_heroic_config_dir: &Path) -> Result<()> {
    Ok(())
}

#[derive(Default)]
struct State {
    auth: Option<Auth>,
    titles: HashMap<String, Title>,
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
}

impl State {
    fn recompose(&mut self) {
        let mut titles: Vec<&Title> = self.titles.values().collect();
        titles.sort_by(|a, b| a.title_id.cmp(&b.title_id));
        let mut seen = HashSet::new();
        let mut games = Vec::with_capacity(titles.len());
        for title in titles {
            if title.title_id.trim().is_empty() || !seen.insert(title.title_id.clone()) {
                continue;
            }
            games.push(Arc::new(game_info(title)));
        }
        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }
}

fn game_info(title: &Title) -> GameInfo {
    let tags = title
        .platform_label()
        .map(|label| vec![label.to_string()])
        .unwrap_or_default();
    let art_square = title.best_image_url().map(str::to_string);
    let date_added = title
        .first_played_date_time
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    GameInfo {
        runner: Some(Runner::Psn),
        app_name: title.title_id.clone(),
        title: title.display_name().to_string(),
        art_square,
        is_installed: false,
        install: None,
        installable: false,
        can_run_offline: false,
        platforms: Vec::new(),
        tags,
        date_added,
        ..Default::default()
    }
    .finalize()
}

fn titles_by_id(titles: Vec<Title>) -> HashMap<String, Title> {
    let mut map = HashMap::new();
    for title in titles {
        if !title.title_id.trim().is_empty() {
            map.entry(title.title_id.clone()).or_insert(title);
        }
    }
    map
}

fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn auth_from_tokens(tokens: Tokens, previous: Option<&Auth>) -> Auth {
    let identity = identity_from_jwt(&tokens.access_token);
    let account_id = identity
        .as_ref()
        .map(|id| id.account_id.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            previous
                .map(|p| p.account_id.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "me".to_string());
    let display_name = identity
        .as_ref()
        .and_then(|id| id.online_id.clone())
        .or_else(|| {
            previous
                .map(|p| p.display_name.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "PlayStation".to_string());
    let refresh_token = tokens
        .refresh_token
        .or_else(|| previous.and_then(|p| p.refresh_token.clone()));
    let expires_at = now_unix().saturating_add(tokens.expires_in as i64);
    Auth {
        access_token: tokens.access_token,
        refresh_token,
        expires_at,
        account_id,
        display_name,
    }
}

fn map_psn_error(err: PsnError) -> anyhow::Error {
    match err {
        PsnError::Unauthorized(reason) => SessionExpired::new(Runner::Psn, reason).into(),
        other => other.into(),
    }
}

/// The PlayStation Network read-only store adapter.
pub struct PsnStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    endpoints: Endpoints,
    state: RwLock<State>,
    auth_lock: tokio::sync::Mutex<()>,
}

impl PsnStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_layout(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(Runner::Psn),
                cache: paths.store_cache_dir(Runner::Psn),
            },
            Endpoints::default(),
        )
    }

    /// Construct a store using custom paths and endpoints (for offline tests).
    pub fn with_layout(
        bus: EventBus,
        settings: SettingsFn,
        layout: Layout,
        endpoints: Endpoints,
    ) -> Arc<Self> {
        Arc::new(Self {
            bus,
            settings,
            layout,
            endpoints,
            state: RwLock::new(State::default()),
            auth_lock: tokio::sync::Mutex::new(()),
        })
    }

    fn enabled(&self) -> bool {
        (self.settings)().psn
    }

    fn client(&self) -> Result<Client> {
        let timeout = irori_core::net::request_timeout();
        let http = reqwest::Client::builder()
            .dns_resolver(irori_core::net::resolver())
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(timeout)
            .build()
            .context("Could not set up the PlayStation Network HTTP client")?;
        Ok(Client::with_http_and_endpoints(
            http,
            self.endpoints.clone(),
        ))
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        tokio::task::spawn_blocking(f)
            .await
            .context("a background task failed")
    }

    async fn save_auth_and_update(&self, auth: Auth) -> Result<()> {
        let layout = self.layout.clone();
        let saved = auth.clone();
        Self::blocking(move || records::save_auth(&layout, &saved)).await??;
        self.state.write().auth = Some(auth);
        Ok(())
    }

    /// Ensure we hold a valid access token, refreshing it if expired or if
    /// `force_refresh` is requested after a 401.
    async fn ensure_access_token(&self, client: &Client, force_refresh: bool) -> Result<String> {
        let _guard = self.auth_lock.lock().await;
        let current = self
            .state
            .read()
            .auth
            .clone()
            .context("Sign in to PlayStation Network first")?;
        let expired = current.expires_at <= now_unix().saturating_add(REFRESH_LEEWAY_SECS);
        if !force_refresh && !expired {
            return Ok(current.access_token);
        }
        let refresh = current.refresh_token.clone().ok_or_else(|| {
            anyhow::Error::new(SessionExpired::new(
                Runner::Psn,
                "PlayStation session expired and no refresh token is saved",
            ))
        })?;
        let tokens = client
            .refresh_token(&refresh)
            .await
            .map_err(map_psn_error)?;
        let updated = auth_from_tokens(tokens, Some(&current));
        let access = updated.access_token.clone();
        self.save_auth_and_update(updated).await?;
        Ok(access)
    }
}

#[async_trait]
impl Store for PsnStore {
    fn runner(&self) -> Runner {
        Runner::Psn
    }

    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (auth, library) =
            Self::blocking(move || (records::load_auth(&layout), records::load_library(&layout)))
                .await?;
        let mut state = self.state.write();
        state.auth = auth;
        state.titles = titles_by_id(library.titles);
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
            account_id: auth.account_id.clone(),
            display_name: auth.display_name.clone(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::Browser {
            url: irori_psn_api::LOGIN_URL.into(),
            capture: irori_psn_api::LOGIN_CAPTURE.into(),
            instructions: "Sign in to PlayStation in your browser, then open https://ca.account.sony.com/api/v1/ssocookie and paste the 64-character NPSSO value or full JSON here.".into(),
        }
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        if irori_core::net::working_offline() {
            bail!(irori_core::net::WorkingOffline);
        }
        let client = self.client()?;
        let tokens = client
            .login_with_npsso(input)
            .await
            .context("Could not sign in to PlayStation Network")?;
        let auth = auth_from_tokens(tokens, None);
        self.save_auth_and_update(auth).await?;
        self.bus.emit(Event::AccountChanged(Runner::Psn));
        self.user().context("the login was not kept")
    }

    async fn logout(&self) -> Result<()> {
        let layout = self.layout.clone();
        Self::blocking(move || {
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
            state.titles.clear();
            state.recompose();
        }
        self.bus.emit(Event::AccountChanged(Runner::Psn));
        self.bus.emit(Event::LibraryChanged(Runner::Psn));
        Ok(())
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        if !self.enabled() || self.state.read().auth.is_none() {
            return Ok(());
        }
        if irori_core::net::working_offline() {
            return Ok(());
        }
        let client = self.client()?;
        let token = self.ensure_access_token(&client, false).await?;
        let titles = match client.all_titles(&token).await {
            Ok(titles) => titles,
            Err(PsnError::Unauthorized(_)) => {
                let fresh = self.ensure_access_token(&client, true).await?;
                client
                    .all_titles(&fresh)
                    .await
                    .map_err(map_psn_error)
                    .context("Could not refresh your PlayStation Network library")?
            }
            Err(e) => {
                return Err(map_psn_error(e))
                    .context("Could not refresh your PlayStation Network library");
            }
        };
        let cache = LibraryCache { titles };
        let layout = self.layout.clone();
        let saved = cache.clone();
        Self::blocking(move || records::save_library(&layout, &saved)).await??;
        {
            let mut state = self.state.write();
            state.titles = titles_by_id(cache.titles);
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::Psn));
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        if !self.enabled() {
            return Vec::new();
        }
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        if !self.enabled() {
            return None;
        }
        self.state.read().by_app.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let _game = self
            .game(app_name)
            .with_context(|| format!("{app_name} is not in your PlayStation Network library"))?;
        Ok(ExtraInfo::default())
    }

    async fn install_info(
        &self,
        _app_name: &str,
        _platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!(READ_ONLY)
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(
        &self,
        _app_name: &str,
        _request: &InstallRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        bail!(READ_ONLY)
    }

    async fn update(
        &self,
        _app_name: &str,
        _request: &UpdateRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        bail!(READ_ONLY)
    }

    async fn repair(&self, _app_name: &str, _ctx: OpContext) -> Result<Outcome> {
        bail!(READ_ONLY)
    }

    async fn uninstall(&self, _app_name: &str, _args: RemoveArgs) -> Result<()> {
        bail!(READ_ONLY)
    }

    async fn import(
        &self,
        _app_name: &str,
        _path: &Path,
        _platform: InstallPlatform,
    ) -> Result<()> {
        bail!(READ_ONLY)
    }

    async fn set_install_path(&self, _app_name: &str, _path: &Path) -> Result<()> {
        bail!(READ_ONLY)
    }

    async fn launch(
        &self,
        _app_name: &str,
        _request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        bail!(READ_ONLY)
    }

    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        if !self.enabled() {
            return Ok(HashMap::new());
        }
        let state = self.state.read();
        let mut out = HashMap::new();
        for (id, title) in &state.titles {
            if let Some(mins) = title.play_duration_minutes()
                && mins > 0
            {
                out.insert(id.clone(), mins);
            }
        }
        Ok(out)
    }

    async fn remote_last_played(&self) -> Result<HashMap<String, String>> {
        if !self.enabled() {
            return Ok(HashMap::new());
        }
        let state = self.state.read();
        let mut out = HashMap::new();
        for (id, title) in &state.titles {
            if let Some(last) = title
                .last_played_date_time
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.insert(id.clone(), last.to_string());
            }
        }
        Ok(out)
    }

    fn remote_play_count(&self, app_name: &str) -> Option<u32> {
        if !self.enabled() {
            return None;
        }
        self.state
            .read()
            .titles
            .get(app_name)
            .and_then(|t| t.play_count)
            .filter(|&c| c > 0)
    }
}
