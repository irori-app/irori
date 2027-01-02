//! `irori_core::Store<irori_settings_schema::GameSettings>` implementation for [`ExtensionStoreAdapter`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use async_trait::async_trait;
use irori_core::{
    Achievement, AchievementSummary, ClientAction, Event, ExecutableCandidate, ExtraFile,
    ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchOption, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store, StoreDescriptor,
    UpdateRequest, UserInfo, cmd_spec::CancellationToken,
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
    AuthRecord, DescriptorCache, ExtensionLaunchSpec, ExtensionLoginFlowPayload, InstalledRecord,
    LibraryCache, load_auth, load_descriptor, load_installed, load_library, save_auth,
    save_library,
};

impl ExtensionStoreAdapter {
    async fn run_existing_mode(
        &self,
        app_name: &str,
        mode: &str,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        let rec = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        self.run_download_mode(
            app_name,
            rec.platform,
            PathBuf::from(&rec.install_path),
            mode,
            Some(rec.version),
            ctx,
        )
        .await
    }
}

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
        StoreDescriptor {
            runner: self.runner.clone(),
            display_name,
            short_name,
            icon: self.resolve_icon_hint(st.descriptor.icon_named.as_deref()),
            capabilities: st
                .descriptor
                .capabilities(self.ctx.manifest.permissions.multi_account),
        }
    }

    fn manages_installs(&self) -> bool {
        self.descriptor().capabilities.manages_installs
    }

    async fn init(&self) -> Result<()> {
        let l = self.layout.clone();
        let (auth, installed, library, descriptor) = blocking(move || {
            (
                load_auth(&l.auth_file()),
                load_installed(&l),
                load_library(&l),
                load_descriptor(&l),
            )
        })
        .await?;
        {
            let mut st = self.state.write();
            (st.auth, st.installed, st.catalog) = (auth, installed, library.games);
            if descriptor != DescriptorCache::default() {
                st.descriptor = descriptor;
            }
            st.recompose(&self.runner);
        }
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
            .filter(|f| f.validate(&self.ctx.manifest.permissions.hosts).is_ok())
            .map(ExtensionLoginFlowPayload::to_login_flow)
            .unwrap_or(LoginFlow::None)
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        let val = self
            .invoke_hook(
                "store.login",
                json!({ "input": input, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?;
        let user: UserInfo = serde_json::from_value(val).context("invalid store.login UserInfo")?;
        ensure!(
            !user.account_id.trim().is_empty(),
            "empty account_id from store.login"
        );
        let rec = AuthRecord { user: user.clone() };
        let (path, save_rec) = (self.layout.auth_file(), rec.clone());
        blocking_try(move || save_auth(&path, &save_rec)).await?;
        self.state.write().auth = Some(rec);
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
            tracing::warn!(ext_id = self.ctx.manifest.id, "store.logout failed: {e:#}");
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

    async fn wishlist_ids(&self) -> Result<Vec<String>> {
        self.fetch_wishlist_ids().await
    }

    async fn refresh(&self, full: bool) -> Result<()> {
        let cancel = CancellationToken::new();
        self.refresh_descriptor_and_login_flow(cancel.clone()).await;
        let games = self.import_games(full, cancel).await?;
        let layout = self.layout.clone();
        let games = blocking_try(move || {
            let cache = LibraryCache { games };
            save_library(&layout, &cache)?;
            Ok(cache.games)
        })
        .await?;
        {
            let mut st = self.state.write();
            st.catalog = games;
            st.recompose(&self.runner);
        }
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
        Ok(())
    }

    async fn rescan_local(&self) -> Result<bool> {
        self.run_rescan_local().await
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state.read().by_app.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let Some(v) = self
            .invoke_optional_hook(
                "store.extra_info",
                json!({ "app_name": app_name, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(ExtraInfo::default());
        };
        serde_json::from_value(v).context("invalid store.extra_info")
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        q: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let Some(v) = self
            .invoke_optional_hook(
                "store.install_info",
                json!({ "app_name": app_name, "platform": platform.as_str(), "branch": q.branch, "build": q.build, "language": q.language, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(InstallInfo {
                app_name: app_name.to_owned(),
                title: self
                    .game(app_name)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| app_name.to_owned()),
                platform,
                ..Default::default()
            });
        };
        serde_json::from_value(v).context("invalid store.install_info")
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        let installed: BTreeMap<_, _> = self
            .state
            .read()
            .installed
            .iter()
            .filter(|(_, v)| !v.pinned_version)
            .map(|(k, v)| (k.clone(), v.version.clone()))
            .collect();
        if installed.is_empty() {
            return Ok(Vec::new());
        }
        let Some(v) = self
            .invoke_optional_hook(
                "store.updatable_games",
                json!({ "installed": installed, "slot_id": self.slot_id }),
                CancellationToken::new(),
            )
            .await?
        else {
            return Ok(Vec::new());
        };
        let apps: Vec<String> =
            serde_json::from_value(v).context("invalid store.updatable_games")?;
        let mut seen = std::collections::HashSet::new();
        Ok(apps
            .into_iter()
            .filter(|app| installed.contains_key(app) && seen.insert(app.clone()))
            .collect())
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        ensure!(
            self.manages_installs(),
            "{} does not manage installations directly",
            self.descriptor().display_name
        );
        let app_settings = (self.settings)();
        let folder = self
            .game(app_name)
            .and_then(|g| g.folder_name.clone().or_else(|| Some(g.title.clone())))
            .unwrap_or_else(|| app_name.to_owned());
        let dir = store_helpers::resolve_install_dir(
            request,
            &self.runner,
            &folder,
            app_name,
            &app_settings,
        );
        self.run_download_mode(app_name, request.platform, dir, "install", None, &ctx)
            .await
    }

    async fn update(&self, app_name: &str, _: &UpdateRequest, ctx: OpContext) -> Result<Outcome> {
        self.run_existing_mode(app_name, "update", &ctx).await
    }
    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        self.run_existing_mode(app_name, "repair", &ctx).await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let rec = args
            .delete_files
            .then(|| self.state.read().installed.get(app_name).cloned())
            .flatten();
        if let Some(rec) = rec {
            if let (Some(rel), Some(hid)) = (rec.rom_file, rec.rom_handle_id) {
                let (files, ext) = (
                    Arc::clone(self.ctx.host_caps.files()),
                    self.ctx.manifest.id.clone(),
                );
                blocking_try(move || {
                    crate::rom_download::uninstall_rom_file(&files, &ext, &hid, &rel)?;
                    Ok(())
                })
                .await?;
            } else if !rec.install_path.is_empty() {
                remove_installed_dir(
                    PathBuf::from(&rec.install_path),
                    Arc::clone(&self.ctx.paths),
                    (self.settings)(),
                )
                .await?;
            }
        }
        self.persist_installed(|i| {
            i.remove(app_name);
            Ok(())
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        validate_extension_dir(path, &self.ctx.paths)?;
        let dir = path.to_path_buf();
        let bytes = blocking_try(move || {
            store_helpers::validate_existing_dir(&dir)?;
            Ok(store_helpers::dir_size(&dir))
        })
        .await?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| app_name.to_owned());
        let chosen = self
            .resolve_post_download_executable(path, &title, platform, None, None)
            .await;
        let rec = InstalledRecord {
            title,
            install_path: path.to_string_lossy().into_owned(),
            executable: chosen.path,
            executable_source: chosen.source,
            executable_ambiguous: chosen.ambiguous,
            executable_user_chosen: chosen.user_chosen,
            platform,
            install_size_bytes: bytes,
            ..Default::default()
        };
        self.persist_installed(|i| {
            i.insert(app_name.to_owned(), rec);
            Ok(())
        })
        .await
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        validate_extension_dir(path, &self.ctx.paths)?;
        let prev = self
            .state
            .read()
            .installed
            .get(app_name)
            .cloned()
            .with_context(|| format!("game `{app_name}` is not installed"))?;
        let chosen = if self.supports_executable_picker() && !prev.executable_user_chosen {
            Some(
                self.resolve_post_download_executable(
                    path,
                    &prev.title,
                    prev.platform,
                    None,
                    Some(&prev),
                )
                .await,
            )
        } else {
            None
        };
        self.persist_installed(|i| {
            let rec = i
                .get_mut(app_name)
                .with_context(|| format!("game `{app_name}` is not installed"))?;
            rec.install_path = path.to_string_lossy().into_owned();
            if let Some(c) = chosen
                && !c.path.is_empty()
            {
                rec.executable = c.path;
                rec.executable_source = c.source;
                rec.executable_ambiguous = c.ambiguous;
                rec.executable_user_chosen = c.user_chosen;
            }
            Ok(())
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.set_version_pinned_inner(app_name, pinned).await
    }

    fn supports_executable_picker(&self) -> bool {
        self.descriptor().capabilities.executable_picker
    }

    async fn executable_candidates(&self, app_name: &str) -> Result<Vec<ExecutableCandidate>> {
        self.ranked_executables(app_name).await
    }

    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        self.apply_executable_choice(app_name, executable).await
    }

    async fn client_action(&self, app_name: &str, action: ClientAction) -> Result<()> {
        let spec = self.resolve_client_action_command(app_name, action).await?;
        let mut child = irori_core_io::process::spawn(&spec, None).with_context(|| {
            format!("launching {} client action", self.descriptor().display_name)
        })?;
        drop(child.stdin.take());
        Ok(())
    }

    async fn launch_options(&self, app_name: &str) -> Result<Vec<LaunchOption>> {
        self.fetch_launch_options(app_name).await
    }

    async fn delegates_launch(
        &self,
        _: &str,
        _: &irori_settings_schema::GameSettings,
        _: bool,
    ) -> bool {
        let c = self.descriptor().capabilities;
        !c.manages_installs || c.has_client
    }

    async fn can_delegate_launch(&self, _: &str) -> bool {
        let c = self.descriptor().capabilities;
        !c.manages_installs && c.has_client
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
        let local_rec = self.state.read().installed.get(app_name).cloned();
        let local_dir = local_rec
            .as_ref()
            .map(|r| PathBuf::from(&r.install_path))
            .filter(|p| !p.as_os_str().is_empty());
        let install_path = if let Some(dir) = local_dir {
            fs_guard::check_outside_paths(&dir, &self.ctx.paths)?;
            Some(dir)
        } else if !self.manages_installs()
            && let Some(dir) = game.install_path()
        {
            validate_external_install_dir(
                &dir,
                &self.ctx.paths,
                &self.ctx.manifest.permissions.fs_read_roots,
            )?;
            Some(dir)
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
                    "app_name": app_name, "install_path": install_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    "platform": platform.as_str(), "offline": request.offline, "extra_args": request.extra_args, "slot_id": self.slot_id,
                }),
                ctx.cancel.clone(),
            )
            .await?;
        let mut spec: ExtensionLaunchSpec = serde_json::from_value(val)
            .with_context(|| format!("invalid launch spec for `{app_name}`"))?;
        if let ExtensionLaunchSpec::Executable { path, .. } = &mut spec
            && let Some(rec) = &local_rec
            && rec.executable_user_chosen
            && !rec.executable.trim().is_empty()
        {
            *path = rec.executable.clone();
        }
        match &spec {
            ExtensionLaunchSpec::Emulator {
                emulator_id,
                profile_id,
                handle_id,
                rom_path,
            } => match crate::rom_download::validate_emulator_launch(
                self.ctx.host_caps.files(),
                &self.ctx.manifest.id,
                emulator_id,
                handle_id,
                rom_path,
            ) {
                crate::rom_download::EmulatorLaunchCheck::Ready(rom) => {
                    let r = self
                        .ctx
                        .emulator_resolver
                        .as_ref()
                        .context("emulator resolver unavailable")?;
                    r(emulator_id, profile_id.as_deref(), &rom)
                }
                crate::rom_download::EmulatorLaunchCheck::MissingRom(m) => {
                    bail!("missing_rom: {m}")
                }
                crate::rom_download::EmulatorLaunchCheck::NotPlayable(m) => {
                    bail!("not_playable: {m}")
                }
            },
            ExtensionLaunchSpec::Steam { app_id } => build_launch_plan(
                &self.runner,
                &game.title,
                install_path.as_deref(),
                platform,
                &ExtensionLaunchSpec::Uri {
                    uri: crate::rom_download::validate_steam_launch(app_id)?,
                },
                &["steam".to_owned()],
                request,
            ),
            _ => build_launch_plan(
                &self.runner,
                &game.title,
                install_path.as_deref(),
                platform,
                &spec,
                &self.ctx.manifest.permissions.launch_uri_schemes,
                request,
            ),
        }
    }

    async fn after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        if !self.ctx.is_suppressed()
            && let Err(e) = self
                .invoke_optional_hook(
                    "store.after_exit",
                    json!({ "app_name": app_name, "played_secs": played_secs, "slot_id": self.slot_id }),
                    CancellationToken::new(),
                )
                .await
        {
            tracing::warn!(ext_id = self.ctx.manifest.id, app_name, "store.after_exit failed: {e:#}");
        }
        Ok(())
    }

    async fn achievements(&self, app_name: &str, language: &str) -> Result<Vec<Achievement>> {
        self.fetch_achievements(app_name, language).await
    }

    async fn achievement_summaries(
        &self,
        app_names: &[String],
    ) -> Result<HashMap<String, AchievementSummary>> {
        self.fetch_achievement_summaries(app_names).await
    }

    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        self.fetch_remote_playtime().await
    }

    async fn remote_last_played(&self) -> Result<HashMap<String, String>> {
        self.fetch_remote_last_played().await
    }

    fn remote_play_count(&self, app_name: &str) -> Option<u32> {
        self.cached_play_count(app_name)
    }

    async fn extras(&self, app_name: &str) -> Result<Vec<ExtraFile>> {
        self.fetch_extras(app_name).await
    }

    async fn extra_url(&self, app_name: &str, file: &ExtraFile) -> Result<(String, String)> {
        self.resolve_extra_url(app_name, file).await
    }
}
