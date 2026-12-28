//! `irori_core::Store<irori_settings_schema::GameSettings>` implementation for [`ExtensionStoreAdapter`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, StoreDescriptor, UpdateRequest,
    UserInfo, cmd_spec::CancellationToken,
};
use irori_core_io::{
    fs_guard,
    store_helpers::{self, blocking, blocking_try},
};
use irori_settings_schema::{LaunchRequest, OpContext};
use serde_json::json;

use crate::ExtensionStoreAdapter;
use crate::install::{remove_installed_dir, validate_extension_dir};
use crate::launch::{build_launch_plan, validate_external_install_dir};
use crate::records::{
    AuthRecord, DescriptorCache, ExtensionGameRecord, ExtensionLaunchSpec,
    ExtensionLoginFlowPayload, InstalledRecord, LibraryCache, load_auth, load_descriptor,
    load_installed, load_library, save_auth, save_installed, save_library,
};

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for ExtensionStoreAdapter {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }

    fn descriptor(&self) -> StoreDescriptor {
        let st = self.state.read();
        let display_name = st
            .descriptor
            .display_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.ctx.manifest.name.clone());
        let short_name = st
            .descriptor
            .short_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| display_name.clone());
        let icon = self.resolve_icon_hint(st.descriptor.icon_named.as_deref());
        let capabilities = st
            .descriptor
            .capabilities(self.ctx.manifest.permissions.multi_account);
        StoreDescriptor {
            runner: self.runner.clone(),
            display_name,
            short_name,
            icon,
            capabilities,
        }
    }

    fn manages_installs(&self) -> bool {
        self.descriptor().capabilities.manages_installs
    }

    /// Purely local initialization: reads cached catalog, installed records,
    /// descriptor, and sealed auth metadata from disk without spawning any
    /// `irori-ext-host` worker process.
    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (auth, installed, library, descriptor) = blocking(move || {
            let auth = load_auth(&layout.auth_file());
            let installed = load_installed(&layout);
            let library = load_library(&layout);
            let descriptor = load_descriptor(&layout);
            (auth, installed, library, descriptor)
        })
        .await?;

        {
            let mut st = self.state.write();
            st.auth = auth;
            st.installed = installed;
            st.catalog = library.games;
            // Preserve any pre-seeded descriptor fields when disk cache is empty.
            if descriptor != DescriptorCache::default() {
                st.descriptor = descriptor;
            }
            st.recompose(&self.runner);
        }

        // Register bundle metadata only (zero worker spawn).
        self.ctx.ext_host.register_extension(
            &self.slot_id,
            self.ctx.manifest.clone(),
            self.ctx.source.clone(),
        );
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        self.state.read().auth.as_ref().map(|a| a.user.clone())
    }

    fn login_flow(&self) -> LoginFlow {
        self.state
            .read()
            .descriptor
            .login_flow
            .as_ref()
            .filter(|flow| flow.validate(&self.ctx.manifest.permissions.hosts).is_ok())
            .map(ExtensionLoginFlowPayload::to_login_flow)
            .unwrap_or(LoginFlow::None)
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        let val = self
            .invoke_hook(
                "store.login",
                json!({
                    "input": input,
                    "slot_id": self.slot_id,
                }),
                CancellationToken::new(),
            )
            .await?;
        let user: UserInfo = serde_json::from_value(val).with_context(|| {
            format!(
                "extension `{}` returned invalid UserInfo from store.login",
                self.ctx.manifest.id
            )
        })?;
        if user.account_id.trim().is_empty() {
            bail!(
                "extension `{}` returned an empty account_id from store.login",
                self.ctx.manifest.id
            );
        }
        let record = AuthRecord { user: user.clone() };
        let auth_path = self.layout.auth_file();
        let save_rec = record.clone();
        blocking_try(move || save_auth(&auth_path, &save_rec)).await?;
        self.state.write().auth = Some(record);
        self.bus.emit(Event::AccountChanged(self.runner.clone()));
        Ok(user)
    }

    async fn logout(&self) -> Result<()> {
        if !self.ctx.is_suppressed()
            && let Err(e) = self
                .invoke_optional_hook(
                    "store.logout",
                    json!({ "slot_id": self.slot_id }),
                    CancellationToken::new(),
                )
                .await
        {
            tracing::warn!(
                ext_id = self.ctx.manifest.id,
                slot = self.slot_id,
                "extension store.logout hook failed: {e:#}"
            );
        }
        let auth_path = self.layout.auth_file();
        blocking(move || store_helpers::remove_file_quietly(&auth_path)).await?;
        {
            let mut st = self.state.write();
            st.auth = None;
            st.catalog.clear();
            st.recompose(&self.runner);
        }
        self.bus.emit(Event::AccountChanged(self.runner.clone()));
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    async fn refresh(&self, full: bool) -> Result<()> {
        let cancel = CancellationToken::new();
        self.refresh_descriptor_and_login_flow(cancel.clone()).await;
        let val = self
            .invoke_hook(
                "store.games",
                json!({
                    "full": full,
                    "slot_id": self.slot_id,
                }),
                cancel,
            )
            .await?;
        let games: Vec<ExtensionGameRecord> = if val.is_null() {
            Vec::new()
        } else {
            serde_json::from_value(val).with_context(|| {
                format!(
                    "extension `{}` returned invalid catalog from store.games",
                    self.ctx.manifest.id
                )
            })?
        };
        let cache = LibraryCache {
            games: games.clone(),
        };
        let layout = self.layout.clone();
        blocking_try(move || save_library(&layout, &cache)).await?;
        {
            let mut st = self.state.write();
            st.catalog = games;
            st.recompose(&self.runner);
        }
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state.read().by_app.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let Some(val) = self
            .invoke_optional_hook(
                "store.extra_info",
                json!({ "app_name": app_name, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(ExtraInfo::default());
        };
        serde_json::from_value(val).context("invalid ExtraInfo from extension store.extra_info")
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let Some(val) = self
            .invoke_optional_hook(
                "store.install_info",
                json!({
                    "app_name": app_name,
                    "platform": platform.as_str(),
                    "branch": query.branch,
                    "build": query.build,
                    "language": query.language,
                    "slot_id": self.slot_id,
                }),
                CancellationToken::new(),
            )
            .await?
        else {
            let title = self
                .game(app_name)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| app_name.to_string());
            return Ok(InstallInfo {
                app_name: app_name.to_string(),
                title,
                platform,
                ..Default::default()
            });
        };
        serde_json::from_value(val).context("invalid InstallInfo from extension store.install_info")
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        let installed: BTreeMap<String, String> = self
            .state
            .read()
            .installed
            .iter()
            .map(|(k, v)| (k.clone(), v.version.clone()))
            .collect();
        if installed.is_empty() {
            return Ok(Vec::new());
        }
        let Some(val) = self
            .invoke_optional_hook(
                "store.updatable_games",
                json!({ "installed": installed, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        serde_json::from_value(val).context("invalid updatable_games list from extension store")
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.manages_installs() {
            bail!(
                "{} does not manage installations directly",
                self.descriptor().display_name
            );
        }
        let app_settings = (self.settings)();
        let folder = self
            .game(app_name)
            .and_then(|g| g.folder_name.clone().or_else(|| Some(g.title.clone())))
            .unwrap_or_else(|| app_name.to_string());
        let install_dir = store_helpers::resolve_install_dir(
            request,
            &self.runner,
            &folder,
            app_name,
            &app_settings,
        );
        self.run_download_mode(
            app_name,
            request.platform,
            install_dir,
            "install",
            None,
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
        let record = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        let install_dir = PathBuf::from(&record.install_path);
        self.run_download_mode(
            app_name,
            record.platform,
            install_dir,
            "update",
            Some(record.version),
            &ctx,
        )
        .await
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let record = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        let install_dir = PathBuf::from(&record.install_path);
        self.run_download_mode(
            app_name,
            record.platform,
            install_dir,
            "repair",
            Some(record.version),
            &ctx,
        )
        .await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let record = self.state.read().installed.get(app_name).cloned();
        if args.delete_files
            && let Some(rec) = &record
            && !rec.install_path.is_empty()
        {
            remove_installed_dir(
                PathBuf::from(&rec.install_path),
                Arc::clone(&self.ctx.paths),
                (self.settings)(),
            )
            .await?;
        }
        let snapshot = {
            let mut st = self.state.write();
            st.installed.remove(app_name);
            st.recompose(&self.runner);
            st.installed.clone()
        };
        let layout = self.layout.clone();
        blocking_try(move || save_installed(&layout, &snapshot)).await?;
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        validate_extension_dir(path, &self.ctx.paths)?;
        let dir = path.to_path_buf();
        let disk_size = blocking_try(move || {
            store_helpers::validate_existing_dir(&dir)?;
            Ok(store_helpers::dir_size(&dir))
        })
        .await?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_string());
        let record = InstalledRecord {
            title,
            install_path: path.to_string_lossy().into_owned(),
            executable: String::new(),
            version: String::new(),
            platform,
            install_size_bytes: disk_size,
            files: BTreeMap::new(),
        };
        let snapshot = {
            let mut st = self.state.write();
            st.installed.insert(app_name.to_string(), record);
            st.recompose(&self.runner);
            st.installed.clone()
        };
        let layout = self.layout.clone();
        blocking_try(move || save_installed(&layout, &snapshot)).await?;
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        validate_extension_dir(path, &self.ctx.paths)?;
        let snapshot = {
            let mut st = self.state.write();
            let rec = st
                .installed
                .get_mut(app_name)
                .with_context(|| format!("game `{app_name}` is not installed"))?;
            rec.install_path = path.to_string_lossy().into_owned();
            st.recompose(&self.runner);
            st.installed.clone()
        };
        let layout = self.layout.clone();
        blocking_try(move || save_installed(&layout, &snapshot)).await?;
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    async fn delegates_launch(
        &self,
        _app_name: &str,
        _settings: &irori_settings_schema::GameSettings,
        _offline: bool,
    ) -> bool {
        let caps = self.descriptor().capabilities;
        !caps.manages_installs || caps.has_client
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let game = self
            .game(app_name)
            .with_context(|| format!("unknown game `{app_name}` in {}", self.runner.id()))?;
        let local_install_path = self
            .state
            .read()
            .installed
            .get(app_name)
            .map(|r| PathBuf::from(&r.install_path))
            .filter(|p| !p.as_os_str().is_empty());
        let install_path = if let Some(dir) = local_install_path {
            fs_guard::check_outside_paths(&dir, &self.ctx.paths)?;
            Some(dir)
        } else if !self.manages_installs() {
            if let Some(dir) = game.install_path() {
                validate_external_install_dir(
                    &dir,
                    &self.ctx.paths,
                    &self.ctx.manifest.permissions.fs_read_roots,
                )?;
                Some(dir)
            } else {
                None
            }
        } else {
            None
        };
        let platform = game
            .installed_platform()
            .unwrap_or_else(|| game.default_platform());
        let val = self
            .invoke_hook(
                "store.launch_plan",
                json!({
                    "app_name": app_name,
                    "install_path": install_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    "platform": platform.as_str(),
                    "offline": request.offline,
                    "extra_args": request.extra_args,
                    "slot_id": self.slot_id,
                }),
                ctx.cancel.clone(),
            )
            .await?;
        let spec: ExtensionLaunchSpec = serde_json::from_value(val).with_context(|| {
            format!(
                "extension `{}` returned invalid launch spec for `{app_name}`",
                self.ctx.manifest.id
            )
        })?;
        build_launch_plan(
            &self.runner,
            &game.title,
            install_path.as_deref(),
            platform,
            &spec,
            &self.ctx.manifest.permissions.launch_uri_schemes,
            request,
        )
    }

    async fn after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        if self.ctx.is_suppressed() {
            return Ok(());
        }
        if let Err(e) = self
            .invoke_optional_hook(
                "store.after_exit",
                json!({
                    "app_name": app_name,
                    "played_secs": played_secs,
                    "slot_id": self.slot_id,
                }),
                CancellationToken::new(),
            )
            .await
        {
            tracing::warn!(
                ext_id = self.ctx.manifest.id,
                app_name,
                "extension store.after_exit hook failed: {e:#}"
            );
        }
        Ok(())
    }
}
