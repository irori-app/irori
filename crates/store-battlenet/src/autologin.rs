// SPDX-License-Identifier: GPL-3.0-or-later
//! Helper staging and one-shot `0600` request file creation for
//! `irori-bnet-gamelogin.exe`.
//!
//! Used exclusively when opt-in Battle.net login services
//! (`iroriBattlenetServices`) is enabled and a valid `ST` token is present.
//! Stages `irori-bnet-gamelogin.exe` into `<data_dir>/battlenet/launch/` via
//! atomic temp+rename so `umu` / Wine containers under `$HOME` can access it,
//! and writes `login-<product>.json` with owner-only `0600` permissions on
//! Unix. `irori-bnet-gamelogin.exe` deletes the JSON file immediately upon
//! reading it.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::bgs::{self, GameTokenResult};
use irori_battlenet_api::compat;
use irori_battlenet_api::game_token::GameToken;
use irori_core::{
    Event, EventBus, HostPlatform, InstallPlatform, LaunchPlan, LoginApproval, Runner,
    SessionExpired, paths,
};
use irori_core_io::store_helpers;
use irori_settings_schema::LaunchRequest;
use parking_lot::RwLock;
use tokio::sync::broadcast::error::RecvError;

use crate::bgs_gate::BgsGate;
use crate::catalog::State;
use crate::credentials::{self, AuthRecord};
use crate::records::{self, Layout};
#[cfg(test)]
pub(crate) use crate::wow_licenses::{
    GAME_ACCOUNT_OPTION_PREFIX, extract_game_account_option, is_wow_product, resolve_game_account,
};
pub(crate) use crate::wow_licenses::{
    extract_game_account_selection, is_game_account_option, resolve_account_and_region,
    wow_launch_options,
};
use crate::{BattleNetStore, install, launch};
#[cfg(test)]
use irori_battlenet_api::account::{AccountLibrary, GameAccount};
#[cfg(test)]
use irori_core::LaunchOption;

/// File name of the Windows DPAPI / Registry auto-login helper.
pub(crate) const GAMELOGIN_HELPER: &str = "irori-bnet-gamelogin.exe";

/// Environment variable naming `irori-bnet-gamelogin.exe` explicitly.
pub(crate) const GAMELOGIN_HELPER_ENV: &str = "IRORI_BNET_GAMELOGIN";

/// Program key under `Launch Options` that holds regional login server hosts.
const BNA_APP_KEY: &str = "BNA";

/// Regions advertised under `Launch Options\BNA\CONNECTION_STRING_<REGION>`.
const BNA_REGIONS: [&str; 3] = ["US", "EU", "KR"];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Directory under `<data_dir>` where the staged helper and one-shot login
/// request files live (`<data_dir>/battlenet/launch/`).
pub(crate) fn launch_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("battlenet").join("launch")
}

/// Discover `irori-bnet-gamelogin.exe` and stage a copy inside
/// `<data_dir>/battlenet/launch/irori-bnet-gamelogin.exe` via atomic
/// temp+rename so `umu` containers can access it under `$HOME`.
///
/// Discovery order:
/// 1. Explicit `override_path` (offline tests).
/// 2. `IRORI_BNET_GAMELOGIN` environment variable.
/// 3. Beside `std::env::current_exe()` (`<exe_dir>/irori-bnet-gamelogin.exe`).
/// 4. `<exe_dir>/../libexec/irori/irori-bnet-gamelogin.exe`.
/// 5. `<exe_dir>/../Resources/irori-bnet-gamelogin.exe` (macOS `.app` bundle).
/// 6. An already-staged copy at `<data_dir>/battlenet/launch/irori-bnet-gamelogin.exe`.
pub(crate) fn stage_helper(data_dir: &Path, override_path: Option<&Path>) -> Result<PathBuf> {
    let env_candidate = std::env::var_os(GAMELOGIN_HELPER_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let current_exe = std::env::current_exe().ok();
    stage_helper_from(
        data_dir,
        override_path,
        env_candidate.as_deref(),
        current_exe.as_deref(),
    )
}

fn stage_helper_from(
    data_dir: &Path,
    override_path: Option<&Path>,
    env_path: Option<&Path>,
    current_exe: Option<&Path>,
) -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = override_path {
        candidates.push(p.to_path_buf());
    }
    if let Some(p) = env_path {
        candidates.push(p.to_path_buf());
    }
    if let Some(dir) = current_exe.and_then(Path::parent) {
        candidates.push(dir.join(GAMELOGIN_HELPER));
        if let Some(prefix) = dir.parent() {
            candidates.push(prefix.join("libexec/irori").join(GAMELOGIN_HELPER));
            candidates.push(prefix.join("Resources").join(GAMELOGIN_HELPER));
        }
    }

    let dir = launch_dir(data_dir);
    let target = dir.join(GAMELOGIN_HELPER);

    let source_bytes = candidates
        .iter()
        .find_map(|candidate| fs::read(candidate).ok());

    let Some(bytes) = source_bytes else {
        if target.is_file() {
            return Ok(target);
        }
        bail!(
            "Could not find {GAMELOGIN_HELPER} required for Battle.net auto-login. \
             Place it beside the Irori executable or set {GAMELOGIN_HELPER_ENV}."
        );
    };

    if fs::read(&target).ok().as_deref() == Some(bytes.as_slice()) {
        return Ok(target);
    }

    fs::create_dir_all(&dir)
        .with_context(|| format!("creating Battle.net launch directory {}", dir.display()))?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(
        ".{GAMELOGIN_HELPER}.{}.{seq}.tmp",
        std::process::id()
    ));
    if let Err(err) = fs::write(&temp, &bytes) {
        store_helpers::remove_file_quietly(&temp);
        return Err(err).with_context(|| format!("staging {}", target.display()));
    }
    if let Err(err) = fs::rename(&temp, &target) {
        store_helpers::remove_file_quietly(&temp);
        return Err(err).with_context(|| format!("replacing {}", target.display()));
    }
    Ok(target)
}

/// Parameters written into `login-<product>.json` for `irori-bnet-gamelogin.exe`.
#[derive(Clone)]
pub(crate) struct AutoLoginRequest {
    pub(crate) program: String,
    pub(crate) region: String,
    pub(crate) game_account: String,
    pub(crate) locale: String,
    pub(crate) token: GameToken,
    pub(crate) exe: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) uses_wine: bool,
}

impl fmt::Debug for AutoLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutoLoginRequest")
            .field("program", &self.program)
            .field("region", &self.region)
            .field("game_account", &self.game_account)
            .field("locale", &self.locale)
            .field("token", &self.token)
            .field("exe", &self.exe)
            .field("uses_wine", &self.uses_wine)
            .finish_non_exhaustive()
    }
}

/// Format an absolute path for Windows execution: `Z:\...` when running inside
/// Wine/Proton on Unix, or the native Windows path otherwise.
pub(crate) fn format_windows_path(path: &Path, uses_wine: bool) -> String {
    if uses_wine {
        let raw = path.to_string_lossy();
        let normalized = if raw.starts_with('/')
            || raw.starts_with(r"\\?\")
            || matches!(
                raw.as_bytes().get(..3),
                Some([drive, b':', b'\\' | b'/']) if drive.is_ascii_alphabetic()
            ) {
            raw.replace('/', "\\")
        } else {
            let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
            abs.to_string_lossy().replace('/', "\\")
        };
        let without_unc = normalized.strip_prefix(r"\\?\").unwrap_or(&normalized);
        let rooted = match without_unc.as_bytes().get(..3) {
            Some([drive, b':', b'\\']) if drive.is_ascii_alphabetic() => {
                without_unc.get(2..).unwrap_or(without_unc)
            }
            _ => without_unc,
        };
        if rooted.starts_with('\\') {
            format!("Z:{rooted}")
        } else {
            format!("Z:\\{rooted}")
        }
    } else {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        abs.to_string_lossy().into_owned()
    }
}

fn shared_bna_servers() -> serde_json::Value {
    let servers: serde_json::Map<String, serde_json::Value> = BNA_REGIONS
        .iter()
        .map(|region| {
            let host = format!("{}.actual.battle.net", region.to_ascii_lowercase());
            (format!("CONNECTION_STRING_{region}"), host.into())
        })
        .collect();
    serde_json::json!({ BNA_APP_KEY: servers })
}

/// Write `login-<product>.json` inside `<data_dir>/battlenet/launch/` with
/// owner-only `0600` permissions on Unix. Any stale request file left behind by
/// a failed launch is replaced cleanly.
pub(crate) fn write_login_request(
    data_dir: &Path,
    product_code: &str,
    req: &AutoLoginRequest,
) -> Result<PathBuf> {
    let dir = launch_dir(data_dir);
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    fs::create_dir_all(&dir)
        .with_context(|| format!("creating Battle.net launch directory {}", dir.display()))?;

    let path = dir.join(format!("login-{}.json", paths::sanitize(product_code)));
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err)
                .with_context(|| format!("clearing stale login request {}", path.display()));
        }
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
        .to_string();

    let payload = serde_json::json!({
        "key": req.program,
        "values": {
            "REGION": req.region,
            "GAME_ACCOUNT": req.game_account,
            "LOCALE": req.locale,
            "LOCALE_AUDIO": req.locale,
            "LAUNCH_64BIT": "false",
            "CONNECTION_STRING": "",
            "ACCOUNT_TS": now,
        },
        "secrets": {
            "WEB_TOKEN": req.token.secret(),
        },
        "shared": shared_bna_servers(),
        "exe": format_windows_path(&req.exe, req.uses_wine),
        "args": req.args,
    });

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }

    let mut file = opts
        .open(&path)
        .with_context(|| format!("creating Battle.net login request {}", path.display()))?;
    let body = serde_json::to_vec(&payload).context("encoding Battle.net login request")?;
    file.write_all(&body)
        .and_then(|()| file.flush())
        .with_context(|| format!("writing Battle.net login request {}", path.display()))?;

    Ok(path)
}

impl BattleNetStore {
    /// Immediately remove any stored `st_token` from memory and the encrypted
    /// `irori-secrets` keyring file. Preserves web session cookies when present;
    /// deletes `auth.json` when no cookies remain.
    pub(crate) async fn clear_st_token(&self) -> Result<()> {
        self.clear_friends_cache();
        self.bgs_gate.write().clear();
        clear_st_token_inner(
            &self.state,
            &self.bgs_gate,
            &self.auth_generation,
            &self.files_lock,
            &self.layout,
            &self.bus,
        )
        .await
    }

    /// Spawn a single event-driven listener on [`Event::SettingsChanged`] that
    /// immediately clears `st_token` whenever `iroriBattlenetServices` is turned
    /// off and drops cached friends whenever services, friends, or region changes.
    /// Exits cleanly when the store is dropped.
    pub(crate) fn spawn_settings_watcher(&self) {
        if self
            .settings_watcher_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let mut rx = self.bus.subscribe();
        let state = Arc::clone(&self.state);
        let friends_cache = Arc::clone(&self.friends_cache);
        let bgs_gate = Arc::clone(&self.bgs_gate);
        let auth_generation = Arc::clone(&self.auth_generation);
        let files_lock = Arc::clone(&self.files_lock);
        let layout = self.layout.clone();
        let settings = Arc::clone(&self.settings);
        let bus = self.bus.clone();
        let shutdown = self.shutdown.clone();
        let mut last_region = (self.settings)().battlenet_region.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    event = rx.recv() => match event {
                        Ok(Event::SettingsChanged) | Err(RecvError::Lagged(_)) => {
                            let app = (settings)();
                            let region_changed = app.battlenet_region != last_region;
                            if region_changed {
                                last_region = app.battlenet_region.clone();
                            }
                            if region_changed
                                || !app.battlenet
                                || !app.battlenet_services
                                || !app.battlenet_friends
                            {
                                *friends_cache.write() = None;
                            }
                            if !app.battlenet_services
                                && let Err(err) = clear_st_token_inner(
                                    &state,
                                    &bgs_gate,
                                    &auth_generation,
                                    &files_lock,
                                    &layout,
                                    &bus,
                                )
                                .await
                            {
                                tracing::warn!("clearing Battle.net st_token on settings change failed: {err:#}");
                            }
                        }
                        Err(RecvError::Closed) => break,
                        Ok(_) => {}
                    }
                }
            }
        });
    }

    /// Launch `app_name`, using on-demand BGS `GameToken` +
    /// `irori-bnet-gamelogin.exe` when `iroriBattlenetServices` is enabled and
    /// an `ST` token is present for a Windows build, and otherwise delegating
    /// to an official Battle.net client or launching directly.
    pub(crate) async fn launch_game(
        &self,
        app_name: &str,
        request: &LaunchRequest,
    ) -> Result<LaunchPlan> {
        let code = app_name.to_ascii_lowercase();
        let rec = self.require_record(&code)?;
        let app_settings = (self.settings)();
        let host = self.host();

        launch::check_host_and_install(host, &rec)?;

        if irori_battlenet_api::classic::find(&code).is_some() {
            self.ensure_classic_registered(&rec, request, host).await?;
            return launch::build_plan_for_host(host, &rec, request, None, false);
        }

        if !app_settings.battlenet_services {
            if let Err(err) = self.clear_st_token().await {
                tracing::warn!("clearing Battle.net st_token while services off failed: {err:#}");
            }
            let official_client = self
                .find_client_for(&code, Some(request.settings.clone()))
                .await?;
            return launch::build_plan_for_host(
                host,
                &rec,
                request,
                official_client.as_ref(),
                false,
            );
        }

        let st_token = self
            .state
            .read()
            .auth
            .as_ref()
            .and_then(AuthRecord::parsed_st_token);

        if !request.offline
            && rec.platform == InstallPlatform::Windows
            && let Some(st_token) = st_token
        {
            return self
                .launch_with_autologin(host, &rec, request, &app_settings, &st_token)
                .await;
        }

        let official_client = self
            .find_client_for(&code, Some(request.settings.clone()))
            .await?;
        launch::build_plan_for_host(host, &rec, request, official_client.as_ref(), true)
    }

    async fn launch_with_autologin(
        &self,
        host: HostPlatform,
        rec: &crate::records::InstalledRecord,
        request: &LaunchRequest,
        app_settings: &irori_settings_schema::AppSettings,
        st_token: &GameToken,
    ) -> Result<LaunchPlan> {
        let install_dir = Path::new(&rec.install_path);
        let direct = launch::resolve_direct_launch(host, rec, request, install_dir)?;
        if host != HostPlatform::Windows && !direct.uses_wine {
            bail!(
                "Battle.net auto-login for {} requires Wine or Proton on this platform.",
                rec.title
            );
        }

        if let Some(url) = self.bgs_gate.write().active_checkpoint() {
            return Err(anyhow::Error::new(LoginApproval::new(url)));
        }

        let data_dir = self.data_dir.clone();
        let helper_override = self.endpoints.gamelogin_helper_override.clone();
        let helper_exe = match store_helpers::blocking_try(move || {
            stage_helper(&data_dir, helper_override.as_deref())
        })
        .await
        {
            Ok(exe) => exe,
            Err(helper_err) => {
                let official_client = self
                    .find_client_for(&rec.product_code, Some(request.settings.clone()))
                    .await
                    .ok()
                    .flatten();
                if official_client.is_some() && compat::requires_auto_login(&rec.product_code) {
                    tracing::warn!(
                        "Battle.net auto-login helper unavailable ({helper_err:#}); delegating {} to official Battle.net client",
                        rec.title
                    );
                    return launch::build_plan_for_host(
                        host,
                        rec,
                        request,
                        official_client.as_ref(),
                        true,
                    );
                }
                if !compat::requires_auto_login(&rec.product_code) {
                    tracing::warn!(
                        "Battle.net auto-login helper unavailable ({helper_err:#}); launching {} directly for in-game sign-in",
                        rec.title
                    );
                    return launch::build_plan_for_host(host, rec, request, None, true);
                }
                return Err(helper_err);
            }
        };

        let region = self.region();
        let program = compat::bgs_program_code(&rec.product_code);
        let token_res = match &self.endpoints.bgs_ws_url {
            Some(ws_url) => bgs::request_game_token_at(ws_url, st_token, &program).await,
            None => bgs::request_game_token(region, st_token, &program).await,
        };

        let game_token = match token_res {
            Ok(GameTokenResult::Issued { token, .. }) => {
                self.bgs_gate.write().clear();
                token
            }
            Ok(GameTokenResult::Refused) => {
                if let Err(err) = self.clear_st_token().await {
                    tracing::warn!("clearing refused Battle.net st_token failed: {err:#}");
                }
                return Err(anyhow::Error::new(SessionExpired::new(
                    Runner::BattleNet,
                    "Battle.net auto-login token expired or was refused. Sign in again to authorize auto-login.",
                )));
            }
            Ok(GameTokenResult::Checkpoint(url)) => {
                self.bgs_gate.write().record_checkpoint(url.clone());
                return Err(anyhow::Error::new(LoginApproval::new(url)));
            }
            Err(err) => {
                self.bgs_gate.write().record_error();
                return Err(anyhow::Error::new(err).context(format!(
                    "Could not obtain Battle.net auto-login token for {}",
                    rec.title
                )));
            }
        };

        let mut args: Vec<String> = rec
            .sso_arguments
            .iter()
            .filter(|arg| !direct.game_args.contains(arg))
            .cloned()
            .collect();
        args.extend(direct.game_args);
        args.extend(compat::autologin_args(&rec.product_code));
        args.extend(direct.user_args);

        let locale = install::bnet_locale(
            (!rec.locale.is_empty()).then_some(rec.locale.as_str()),
            &app_settings.ui_language,
        );
        let (game_account, login_region) = {
            let state = self.state.read();
            let library = state.account.as_ref().map(|a| &a.library);
            resolve_account_and_region(
                &rec.product_code,
                direct.game_account.as_deref(),
                direct.game_account_region.as_deref(),
                library,
                region,
            )
        };
        let login_req = AutoLoginRequest {
            program,
            region: login_region,
            game_account,
            locale,
            token: game_token,
            exe: direct.exe,
            args,
            uses_wine: direct.uses_wine,
        };
        let data_dir = self.data_dir.clone();
        let product_code = rec.product_code.clone();
        let login_json = store_helpers::blocking_try(move || {
            write_login_request(&data_dir, &product_code, &login_req)
        })
        .await?;

        launch::build_autologin_plan(
            rec,
            request,
            &helper_exe,
            &login_json,
            direct.cwd,
            direct.uses_wine,
        )
    }
}

async fn clear_st_token_inner(
    state: &Arc<RwLock<State>>,
    bgs_gate: &Arc<RwLock<BgsGate>>,
    auth_generation: &Arc<AtomicU64>,
    files_lock: &Arc<tokio::sync::Mutex<()>>,
    layout: &Layout,
    bus: &EventBus,
) -> Result<()> {
    bgs_gate.write().clear();
    if state
        .read()
        .auth
        .as_ref()
        .is_none_or(|a| a.st_token.is_none())
    {
        return Ok(());
    }

    let _guard = files_lock.lock().await;
    let Some(mut auth) = state.read().auth.clone() else {
        return Ok(());
    };
    if auth.st_token.is_none() {
        return Ok(());
    }
    auth.st_token = None;
    auth_generation.fetch_add(1, Ordering::SeqCst);

    if auth.cookies.is_empty() {
        let layout = layout.clone();
        store_helpers::blocking_try(move || {
            credentials::delete_auth(&layout.auth_file())?;
            records::remove_account_cache(&layout);
            Ok(())
        })
        .await?;
        {
            let mut guard = state.write();
            guard.auth = None;
            guard.account = None;
            guard.recompose();
        }
        bus.emit(Event::AccountChanged(Runner::BattleNet));
        bus.emit(Event::LibraryChanged(Runner::BattleNet));
    } else {
        let auth_path = layout.auth_file();
        let saved = auth.clone();
        store_helpers::blocking_try(move || credentials::save_auth(&auth_path, &saved)).await?;
        state.write().auth = Some(auth);
        bus.emit(Event::AccountChanged(Runner::BattleNet));
    }
    Ok(())
}

#[cfg(test)]
#[path = "autologin_unit_tests.rs"]
mod tests;
