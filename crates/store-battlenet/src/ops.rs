// SPDX-License-Identifier: GPL-3.0-or-later
//! Account, library refresh, local adoption, and install-lifecycle operations
//! for [`BattleNetStore`].

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::Error as ApiError;
use irori_battlenet_api::account::SessionCookie;
use irori_battlenet_api::bgs::{self, GameTokenResult};
use irori_battlenet_api::classic;
use irori_battlenet_api::game_token::GameToken;
use irori_battlenet_api::wow;
use irori_battlenet_api::{Region, TargetPlatform};
use irori_core::{
    DetectOptions, Event, ExecutableSource, HostPlatform, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LoginApproval, Outcome, Runner, SessionExpired, UpdateRequest,
    UserInfo,
};
use irori_core_io::store_helpers;
use irori_settings_schema::OpContext;

use crate::credentials::{self, AuthRecord};
use crate::install::{self, PipelineOutcome};
use crate::records::{self, AccountCache, InstalledRecord};
use crate::{BattleNetStore, TURNED_OFF};

impl BattleNetStore {
    pub(crate) async fn login_account(&self, input: &str) -> Result<UserInfo> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let payload = credentials::parse_login_input(input)?;
        let services_on = self.services_enabled();
        let existing = self.state.read().auth.clone();

        if !services_on && payload.cookies.is_empty() {
            bail!(
                "Battle.net auto-login is turned off. Enable it in Stores -> Battle.net \
                 to authorize auto-login, or sign in with your Battle.net web account."
            );
        }

        let incoming_st = if services_on {
            payload.st_token.as_ref().map(|t| t.secret().to_owned())
        } else {
            None
        };
        let merged_cookies = if payload.st_token.is_some() {
            existing.as_ref().map_or_else(
                || payload.cookies.clone(),
                |ex| credentials::merge_cookies(&ex.cookies, payload.cookies.clone()),
            )
        } else {
            payload.cookies.clone()
        };

        let mut auth = self
            .resolve_login_record(merged_cookies, incoming_st, services_on, existing)
            .await?;

        let _guard = self.files_lock.lock().await;
        if !self.services_enabled() {
            auth.st_token = None;
        }
        let account_switched = self
            .state
            .read()
            .auth
            .as_ref()
            .is_some_and(|prev| prev.account_id != auth.account_id);
        let auth_path = self.layout.auth_file();
        let layout_for_cleanup = self.layout.clone();
        let saved = auth.clone();
        store_helpers::blocking_try(move || {
            credentials::save_auth(&auth_path, &saved)?;
            if account_switched {
                records::remove_account_cache(&layout_for_cleanup);
            }
            Ok(())
        })
        .await?;

        let user = UserInfo {
            account_id: auth.account_id.clone(),
            display_name: auth.display_name.clone(),
        };
        {
            let mut state = self.state.write();
            state.auth = Some(auth);
            if account_switched {
                state.account = None;
                state.recompose();
            }
        }
        self.bump_auth_generation();
        self.clear_friends_cache();
        self.bgs_gate.write().clear();
        self.bus.emit(Event::AccountChanged(Runner::BattleNet));
        if account_switched {
            self.bus.emit(Event::LibraryChanged(Runner::BattleNet));
        }
        Ok(user)
    }

    async fn resolve_login_record(
        &self,
        mut merged_cookies: Vec<SessionCookie>,
        incoming_st: Option<String>,
        services_on: bool,
        existing: Option<AuthRecord>,
    ) -> Result<AuthRecord> {
        let mut session = if merged_cookies.is_empty() {
            None
        } else {
            match self.account_client().check_session(&merged_cookies).await {
                Ok(state) if state.authenticated => Some(state),
                Ok(_) | Err(ApiError::SessionExpired) => None,
                Err(err) if incoming_st.is_some() => {
                    tracing::warn!(
                        "Battle.net web session check unavailable while authorizing auto-login: {err}"
                    );
                    return Ok(self.fallback_services_auth(existing, incoming_st));
                }
                Err(err) => {
                    return Err(anyhow::Error::new(err).context("Could not log in to Battle.net"));
                }
            }
        };

        // When authorizing auto-login (`--battlenet-services`), keep the newly
        // captured `ST` token without opening an extra BGS connection here;
        // `refresh_signed_in_account` renews `account.battle.net` cookies via
        // BGS `"App"` -> SSO automatically on the subsequent library refresh.
        if session.is_none()
            && incoming_st.is_none()
            && !merged_cookies.is_empty()
            && let Ok(fresh) = self
                .account_client()
                .renew_web_session(&merged_cookies)
                .await
        {
            merged_cookies = credentials::merge_cookies(&merged_cookies, fresh);
            if let Ok(state) = self.account_client().check_session(&merged_cookies).await
                && state.authenticated
            {
                session = Some(state);
            }
        }

        let Some(session) = session else {
            if incoming_st.is_some() {
                return Ok(self.fallback_services_auth(existing, incoming_st));
            }
            bail!("Battle.net did not accept this session. Sign in again.");
        };

        let overview = match self.account_client().overview(&merged_cookies).await {
            Ok(ov) => ov,
            Err(ApiError::SessionExpired) => {
                if incoming_st.is_some() {
                    return Ok(self.fallback_services_auth(existing, incoming_st));
                }
                bail!("Battle.net did not accept this session. Sign in again.");
            }
            Err(err) => {
                tracing::warn!("Battle.net account overview unavailable during login: {err}");
                Default::default()
            }
        };

        let account_id = overview
            .account_id
            .or(session.account_id)
            .map(|id| id.to_string())
            .unwrap_or_else(|| "battlenet".to_string());
        let display_name = overview
            .battle_tag
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| format!("Account {account_id}"));
        let region = overview
            .region
            .filter(|r| !r.trim().is_empty())
            .unwrap_or_else(|| self.region().code().to_string());
        let st_token = incoming_st.or_else(|| {
            services_on
                .then_some(existing)
                .flatten()
                .filter(|ex| ex.account_id == account_id)
                .and_then(|ex| ex.st_token)
        });

        Ok(AuthRecord {
            account_id,
            display_name,
            region,
            cookies: merged_cookies,
            st_token,
        })
    }

    pub(crate) async fn renew_web_cookies(
        &self,
        st_token_raw: Option<&str>,
        existing: &[SessionCookie],
    ) -> Result<Option<Vec<SessionCookie>>> {
        if !existing.is_empty()
            && let Ok(fresh) = self.account_client().renew_web_session(existing).await
        {
            return Ok(Some(fresh));
        }

        let Some(raw) = st_token_raw else {
            return Ok(None);
        };
        if !self.services_enabled() {
            return Ok(None);
        }
        let Some(st_token) = GameToken::parse(raw) else {
            return Ok(None);
        };

        if let Some(url) = self.bgs_gate.write().active_checkpoint() {
            return Err(anyhow::Error::new(LoginApproval::new(url)));
        }

        let token_res = match &self.endpoints.bgs_ws_url {
            Some(ws_url) => bgs::request_game_token_at(ws_url, &st_token, "App").await,
            None => bgs::request_game_token(self.region(), &st_token, "App").await,
        };

        match token_res {
            Ok(GameTokenResult::Issued {
                token: web_token, ..
            }) => {
                self.bgs_gate.write().clear();
                match self.account_client().open_site_with_sso(&web_token).await {
                    Ok(fresh) => Ok(Some(fresh)),
                    Err(ApiError::SessionExpired) => Ok(None),
                    Err(err) => Err(anyhow::Error::new(err)),
                }
            }
            Ok(GameTokenResult::Refused) => {
                if let Err(err) = self.clear_st_token().await {
                    tracing::warn!("clearing refused Battle.net st_token failed: {err:#}");
                }
                Err(anyhow::Error::new(SessionExpired::new(
                    Runner::BattleNet,
                    "Battle.net auto-login token expired or was refused. Sign in again.",
                )))
            }
            Ok(GameTokenResult::Checkpoint(url)) => {
                self.bgs_gate.write().record_checkpoint(url.clone());
                Err(anyhow::Error::new(LoginApproval::new(url)))
            }
            Err(err) => {
                self.bgs_gate.write().record_error();
                Err(anyhow::Error::new(err))
            }
        }
    }

    fn fallback_services_auth(
        &self,
        existing: Option<AuthRecord>,
        incoming_st: Option<String>,
    ) -> AuthRecord {
        if let Some(mut prev) = existing {
            prev.st_token = incoming_st;
            return prev;
        }
        AuthRecord {
            account_id: "battlenet".to_string(),
            display_name: "Battle.net Auto-Login".to_string(),
            region: self.region().code().to_string(),
            cookies: Vec::new(),
            st_token: incoming_st,
        }
    }

    pub(crate) async fn logout_account(&self) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        self.bump_auth_generation();
        self.bgs_gate.write().clear();
        let layout = self.layout.clone();
        store_helpers::blocking_try(move || {
            credentials::delete_auth(&layout.auth_file())?;
            records::remove_account_cache(&layout);
            Ok(())
        })
        .await?;

        {
            let mut state = self.state.write();
            state.auth = None;
            state.account = None;
            state.recompose();
        }
        self.clear_friends_cache();
        self.bus.emit(Event::AccountChanged(Runner::BattleNet));
        self.bus.emit(Event::LibraryChanged(Runner::BattleNet));
        Ok(())
    }

    pub(crate) async fn refresh_library(&self) -> Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let app_settings = (self.settings)();
        if !app_settings.battlenet_services
            && let Err(err) = self.clear_st_token().await
        {
            tracing::warn!("clearing Battle.net st_token during refresh failed: {err:#}");
        }
        let locale = install::bnet_locale(None, &app_settings.ui_language);
        let region = self.region();
        let auth_gen = self.current_auth_generation();
        let auth_opt = self.state.read().auth.clone();

        let updated_account = match auth_opt {
            Some(auth) => self.refresh_signed_in_account(auth, auth_gen).await?,
            None => None,
        };

        let catalog_res = self.catalog_client().fetch(&locale).await;
        let fetched_catalog = match catalog_res {
            Ok(fetched) => Some(fetched),
            Err(err) => {
                if updated_account.is_none() && self.state.read().installed.is_empty() {
                    return Err(anyhow::Error::new(err)
                        .context("Could not refresh the Battle.net public catalog"));
                }
                tracing::warn!("Battle.net public catalog refresh failed: {err}");
                None
            }
        };

        let installed_codes: Vec<String> = self
            .state
            .read()
            .installed
            .keys()
            .filter(|code| classic::find(code).is_none())
            .cloned()
            .collect();
        let mut fetched_versions: Vec<(String, String)> = Vec::new();
        if !installed_codes.is_empty() {
            let ribbit = self.ribbit_client();
            for code in installed_codes {
                match ribbit.version(&code).await {
                    Ok(ver) => {
                        fetched_versions.push((code, ver.versions_name));
                    }
                    Err(err) => {
                        tracing::debug!("Ribbit version lookup for {code} skipped: {err}");
                    }
                }
            }
        }

        let _guard = self.files_lock.lock().await;
        let mut catalog_cache = self.state.read().catalog.clone();
        if let Some(fetched) = fetched_catalog {
            catalog_cache.region = region.code().to_string();
            catalog_cache.catalog = fetched;
        }
        for (code, ver) in fetched_versions {
            catalog_cache.versions.insert(code, ver);
        }

        let layout = self.layout.clone();
        let catalog_save = catalog_cache.clone();
        store_helpers::blocking_try(move || records::save_catalog(&layout, &catalog_save)).await?;

        {
            let mut state = self.state.write();
            state.catalog = catalog_cache;
            if let Some(account) = updated_account
                && self.current_auth_generation() == auth_gen
                && state.auth.is_some()
            {
                state.account = Some(account);
            }
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::BattleNet));
        Ok(())
    }

    async fn refresh_signed_in_account(
        &self,
        mut auth: AuthRecord,
        auth_gen: u64,
    ) -> Result<Option<AccountCache>> {
        let mut auth_dirty = false;
        let first_attempt = if auth.cookies.is_empty() {
            Err(ApiError::SessionExpired)
        } else {
            self.account_client().fetch_library(&auth.cookies).await
        };

        let library = match first_attempt {
            Ok(lib) => lib,
            Err(ApiError::SessionExpired) => {
                let st_for_renew = self
                    .services_enabled()
                    .then_some(auth.st_token.as_deref())
                    .flatten();
                match self.renew_web_cookies(st_for_renew, &auth.cookies).await {
                    Ok(Some(fresh)) => {
                        auth.cookies = credentials::merge_cookies(&auth.cookies, fresh);
                        auth_dirty = true;
                        self.account_client()
                            .fetch_library(&auth.cookies)
                            .await
                            .map_err(credentials::map_api_error)
                            .context("Could not refresh the Battle.net account library")?
                    }
                    Ok(None) => {
                        return Err(credentials::map_api_error(ApiError::SessionExpired))
                            .context("Could not refresh the Battle.net account library");
                    }
                    Err(err) => {
                        if SessionExpired::of(&err).is_some() || LoginApproval::of(&err).is_some() {
                            return Err(err);
                        }
                        tracing::warn!("Battle.net web session renewal failed: {err:#}");
                        return Err(credentials::map_api_error(ApiError::SessionExpired))
                            .context("Could not refresh the Battle.net account library");
                    }
                }
            }
            Err(err) => {
                return Err(credentials::map_api_error(err))
                    .context("Could not refresh the Battle.net account library");
            }
        };

        let mut identity_changed = false;
        if let Some(tag) = library
            .overview
            .battle_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && tag != auth.display_name
        {
            auth.display_name = tag.to_string();
            identity_changed = true;
        }
        if let Some(id) = library.overview.account_id {
            let id_str = id.to_string();
            if id_str != auth.account_id {
                auth.account_id = id_str;
                identity_changed = true;
            }
        }

        let cache = AccountCache { library };
        let _guard = self.files_lock.lock().await;
        if self.current_auth_generation() != auth_gen || self.state.read().auth.is_none() {
            return Ok(None);
        }
        if identity_changed || auth_dirty {
            let current_st = self
                .state
                .read()
                .auth
                .as_ref()
                .and_then(|a| a.st_token.clone());
            auth.st_token = if self.services_enabled() {
                current_st
            } else {
                None
            };
            let auth_path = self.layout.auth_file();
            let saved = auth.clone();
            if let Err(err) =
                store_helpers::blocking_try(move || credentials::save_auth(&auth_path, &saved))
                    .await
            {
                tracing::warn!("updating Battle.net account profile failed: {err:#}");
            }
            self.state.write().auth = Some(auth);
            if identity_changed {
                self.bus.emit(Event::AccountChanged(Runner::BattleNet));
            }
        }

        let layout = self.layout.clone();
        let cache_save = cache.clone();
        store_helpers::blocking_try(move || records::save_account(&layout, &cache_save)).await?;
        Ok(Some(cache))
    }

    pub(crate) async fn query_install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let code = app_name.to_ascii_lowercase();
        if let Some(classic_game) = classic::find(&code) {
            return Ok(self.classic_install_info(classic_game, query));
        }
        let (title, has_mac_hint) = {
            let state = self.state.read();
            (state.title_for(&code), state.has_native_macos(&code))
        };
        let settings = (self.settings)();
        let host = self.host();
        let requested =
            if host == HostPlatform::Mac && has_mac_hint && platform == InstallPlatform::Linux {
                install::default_platform_for_host(host, has_mac_hint)
            } else {
                platform
            };
        let client = self.api_http();
        install::fetch_install_info(
            &client,
            install::InstallInfoParams {
                app_name: &code,
                title,
                requested_platform: requested,
                host,
                has_mac_hint,
                region: self.region(),
                query,
                settings: &settings,
                endpoints: &self.endpoints,
            },
        )
        .await
    }

    pub(crate) async fn check_updatable_games(&self) -> Result<Vec<String>> {
        if !self.enabled() {
            return Ok(Vec::new());
        }
        let records: Vec<(String, InstalledRecord)> = self
            .state
            .read()
            .installed
            .iter()
            .filter(|(_, r)| !r.pinned_version && classic::find(&r.product_code).is_none())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let ribbit = self.ribbit_client();
        let mut updatable = Vec::new();
        let mut latest_versions: Vec<(String, String)> = Vec::new();
        for (app, rec) in records {
            match ribbit.version(&rec.product_code).await {
                Ok(latest) => {
                    latest_versions.push((app.clone(), latest.versions_name.clone()));
                    let build_changed = !rec.build_key.is_empty()
                        && !latest.build_config.eq_ignore_ascii_case(&rec.build_key);
                    let version_changed = rec.build_key.is_empty()
                        && !rec.version.is_empty()
                        && latest.versions_name != rec.version;
                    if build_changed || version_changed {
                        updatable.push(app);
                    }
                }
                Err(err) => {
                    tracing::warn!("Battle.net update check for {app} failed: {err}");
                }
            }
        }
        if !latest_versions.is_empty() {
            let mut state = self.state.write();
            for (app, ver) in latest_versions {
                state.catalog.versions.insert(app, ver);
            }
            state.recompose();
        }
        Ok(updatable)
    }

    pub(crate) async fn install_product(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let code = app_name.to_ascii_lowercase();
        if let Some(classic_game) = classic::find(&code) {
            return self.install_classic(classic_game, request, ctx).await;
        }
        let settings = (self.settings)();
        let host = self.host();
        let (title, has_mac_hint) = {
            let state = self.state.read();
            (state.title_for(&code), state.has_native_macos(&code))
        };
        install::check_install_anticheat(&code, &title, host, &settings)?;

        let (_, target) = install::target_platform_for(request.platform, host, has_mac_hint)?;
        let locale = install::bnet_locale(request.language.as_deref(), &settings.ui_language);
        let install_dir = store_helpers::resolve_install_dir(
            request,
            &Runner::BattleNet,
            &title,
            &code,
            &settings,
        );
        let region = self.region();
        let selected_packs = install::normalize_pack_tags(&request.sdl);
        let mut opts = install::build_install_options(
            &code,
            region,
            target,
            locale,
            install_dir.clone(),
            &settings,
            &self.endpoints,
        );
        opts.selected_pack_tags = Some(selected_packs);

        let dl_client = self.download_http();
        let outcome = install::run_install_pipeline(&dl_client, &opts, false, &ctx).await?;
        if let PipelineOutcome::Installed(result) = &outcome {
            let dir_for_size = install_dir.clone();
            let size =
                store_helpers::blocking(move || store_helpers::dir_size(&dir_for_size)).await?;
            let previous = self.record(&code);
            let rec =
                install::record_from_install_result(&opts, title, result, size, previous.as_ref());
            self.update_installed(|m| {
                m.insert(code, rec);
            })
            .await?;
        }
        Ok(install::outcome_from_pipeline(outcome))
    }

    pub(crate) async fn update_or_repair_product(
        &self,
        app_name: &str,
        request: Option<&UpdateRequest>,
        repair_first: bool,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let code = app_name.to_ascii_lowercase();
        let rec = self.require_record(&code)?;
        if let Some(classic_game) = classic::find(&code) {
            return self.repair_classic(classic_game, &rec, request, ctx).await;
        }
        let settings = (self.settings)();
        let host = self.host();
        if !repair_first {
            install::check_install_anticheat(&code, &rec.title, host, &settings)?;
        }

        let (_, target) =
            install::target_platform_for(rec.platform, host, rec.platform == InstallPlatform::Mac)?;
        let fallback_locale = if rec.locale.is_empty() {
            settings.ui_language.as_str()
        } else {
            rec.locale.as_str()
        };
        let requested_lang = request.and_then(|r| r.language.as_deref());
        let locale = install::bnet_locale(requested_lang, fallback_locale);
        let install_dir = PathBuf::from(&rec.install_path);
        let region = Region::from_code(&rec.region).unwrap_or_else(|| self.region());
        let selected_pack_tags = if rec.custom_packs || !rec.selected_packs.is_empty() {
            Some(install::normalize_pack_tags(&rec.selected_packs))
        } else {
            None
        };
        let mut opts = install::build_install_options(
            &code,
            region,
            target,
            locale,
            install_dir.clone(),
            &settings,
            &self.endpoints,
        );
        opts.selected_pack_tags = selected_pack_tags;

        let dl_client = self.download_http();
        let outcome = install::run_install_pipeline(&dl_client, &opts, repair_first, &ctx).await?;
        if let PipelineOutcome::Installed(result) = &outcome {
            let dir_for_size = install_dir.clone();
            let size =
                store_helpers::blocking(move || store_helpers::dir_size(&dir_for_size)).await?;
            let updated = install::record_from_install_result(
                &opts,
                rec.title.clone(),
                result,
                size,
                Some(&rec),
            );
            self.update_installed(|m| {
                m.insert(code, updated);
            })
            .await?;
        }
        Ok(install::outcome_from_pipeline(outcome))
    }

    pub(crate) async fn set_product_executable(
        &self,
        app_name: &str,
        executable: Option<String>,
    ) -> Result<()> {
        let code = app_name.to_ascii_lowercase();
        let rec = self.require_record(&code)?;
        match executable {
            Some(chosen) => {
                let rel = install::relativize(Path::new(&rec.install_path), Path::new(&chosen));
                self.update_installed(|m| {
                    if let Some(r) = m.get_mut(&code) {
                        r.executable = rel;
                        r.executable_source = ExecutableSource::UserChosen;
                        r.executable_ambiguous = false;
                        r.executable_user_chosen = true;
                    }
                })
                .await
            }
            None => {
                let dir = PathBuf::from(&rec.install_path);
                let platform = rec.platform;
                let title = rec.title.clone();
                let detect_code = code.clone();
                let resolved = store_helpers::blocking(move || {
                    let target = match platform {
                        InstallPlatform::Mac => TargetPlatform::MacOs,
                        _ => TargetPlatform::Windows,
                    };
                    if wow::is_wow_product(&detect_code)
                        && let Some(exe) = wow::find_variant_executable(&dir, &detect_code, target)
                    {
                        return (
                            install::relativize(&dir, &exe),
                            ExecutableSource::Manifest,
                            false,
                        );
                    }
                    let detected = irori_core_io::exe_detect::detect(
                        &dir,
                        &DetectOptions::for_platform(platform).with_title(&title),
                    );
                    if let Some(ref best) = detected.best {
                        (best.rel_string(), best.source, detected.is_ambiguous())
                    } else {
                        (String::new(), ExecutableSource::Unknown, false)
                    }
                })
                .await?;
                self.update_installed(|m| {
                    if let Some(r) = m.get_mut(&code) {
                        r.executable = resolved.0;
                        r.executable_source = resolved.1;
                        r.executable_ambiguous = resolved.2;
                        r.executable_user_chosen = false;
                    }
                })
                .await
            }
        }
    }
}
