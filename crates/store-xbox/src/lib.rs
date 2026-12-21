//! The Xbox store (`Runner::Xbox`, opt-in through `iroriXbox`): Microsoft
//! Store and PC Game Pass games, played on Linux through Proton with
//! `xgameruntime.dll` (the Nexus Runtime from the Wine manager). Everything
//! else is Irori's own, ported from Xodus and Nexus Launcher:
//!
//! * Accounts: Microsoft's own sign-in page in the sign-in window's
//!   CloudExperienceHost mode ([`irori_core::LoginFlow::MicrosoftAccount`]);
//!   the page's `DAProperty` becomes Passport tokens through RST2 with a
//!   registered device. The Store account (`main`) owns games and licences;
//!   a separate Xbox player account (`player`) may sign in for play and
//!   social. Credentials: `credentials.json` through `irori_secrets`.
//! * Library: the Store account's entitlements, held by purchase or through
//!   a Game Pass plan, described by the display catalog ([`library`]).
//! * Install, update, repair: the package's MSIXVC file streamed into the
//!   game folder with its content key from the licence ([`install`]).
//! * Launch: the licence (or a stored offline one), the encrypted programs
//!   decrypted into a private launch view ([`launch_view`]), the account
//!   service the runtime talks to ([`service`]), then Proton.

// `clippy::chunks_exact_to_as_chunks` was introduced after Rust 1.95.
#![allow(
    unknown_lints,
    reason = "lint compatibility across Rust and Clippy versions"
)]
// The streaming installer ported from Xodus walks fixed-size pages with
// `chunks_exact`; `as_chunks` would change every loop for no behaviour change.
#![allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "lint compatibility across Rust and Clippy versions"
)]
// Microsoft Store games play on Linux only: Windows has the Xbox app and
// macOS no runtime for them. Elsewhere this crate is empty, so the Unix
// file identity checks and socket service never need a port.
#![cfg(target_os = "linux")]

pub mod config;
pub mod credentials;
pub mod install;
mod launch;
#[cfg(unix)]
pub mod launch_view;
pub mod library;
pub mod locale;
pub mod packages;
pub mod records;
#[cfg(unix)]
pub mod registration;
#[cfg(unix)]
pub mod service;
mod store_impl;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    Event, EventBus, GameInfo, InstallPlatform, InstallRequest, LoginApproval, OpContext, Outcome,
    Paths, Runner, SessionExpired, SettingsFn, UserInfo, XboxProblem, XboxUnavailable,
};
use irori_msstore_api::http::StoreApi;
use irori_msstore_api::models::live::{DAProperty, ExchangeUserTokenOutcome};
use irori_msstore_api::models::secrets::{LegacyToken, Token, User};
use irori_msstore_api::models::soap;
use irori_msstore_api::tokens::{AccountRole, TokenManager};
use parking_lot::{Mutex, RwLock};

#[cfg(test)]
use launch::{account_hash, newer};
use launch::{region_of, title_id_in};
use library::{Access, Entry};
use records::{InstalledRecord, Layout, LibraryCache};

const TURNED_OFF: &str = "The Xbox store is turned off in the settings";
/// The Xbox app's Microsoft account client, as Xodus signs in with it.
const CLIENT_ID: &str = "000000004424da1f";
const USER_AUTH_SCOPE: &str = "scope=service::user.auth.xboxlive.com::MBI_SSL&api-version=2.0";
/// The slot of the separate Xbox player account.
pub const PLAYER_ACCOUNT: &str = "player";
const PLAYFAB_RELYING_PARTY: &str = "http://playfab.xboxlive.com/";
/// Microsoft's page for unlinking devices (licensing code 501).
pub const DEVICES_URL: &str = "https://account.microsoft.com/devices/content";

/// Microsoft's sign-in page, as Windows opens it in CloudExperienceHost.
pub fn login_url() -> String {
    login_url_for_locale("en-US")
}

/// Microsoft's sign-in page localized to `locale` (BCP-47, falling back to `en-US`).
pub fn login_url_for_locale(locale: &str) -> String {
    let mkt = irori_msstore_api::ops::achievements::parse_locale(locale);
    format!(
        "https://login.live.com/ppsecure/InlineLogin.srf?id=80604&scid=3&mkt={mkt}&Platform=Windows10&clientid={CLIENT_ID}&hosted=1"
    )
}

/// Heroic has no Xbox store, so there is nothing to import.
pub fn import_from_heroic(_heroic_config_dir: &Path) -> Result<()> {
    Ok(())
}

/// The account has no licence for the game (any more).
#[derive(Debug, Clone, thiserror::Error)]
#[error("{message}")]
pub struct NotEntitled {
    pub message: String,
}

impl NotEntitled {
    /// This error behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&NotEntitled> {
        error.chain().find_map(|e| e.downcast_ref::<NotEntitled>())
    }
}

fn unavailable(problem: XboxProblem) -> anyhow::Error {
    anyhow::Error::new(XboxUnavailable::new(problem))
}

/// A Microsoft sign-in waiting for its approval page.
struct PendingLogin {
    role: AccountRole,
    attempt: irori_msstore_api::tokens::LoginAttempt,
    device: LegacyToken,
}

#[derive(Default)]
struct State {
    /// Catalog `XboxTitleId` per product ID, avoiding keeping full `Product` trees in RAM.
    title_ids: HashMap<String, u32>,
    installed: BTreeMap<String, InstalledRecord>,
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
    /// Who signed in, read from the credentials at start and after changes.
    store_user: Option<User>,
    player_user: Option<User>,
    expired: bool,
}

impl State {
    fn recompose_from(&mut self, cache: &LibraryCache) -> bool {
        let mut title_ids = HashMap::with_capacity(cache.entries.len());
        let mut games = Vec::with_capacity(cache.entries.len() + self.installed.len());
        let reuse = |info: GameInfo| {
            self.by_app
                .get(&info.app_name)
                .filter(|p| p.as_ref() == &info)
                .cloned()
                .unwrap_or_else(|| Arc::new(info))
        };
        for (app, entry) in &cache.entries {
            if let Some(tid) = entry
                .product
                .xbox_title_id
                .as_deref()
                .and_then(|s| s.parse().ok())
            {
                title_ids.insert(app.clone(), tid);
            }
            let mut info = library::game_info(entry);
            if let Some(rec) = self.installed.get(app) {
                (info.is_installed, info.install) = (true, Some(rec.to_installed_info()));
            }
            games.push(reuse(info));
        }
        for (app, rec) in &self.installed {
            if !cache.entries.contains_key(app) {
                games.push(reuse(
                    GameInfo {
                        runner: Some(Runner::Xbox),
                        app_name: app.clone(),
                        title: rec.title.clone(),
                        is_installed: true,
                        install: Some(rec.to_installed_info()),
                        installable: true,
                        platforms: vec![InstallPlatform::Windows],
                        ..Default::default()
                    }
                    .finalize(),
                ));
            }
        }
        let changed = self.games.len() != games.len()
            || self
                .games
                .iter()
                .zip(&games)
                .any(|(a, b)| !Arc::ptr_eq(a, b));
        self.title_ids = title_ids;
        if changed {
            self.by_app = games
                .iter()
                .map(|g| (g.app_name.clone(), g.clone()))
                .collect();
            self.games = games;
        }
        changed
    }
}

/// What a running game holds until it exits.
#[cfg(unix)]
struct GameSession {
    _view: launch_view::LaunchView,
    _service: Option<service::Session>,
    _guard: Option<std::fs::File>,
}

/// The Xbox store.
pub struct XboxStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    tokens: TokenManager,
    api: OnceLock<StoreApi>,
    state: RwLock<State>,
    pending: Mutex<Option<PendingLogin>>,
    #[cfg(unix)]
    sessions: Mutex<HashMap<String, GameSession>>,
    files_lock: tokio::sync::Mutex<()>,
}

impl XboxStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_layout(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(Runner::Xbox),
                cache: paths.store_cache_dir(Runner::Xbox),
            },
        )
    }

    /// A store keeping its files in `layout`.
    pub fn with_layout(bus: EventBus, settings: SettingsFn, layout: Layout) -> Arc<Self> {
        let tokens = credentials::token_manager(layout.credentials_file());
        Arc::new(Self {
            bus,
            settings,
            api: OnceLock::new(),
            tokens,
            layout,
            state: RwLock::new(State::default()),
            pending: Mutex::new(None),
            #[cfg(unix)]
            sessions: Mutex::new(HashMap::new()),
            files_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub(crate) fn client(&self) -> reqwest::Client {
        irori_core::http::client_with_timeout(std::time::Duration::from_secs(90))
    }

    fn enabled(&self) -> bool {
        cfg!(target_os = "linux") && (self.settings)().xbox
    }

    /// The Store market: the setting, else the interface language's region,
    /// else `US`.
    pub fn market(&self) -> String {
        let app = (self.settings)();
        let chosen = app.xbox_market.trim().to_ascii_uppercase();
        if chosen.len() == 2 && chosen.bytes().all(|b| b.is_ascii_uppercase()) {
            return chosen;
        }
        [app.ui_language.clone()]
            .into_iter()
            .chain(
                ["LC_ALL", "LC_MESSAGES", "LANG"]
                    .into_iter()
                    .filter_map(|k| std::env::var(k).ok()),
            )
            .find_map(|locale| region_of(&locale))
            .unwrap_or_else(|| "US".to_string())
    }

    /// Whether the Store account is signed in and its store turned on.
    pub fn signed_in(&self) -> bool {
        self.enabled() && self.state.read().store_user.is_some()
    }

    /// The display catalog and Store browsing, for the Store screen.
    pub fn api(&self) -> &StoreApi {
        self.api.get_or_init(|| StoreApi::new(self.client()))
    }

    /// The account token store (the account service and social use it).
    pub fn tokens(&self) -> &TokenManager {
        &self.tokens
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        irori_core::store_helpers::blocking(f).await
    }

    fn read_users(&self) {
        let store = self.tokens.get_license_user().ok();
        let player = self.tokens.get_player_user().ok().flatten();
        let mut state = self.state.write();
        state.store_user = store;
        state.player_user =
            player.filter(|p| state.store_user.as_ref().is_none_or(|s| s.puid != p.puid));
    }

    fn require_record(&self, app: &str) -> Result<InstalledRecord> {
        self.state
            .read()
            .installed
            .get(app)
            .cloned()
            .with_context(|| format!("{app} is not installed"))
    }

    async fn update_installed(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, InstalledRecord>),
    ) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        change(&mut installed);
        let layout = self.layout.clone();
        let (installed, library) = Self::blocking(
            move || -> Result<(BTreeMap<String, InstalledRecord>, LibraryCache)> {
                records::save_installed(&layout, &installed)?;
                let library = records::load_library(&layout);
                Ok((installed, library))
            },
        )
        .await??;
        {
            let mut state = self.state.write();
            state.installed = installed;
            state.recompose_from(&library);
        }
        self.bus.emit(Event::LibraryChanged(Runner::Xbox));
        Ok(())
    }

    /// Register this device with Microsoft, or renew its sign-in.
    async fn ensure_device(&self) -> Result<()> {
        irori_msstore_api::tokens::device::ensure_device_credentials(&self.client(), &self.tokens)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
            .context("Could not register this device with Microsoft")
    }

    /// Exchange the page's tokens for the account's, as Xodus' login does.
    async fn exchange(
        &self,
        prop: &DAProperty,
        device: LegacyToken,
        finish: bool,
    ) -> Result<ExchangeUserTokenOutcome> {
        let user_token = LegacyToken {
            key_name: None,
            token: prop.da_token.clone(),
            binary_secret: None,
            tpm_key: None,
            lifetime: soap::Timestamp {
                id: None,
                created: prop.da_start_time.clone(),
                expires: prop.da_expires.clone(),
            },
        };
        let mut scopes = vec![(
            USER_AUTH_SCOPE.to_string(),
            Some(soap::PolicyReference::token_broker()),
        )];
        if finish {
            scopes.push(("http://Passport.NET/tb".to_string(), None));
        }
        irori_msstore_api::api::live::exchange_user_token(
            &self.client(),
            user_token,
            prop.username.clone(),
            device,
            Some(prop.sts_inline_flow_token.clone()),
            None,
            CLIENT_ID.to_string(),
            &scopes,
        )
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))
        .context("Microsoft did not accept the sign-in")
    }

    /// Sign in the account of `role` with what the sign-in window captured.
    async fn sign_in(&self, role: AccountRole, input: &str) -> Result<UserInfo> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let prop = parse_da_property(input)?;
        let pending = self.pending.lock().take().filter(|p| p.role == role);
        let (attempt, device, finish) = match pending {
            Some(p) => (p.attempt, p.device, true),
            None => {
                self.ensure_device().await?;
                let (attempt, device) = self
                    .tokens
                    .begin_role_login(role)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let Token::Legacy(device) = device else {
                    bail!("The device sign-in is not usable. Try again.");
                };
                (attempt, device, false)
            }
        };
        match self.exchange(&prop, device.clone(), finish).await? {
            ExchangeUserTokenOutcome::Fault(pp) => {
                let url = pp
                    .and_then(|pp| pp.inline_auth_url)
                    .filter(|u| !finish && !u.is_empty());
                let Some(url) = url else {
                    bail!("Microsoft refused the sign-in. Try again.");
                };
                *self.pending.lock() = Some(PendingLogin {
                    role,
                    attempt,
                    device,
                });
                Err(LoginApproval::new(url).into())
            }
            ExchangeUserTokenOutcome::Issued(body) => {
                let issued = match body {
                    soap::BodyContent::RequestSecurityTokenResponseCollection(c) => {
                        c.security_tokens
                    }
                    soap::BodyContent::RequestSecurityTokenResponse(t) => vec![*t],
                    _ => bail!("Microsoft returned an unsupported sign-in response"),
                };
                let mut tokens = HashMap::new();
                for token in issued {
                    let address = token.applies_to.endpoint_reference.address.clone();
                    let token = Token::try_from(token).map_err(|e| anyhow::anyhow!("{e}"))?;
                    let address = match &token {
                        Token::Legacy(legacy) => legacy.key_name.clone().unwrap_or(address),
                        _ => address,
                    };
                    tokens.insert(address, token);
                }
                if tokens.is_empty() {
                    bail!("Microsoft returned no tokens");
                }
                let user = User {
                    puid: prop.puid.clone(),
                    username: prop.username.clone(),
                };
                let tokens_store = self.tokens.clone();
                Self::blocking(move || tokens_store.complete_role_login(&attempt, user, tokens))
                    .await?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                self.read_users();
                self.state.write().expired = false;
                self.bus.emit(Event::AccountChanged(Runner::Xbox));
                Ok(UserInfo {
                    account_id: prop.puid,
                    display_name: prop.username,
                })
            }
        }
    }

    /// Entitlements, resolved and described.
    async fn fetch_library(&self, market: &str) -> Result<BTreeMap<String, Entry>> {
        self.ensure_device().await?;
        let answer = irori_msstore_api::ops::library::entitlements(&self.tokens, market)
            .await
            .map_err(|stage| session_error(stage, "Could not load the Microsoft Store library"))?;
        let now = irori_core::util::unix_now() as i64;
        let mut access = library::resolve(&answer, now);
        // With PC Game Pass (or Ultimate) every PC Game Pass game can be
        // played, not only those the account has claimed.
        let store_user = self.state.read().store_user.clone();
        if let Some(user) = store_user {
            let membership =
                irori_msstore_api::ops::subscription::lookup(&self.tokens, &user.username).await;
            if library::has_pc_game_pass(&membership) {
                match self
                    .api()
                    .game_pass(irori_msstore_api::catalog::GamePassList::AllPc, market)
                    .await
                {
                    Ok(ids) => {
                        for id in ids {
                            access.entry(id).or_insert(Access::GamePass);
                        }
                    }
                    Err(e) => tracing::warn!("PC Game Pass catalog unavailable: {e}"),
                }
            }
        }
        let ids: Vec<String> = access.keys().cloned().collect();
        let mut products = Vec::new();
        let mut succeeded_chunks = 0usize;
        let mut first_error = None;
        for chunk in ids.chunks(400) {
            match self.api().products(chunk, market).await {
                Ok(batch) => {
                    succeeded_chunks += 1;
                    products.extend(batch);
                }
                Err(e) => {
                    tracing::warn!(
                        "Microsoft Store catalog batch failed ({} ids): {e:#}",
                        chunk.len()
                    );
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        if !ids.is_empty()
            && succeeded_chunks == 0
            && let Some(err) = first_error
        {
            return Err(err).context("Could not read the Microsoft Store catalog");
        }
        Ok(products
            .into_iter()
            .filter(library::is_listed)
            .filter_map(|product| {
                let access = *access.get(&product.product_id)?;
                Some((product.product_id.clone(), Entry { product, access }))
            })
            .collect())
    }

    /// The Xbox title of a game: its package's, else the catalog's.
    fn title_id(&self, app: &str) -> Option<u32> {
        title_id_in(&self.state.read(), app)
    }

    /// The content ID to install for a product: the PC base game when the
    /// choice is clear, `selected` when the user picked one.
    pub async fn package_plan(
        &self,
        product_id: &str,
    ) -> Result<irori_msstore_api::ops::package_plan::Plan> {
        irori_msstore_api::ops::package_plan::resolve(&self.client(), product_id, &self.market())
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// The download address of a content ID's package.
    async fn package_url(&self, content_id: &str) -> Result<(String, String)> {
        let package = irori_msstore_api::ops::package::get_packages(
            &self.client(),
            &self.tokens,
            content_id.to_string(),
        )
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        let file = package
            .package_files
            .iter()
            .find(|p| p.file_name.ends_with(".msixvc"))
            .context("Microsoft offers no PC package for this game")?;
        let root = file
            .cdn_root_paths
            .first()
            .context("Microsoft returned no package download location")?;
        Ok((format!("{root}{}", file.relative_url), package.version))
    }

    /// The licence of a package and its content key.
    async fn content_key(
        &self,
        content_id: &str,
        offline: bool,
    ) -> Result<([u8; 32], irori_msstore_api::ops::license::Grant)> {
        let grant = irori_msstore_api::ops::license::get_license(
            &self.client(),
            &self.tokens,
            content_id.to_string(),
            self.market(),
            Some(&self.layout.licenses_dir()),
            offline,
        )
        .await
        .map_err(license_error)?;
        let mut keys = grant.license.content_keys.values();
        let (Some(key), None) = (keys.next(), keys.next()) else {
            bail!(
                "Unexpected number of content keys ({})",
                grant.license.content_keys.len()
            );
        };
        let key = key.unpack(&grant.device_key).map_err(|_| {
            anyhow::anyhow!("The content key could not be authenticated. Sign in again and retry.")
        })?;
        Ok((*key, grant))
    }

    /// Install `content_id` into `dir` (or update and repair what is there).
    async fn install_into(
        &self,
        app: &str,
        title: &str,
        content_id: &str,
        dir: PathBuf,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Preparing");
        // The package streams share one limiter; the setting applies to the
        // next bytes read, so a changed limit takes effect on the next install.
        irori_msixvc::bandwidth::set_limit_kib((self.settings)().max_download_speed);
        let (url, version) = self.package_url(content_id).await?;
        let download = irori_msixvc::http_client()?;
        let remote = match install::Remote::open(&download, &url, &dir).await {
            Ok(remote) => remote,
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        };
        let (key, _) = self
            .content_key(&remote.content_id().to_string(), false)
            .await?;
        let size = remote.size();
        (ctx.step)("Downloading");
        // 0 selects adaptive parallelism tuned to pending file count and sizes.
        match Box::pin(remote.install(key, 0, &ctx.progress, &ctx.cancel)).await {
            Ok(()) => {}
            Err(install::InstallError::Cancelled) => return Ok(Outcome::Abort),
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        }
        let config = Self::blocking({
            let dir = dir.clone();
            move || config::GameConfig::read(&dir)
        })
        .await?
        .unwrap_or_default();
        let mut content = self
            .state
            .read()
            .installed
            .get(app)
            .map(|r| r.content.clone())
            .unwrap_or_default();
        if let Ok(plan) = self.package_plan(app).await {
            let discovered = Self::blocking({
                let dir = dir.clone();
                let plan = plan.clone();
                move || packages::discover_dlc_dirs(&dir, &packages::add_ons(&plan))
            })
            .await
            .unwrap_or_default();
            for (dlc_id, dlc_dir) in discovered {
                content.entry(dlc_id).or_insert(dlc_dir);
            }
        }
        let record = InstalledRecord {
            title: title.to_string(),
            install_path: dir.to_string_lossy().into_owned(),
            content_id: content_id.to_string(),
            version: config.version.clone().unwrap_or(version),
            executable: config.executable().unwrap_or_default().to_string(),
            title_id: config.title_id_number(),
            size,
            content,
            ..self
                .state
                .read()
                .installed
                .get(app)
                .cloned()
                .unwrap_or_default()
        };
        self.update_installed(|m| {
            m.insert(app.to_string(), record);
        })
        .await?;
        Ok(Outcome::Done)
    }

    /// Install a `Durable` DLC package into `dir` and attach it to `parent_app`
    /// so `XODUS_CONTENT_ROOTS` mounts it at launch.
    pub(crate) async fn install_dlc_into(
        &self,
        dlc_app: &str,
        parent_app: &str,
        content_id: &str,
        dir: PathBuf,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Preparing");
        irori_msixvc::bandwidth::set_limit_kib((self.settings)().max_download_speed);
        let (url, _) = self.package_url(content_id).await?;
        let download = irori_msixvc::http_client()?;
        let remote = match install::Remote::open(&download, &url, &dir).await {
            Ok(remote) => remote,
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        };
        let (key, _) = self
            .content_key(&remote.content_id().to_string(), false)
            .await?;
        (ctx.step)("Downloading");
        match Box::pin(remote.install(key, 0, &ctx.progress, &ctx.cancel)).await {
            Ok(()) => {}
            Err(install::InstallError::Cancelled) => return Ok(Outcome::Abort),
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        }
        let dlc_path = dir.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(parent) = m.get_mut(parent_app) {
                parent.content.insert(dlc_app.to_string(), dlc_path);
            }
        })
        .await?;
        Ok(Outcome::Done)
    }

    fn install_dir(&self, request: &InstallRequest, title: &str) -> PathBuf {
        irori_core::store_helpers::resolve_install_dir(
            request,
            Runner::Xbox,
            title,
            title,
            &(self.settings)(),
        )
    }

    /// Read or change whether this device is the account's offline PC.
    /// Changing it is limited by Microsoft: confirm with the user first.
    pub async fn offline_pc(&self, set: Option<bool>) -> Result<serde_json::Value> {
        self.ensure_device().await?;
        irori_msstore_api::ops::offline_pc::designation(
            &self.client(),
            &self.tokens,
            set,
            Some(&self.layout.licenses_dir()),
        )
        .await
        .map_err(|e| {
            if e.status == 401 || e.status == 403 {
                anyhow::Error::new(e).context(SessionExpired::new(Runner::Xbox, "offline PC"))
            } else {
                anyhow::Error::new(e)
            }
        })
    }

    /// The player's (or the Store account's) Xbox profile with Game Pass
    /// membership: schema 1 of `ops::profile::profile_with_membership`.
    pub async fn profile(&self) -> Result<serde_json::Value> {
        let license = self.state.read().player_user.is_none();
        Box::pin(irori_msstore_api::ops::profile::profile_with_membership(
            &self.tokens,
            license,
        ))
        .await
        .map_err(|stage| session_error(stage, "Could not read the Xbox profile"))
    }

    /// An XSTS `Authorization` value for `relying_party`, of the player
    /// account when one is signed in, else the Store account.
    pub async fn xsts(&self, relying_party: &str) -> Result<String> {
        self.ensure_device().await?;
        let Token::Legacy(device) = self
            .tokens
            .get_device_sts_token()
            .map_err(|e| anyhow::anyhow!("{e}"))?
        else {
            bail!("The device sign-in is not usable");
        };
        let snapshot = self
            .tokens
            .user_token_snapshot_role(AccountRole::Xbox)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let Token::Legacy(user) = snapshot.token() else {
            bail!("Sign in to Xbox first");
        };
        let xsts = irori_msstore_api::api::xbox::run(&self.client(), device, user, relying_party)
            .await
            .map_err(|e| match e {
                irori_msstore_api::api::xbox::SessionError::Refused => {
                    anyhow::Error::new(SessionExpired::new(Runner::Xbox, "Xbox sign-in refused"))
                }
                other => anyhow::anyhow!("{other}"),
            })?;
        irori_msstore_api::api::xbox::get_xsts_auth_header(xsts).map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Whether a Wine build can play Microsoft Store games.
    pub fn runtime_of(
        wine: &irori_core::WineInstallation,
    ) -> Option<irori_runtime::xbox::XboxRuntime> {
        irori_runtime::xbox::XboxRuntime::inspect(wine)
    }
}

/// The page's `DAProperty`, from the JSON the sign-in window printed (or
/// the bare object).
fn parse_da_property(input: &str) -> Result<DAProperty> {
    let value: serde_json::Value = irori_core::json_store::from_str(input.trim())
        .context("The sign-in window returned something unexpected. Try again.")?;
    let value = match value.get("text").and_then(|t| t.as_str()) {
        Some(text) => irori_core::json_store::from_str(text)
            .context("The sign-in window returned something unexpected. Try again.")?,
        None => value,
    };
    let prop: DAProperty =
        serde_json::from_value(value).context("The sign-in did not finish. Try again.")?;
    if prop.da_token.is_empty() || prop.username.is_empty() || prop.puid.is_empty() {
        bail!("The sign-in did not finish. Try again.");
    }
    Ok(prop)
}

/// A refused account stage becomes [`SessionExpired`].
fn session_error(stage: &'static str, what: &str) -> anyhow::Error {
    let refused = stage.contains("http") || stage.contains("refused") || stage == "stored-account";
    let error = anyhow::anyhow!("{what} ({stage})");
    if refused {
        error.context(SessionExpired::new(Runner::Xbox, stage))
    } else {
        error
    }
}

/// Licensing failures that the UI explains get their types.
fn license_error(message: String) -> anyhow::Error {
    if message.contains("501") || message.to_ascii_lowercase().contains("device limit") {
        unavailable(XboxProblem::DeviceLimit)
    } else if message.contains("not entitled") || message.contains("refused") {
        anyhow::Error::new(NotEntitled { message })
    } else {
        anyhow::anyhow!(message)
    }
}

#[cfg(test)]
mod tests;
