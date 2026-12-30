// SPDX-License-Identifier: GPL-3.0-or-later
//! Thin [`irori_core::Store<irori_settings_schema::GameSettings>`] trait facade for [`BattleNetStore`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use irori_battlenet_api::account::LOGIN_AUTHORIZE_URL;
use irori_battlenet_api::compat;
use irori_battlenet_api::game_token::SERVICES_SIGN_IN_URL;
#[cfg(test)]
use irori_core::SessionExpired;
use irori_core::{
    DetectOptions, ExecutableCandidate, ExtraInfo, GameInfo, HostPlatform, InstallInfo,
    InstallInfoQuery, InstallPlatform, InstallRequest, LaunchOption, LaunchPlan, LoginFlow,
    Outcome, RemoveArgs, Runner,
};
use irori_core::{Store, UpdateRequest, UserInfo};
use irori_core_io::store_helpers;
use irori_settings_schema::{GameSettings, LaunchRequest, OpContext};

use crate::{BattleNetStore, autologin, catalog, credentials, launch, records};

/// Capture regex matching `irori-sign-in --battlenet-account` JSON output.
const LOGIN_CAPTURE: &str = r#"(?s)(\{\s*"cookies"\s*:\s*\[.*\]\s*\})"#;

/// Capture regex matching `irori-sign-in --battlenet-services` JSON output,
/// cookie-only JSON, or a Battle.net redirect URL containing `ST=...`.
const SERVICES_LOGIN_CAPTURE: &str =
    r#"(?s)(\{\s*"st_token"\s*:.*\}|\{\s*"cookies"\s*:\s*\[.*\]\s*\}|ST=[A-Za-z0-9-]{16,128})"#;

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for BattleNetStore {
    fn runner(&self) -> Runner {
        Runner::BattleNet
    }

    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let services_enabled = self.services_enabled();
        let (auth, catalog_cache, account_cache, installed) = store_helpers::blocking(move || {
            let auth = credentials::load_auth(&layout.auth_file()).and_then(|mut loaded| {
                if !services_enabled && loaded.st_token.take().is_some() {
                    if loaded.cookies.is_empty() {
                        if let Err(err) = credentials::delete_auth(&layout.auth_file()) {
                            tracing::warn!(
                                "removing stale Battle.net services auth failed: {err:#}"
                            );
                        }
                        records::remove_account_cache(&layout);
                        return None;
                    }
                    if let Err(err) = credentials::save_auth(&layout.auth_file(), &loaded) {
                        tracing::warn!("stripping stale Battle.net st_token failed: {err:#}");
                    }
                }
                Some(loaded)
            });
            (
                auth,
                records::load_catalog(&layout),
                records::load_account(&layout),
                records::load_installed(&layout),
            )
        })
        .await?;

        {
            let mut state = self.state.write();
            state.auth = auth;
            state.catalog = catalog_cache;
            state.account = if state.auth.is_some() {
                account_cache
            } else {
                None
            };
            state.installed = installed;
            state.recompose();
        }
        self.spawn_settings_watcher();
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

    fn auto_login_authorized(&self) -> bool {
        self.services_enabled()
            && self
                .state
                .read()
                .auth
                .as_ref()
                .is_some_and(|auth| auth.parsed_st_token().is_some())
    }

    fn login_flow(&self) -> LoginFlow {
        if self.services_enabled() {
            LoginFlow::Browser {
                url: SERVICES_SIGN_IN_URL.to_string(),
                capture: SERVICES_LOGIN_CAPTURE.to_string(),
                instructions: "Sign in to Battle.net in the sign-in window to authorize auto-login. If using an external browser, copy the redirect URL containing ST=... or the sign-in JSON and paste it here.".to_string(),
            }
        } else {
            LoginFlow::Browser {
                url: LOGIN_AUTHORIZE_URL.to_string(),
                capture: LOGIN_CAPTURE.to_string(),
                instructions: "Sign in to Battle.net in the sign-in window. If using an external browser, copy your account.battle.net cookies JSON or Cookie header and paste it here.".to_string(),
            }
        }
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        self.login_account(input).await
    }

    async fn logout(&self) -> Result<()> {
        self.logout_account().await
    }

    async fn set_active(&self, active: bool) -> Result<()> {
        if !active || !self.services_enabled() {
            self.clear_st_token().await?;
        }
        Ok(())
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        self.refresh_library().await
    }

    async fn rescan_local(&self) -> Result<bool> {
        self.rescan_local_installs().await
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
        let key = app_name.to_ascii_lowercase();
        let state = self.state.read();
        state
            .by_app
            .get(&key)
            .or_else(|| state.by_app.get(app_name))
            .cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let key = app_name.to_ascii_lowercase();
        let state = self.state.read();
        Ok(catalog::build_extra_info(&state, &key))
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        self.query_install_info(app_name, platform, query).await
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        self.check_updatable_games().await
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        self.install_product(app_name, request, ctx).await
    }

    async fn update(
        &self,
        app_name: &str,
        request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        self.update_or_repair_product(app_name, Some(request), false, ctx)
            .await
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        self.update_or_repair_product(app_name, None, true, ctx)
            .await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let code = app_name.to_ascii_lowercase();
        let Some(rec) = self.record(&code) else {
            return Ok(());
        };
        if args.delete_files {
            let other_records: Vec<records::InstalledRecord> = self
                .state
                .read()
                .installed
                .iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case(&code))
                .map(|(_, v)| v.clone())
                .collect();
            let app_settings = (self.settings)();
            if let Some(target) = uninstall_delete_target(&rec, &other_records) {
                store_helpers::remove_dir_protected_async(target, app_settings).await?;
            } else {
                tracing::info!(
                    "preserving shared Battle.net install directory {} while removing {code}",
                    rec.install_path
                );
            }
        }
        self.update_installed(|m| {
            m.remove(&code);
            m.remove(app_name);
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        self.import_product(app_name, path, platform).await
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        let code = app_name.to_ascii_lowercase();
        self.require_record(&code)?;
        let new_path = path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(&code) {
                r.install_path = new_path;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        let code = app_name.to_ascii_lowercase();
        self.require_record(&code)?;
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(&code) {
                r.pinned_version = pinned;
            }
        })
        .await
    }

    fn supports_executable_picker(&self) -> bool {
        true
    }

    async fn executable_candidates(&self, app_name: &str) -> Result<Vec<ExecutableCandidate>> {
        let rec = self.require_record(app_name)?;
        let dir = PathBuf::from(&rec.install_path);
        let platform = rec.platform;
        let title = rec.title.clone();
        store_helpers::blocking(move || {
            irori_core_io::exe_detect::detect(
                &dir,
                &DetectOptions::for_platform(platform).with_title(&title),
            )
            .candidates
        })
        .await
    }

    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        self.set_product_executable(app_name, executable).await
    }

    async fn launch_options(&self, app_name: &str) -> Result<Vec<LaunchOption>> {
        if !self.enabled() {
            return Ok(Vec::new());
        }
        let state = self.state.read();
        if state.auth.is_none() {
            return Ok(Vec::new());
        }
        let Some(account) = &state.account else {
            return Ok(Vec::new());
        };
        Ok(autologin::wow_launch_options(&account.library, app_name))
    }

    async fn delegates_launch(
        &self,
        app_name: &str,
        settings: &GameSettings,
        offline: bool,
    ) -> bool {
        let code = app_name.to_ascii_lowercase();
        if self.services_enabled()
            && !offline
            && self.has_st_token()
            && self
                .record(&code)
                .is_none_or(|r| r.platform == InstallPlatform::Windows)
        {
            return false;
        }
        let client_available = self
            .find_client_for(&code, Some(settings.clone()))
            .await
            .ok()
            .flatten()
            .is_some();
        launch::should_delegate_launch(self.host(), &code, settings, offline, client_available)
    }

    async fn can_delegate_launch(&self, app_name: &str) -> bool {
        let code = app_name.to_ascii_lowercase();
        if self.host() == HostPlatform::Linux && compat::is_linux_blocked(&code) {
            return false;
        }
        self.find_client_for(&code, None)
            .await
            .ok()
            .flatten()
            .is_some()
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        _ctx: OpContext,
    ) -> Result<LaunchPlan> {
        self.launch_game(app_name, request).await
    }
}

/// Determine which directory (if any) is safe to delete when uninstalling `rec`.
///
/// If another installed Battle.net record shares the same root folder (e.g.
/// multiple WoW flavors sharing `World of Warcraft/`) or overlaps via an
/// ancestor/descendant path, never delete the shared root; only delete a
/// flavor's own distinct `_<flavor>_` subfolder when no other installed record
/// uses that subfolder.
pub(crate) fn uninstall_delete_target(
    rec: &records::InstalledRecord,
    others: &[records::InstalledRecord],
) -> Option<PathBuf> {
    let target = PathBuf::from(&rec.install_path);
    let target_canon = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
    let shared_with: Vec<&records::InstalledRecord> = others
        .iter()
        .filter(|other| {
            let other_path = PathBuf::from(&other.install_path);
            let other_canon = std::fs::canonicalize(&other_path).unwrap_or(other_path);
            target_canon == other_canon
                || target_canon.starts_with(&other_canon)
                || other_canon.starts_with(&target_canon)
        })
        .collect();
    if shared_with.is_empty() {
        return Some(target);
    }

    let own_sub = flavor_subfolder_of(&rec.executable)?;
    let same_sub_used = shared_with.iter().any(|other| {
        flavor_subfolder_of(&other.executable).is_some_and(|sub| sub.eq_ignore_ascii_case(&own_sub))
    });
    if same_sub_used {
        return None;
    }
    let sub_dir = target.join(own_sub);
    sub_dir.is_dir().then_some(sub_dir)
}

fn flavor_subfolder_of(executable: &str) -> Option<String> {
    let rel = executable.replace('\\', "/");
    let mut parts = rel.split('/').filter(|p| !p.is_empty() && *p != ".");
    let first = parts.next()?;
    // Must have at least one component beneath the subfolder (not a top-level file).
    parts.next()?;
    (first.len() >= 3 && first.starts_with('_') && first.ends_with('_')).then(|| first.to_owned())
}

/// Expose `SessionExpired` check helper for tests.
#[cfg(test)]
pub(crate) fn is_session_expired(err: &anyhow::Error) -> bool {
    SessionExpired::of(err).is_some()
}
