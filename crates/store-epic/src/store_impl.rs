//! [`Store`] trait implementation for [`EpicStore`].

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Achievement, Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchOption, LaunchPlan, LoginFlow, Outcome, PrepareReport, RemoveArgs,
    Runner, Store, SyncDirection, UpdateRequest, UserInfo,
};
use irori_epic_api::{Identity, auth};
use irori_settings_schema::{LaunchRequest, OpContext, PrepareRequest};

use crate::install_info::BuildSummary;
use crate::state::remove_quietly;
use crate::{EpicStore, deploy, egl_sync, extra, install_info, state};

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for EpicStore {
    fn runner(&self) -> Runner {
        Runner::Legendary
    }

    async fn init(&self) -> Result<()> {
        self.migrate_legendary_dir().await;
        self.load().await?;
        if !self.state.read().games.is_empty() {
            self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        }
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        self.user.read().clone()
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::Browser {
            url: auth::login_url(&Identity::default().client_id),
            capture: auth::CAPTURE.into(),
            instructions: "Sign in to Epic Games in the browser. When the page shows a block of \
                text containing \"authorizationCode\", copy all of it (or just the code) and \
                paste it here."
                .into(),
        }
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        let code = auth::extract_code(input)?;
        tracing::info!("Logging in to Epic Games");
        let session = Arc::new(
            self.client()
                .await?
                .login(&code)
                .await
                .context("Epic Games login failed")?,
        );
        let layout = self.layout.clone();
        let saved = Arc::clone(&session);
        Self::blocking(move || state::write_session(&layout, &saved)).await??;
        let user = UserInfo {
            account_id: session.account_id.clone(),
            display_name: session.display_name.clone(),
        };
        *self.session.lock().await = Some(session);
        *self.user.write() = Some(user.clone());
        // Show what is known (an earlier library) right away.
        self.load().await?;
        self.bus.emit(Event::AccountChanged(Runner::Legendary));
        self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        Ok(user)
    }

    async fn logout(&self) -> Result<()> {
        if let Some(session) = self.session.lock().await.clone()
            && let Ok(client) = self.client().await
            && let Err(e) = client.kill_session(&session).await
        {
            tracing::warn!("ending the Epic session: {e:#}");
        }
        for file in [self.layout.session_json(), self.layout.library_json()] {
            remove_quietly(&file);
        }
        if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(self.layout.token_dir()).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("removing Epic ownership tokens: {e}");
        }
        *self.session.lock().await = None;
        *self.user.write() = None;
        {
            let mut state = self.state.write();
            state.clear_library();
        }
        if let Err(e) = self.clear_cache().await {
            tracing::warn!("{e:#}");
        }
        self.achievement_cache.clear().await;
        self.bus.emit(Event::AccountChanged(Runner::Legendary));
        self.bus.emit(Event::LibraryChanged(Runner::Legendary));
        Ok(())
    }

    async fn refresh(&self, full: bool) -> Result<()> {
        self.refresh_library(full).await
    }

    async fn after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        self.record_playtime(app_name, played_secs).await
    }

    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        self.epic_playtime().await
    }

    async fn achievements(&self, app_name: &str, language: &str) -> Result<Vec<Achievement>> {
        self.game_achievements(app_name, language).await
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.achievement_cache.forget(app_name).await
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.values().cloned().collect()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state.read().games.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let game = self.require_game(app_name)?;
        if let Some(namespace) = game.namespace.as_deref()
            && let Some(cached) = self.extra_info.get::<ExtraInfo>(namespace).await
        {
            return Ok(cached);
        }
        let fallback = match game.extra.clone() {
            Some(extra) => extra,
            None => ExtraInfo {
                description: game.description.clone(),
                short_description: self
                    .record(app_name)
                    .await
                    .and_then(|r| r.metadata.short_description.clone())
                    .filter(|s| !s.is_empty()),
                store_url: game.store_url.clone(),
                ..Default::default()
            },
        };
        let Some(namespace) = game.namespace.clone() else {
            return Ok(fallback);
        };
        let language = (self.settings)().ui_language.clone();
        match extra::fetch_extra_info(&namespace, &game.title, &language).await {
            Some(mut info) => {
                if info.description.as_deref().is_none_or(str::is_empty) {
                    info.description = fallback.description;
                }
                self.extra_info.set(&namespace, &info).await;
                Ok(info)
            }
            None => Ok(fallback),
        }
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let game = self.require_game(app_name)?;
        if game.third_party_managed_app.is_some() {
            return Ok(InstallInfo {
                app_name: app_name.to_string(),
                title: game.title.clone(),
                platform,
                third_party_managed_app: game.third_party_managed_app.clone(),
                ..Default::default()
            });
        }
        let record = self.require_record(app_name).await?;
        let platform_arg = match self.installed_entry(app_name) {
            Some(i) if i.install_platform() == platform && !i.platform.is_empty() => i.platform,
            _ => deploy::platform_arg(platform)?.to_string(),
        };
        let key = format!("{app_name}_{platform_arg}");
        let summary = match self.install_info.get::<BuildSummary>(&key).await {
            Some(s) => s,
            None => {
                let build = self.fetch_build(app_name, &platform_arg).await?;
                let s = BuildSummary::of(&build.manifest);
                self.install_info.set(&key, &s).await;
                s
            }
        };
        let sdl = self.sdl_options(app_name).await;
        let resumable = tokio::fs::try_exists(self.layout.resume_file(app_name))
            .await
            .unwrap_or(false);
        let records = self.load_records().await;
        let dlcs = {
            let state = self.state.read();
            install_info::owned_dlcs(&record, records.iter(), &platform_arg, &state.installed)
        };
        Ok(install_info::to_install_info(
            &summary, &record, platform, dlcs, sdl, resumable,
        ))
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        if self.user.read().is_none() || self.epic_service_offline().await {
            return Ok(Vec::new());
        }
        let platforms: BTreeSet<String> = {
            let state = self.state.read();
            state
                .installed
                .values()
                .filter(|g| !g.third_party && !g.pinned_version)
                .map(|g| g.platform_arg().to_string())
                .collect()
        };
        if platforms.is_empty() {
            return Ok(Vec::new());
        }
        if let Err(e) = self.adopt_egl_updates().await {
            tracing::warn!("reading builds the Epic Games Launcher installed: {e:#}");
        }
        let needs_refresh = match self.installed_builds_changed(&platforms).await {
            Ok(changed) => changed,
            Err(e) => {
                tracing::warn!("Checking for Epic game updates failed: {e:#}");
                return Ok(Vec::new());
            }
        };
        if needs_refresh && let Err(e) = self.refresh(false).await {
            tracing::warn!("Checking for Epic game updates failed: {e:#}");
            return Ok(Vec::new());
        }
        let state = self.state.read();
        let mut out: Vec<String> = state
            .installed
            .values()
            .filter(|g| !g.third_party && !g.pinned_version)
            .filter(|g| {
                state
                    .version(&g.app_name, g.platform_arg())
                    .is_some_and(|v| v != g.version)
            })
            .map(|g| g.app_name.clone())
            .collect();
        out.sort();
        Ok(out)
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let game = self.require_game(app_name)?;
        if self.epic_service_offline().await {
            return Ok(Outcome::Error(
                "Epic Servers are having major outage right now, the game cannot be installed!"
                    .into(),
            ));
        }
        let platform = deploy::platform_arg(request.platform)?;
        if game.third_party_managed_app.is_some() {
            return self.install_third_party(&game, platform, &ctx).await;
        }
        let base = irori_core_io::store_helpers::resolve_install_base(
            request,
            &Runner::Legendary,
            &(self.settings)(),
        );
        let tags: Vec<String> = request
            .sdl
            .iter()
            .filter(|t| !t.is_empty())
            .cloned()
            .collect();
        let mut outcome = self
            .deploy(
                app_name,
                platform,
                deploy::Mode::Install {
                    base: base.clone(),
                    tags,
                },
                &ctx,
            )
            .await?;
        if outcome.is_done() {
            for dlc in request.dlcs.iter().filter(|d| d.as_str() != app_name) {
                (ctx.step)(&format!("Installing DLC {dlc}"));
                outcome = self
                    .deploy(
                        dlc,
                        platform,
                        deploy::Mode::Install {
                            base: base.clone(),
                            tags: Vec::new(),
                        },
                        &ctx,
                    )
                    .await?;
                if !outcome.is_done() {
                    break;
                }
            }
        }
        Ok(outcome)
    }

    async fn update(
        &self,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let (_, installed) = self.require_installed(app_name)?;
        if self.epic_service_offline().await {
            return Ok(Outcome::Error(
                "Epic Servers are having major outage right now, the game cannot be updated!"
                    .into(),
            ));
        }
        self.deploy(
            app_name,
            installed.platform_arg(),
            deploy::Mode::Update,
            &ctx,
        )
        .await
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let (_, installed) = self.require_installed(app_name)?;
        self.deploy(
            app_name,
            installed.platform_arg(),
            deploy::Mode::Repair,
            &ctx,
        )
        .await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let installed = self
            .installed_entry(app_name)
            .with_context(|| format!("{app_name} is not installed"))?;
        if installed.third_party {
            let layout = self.layout.clone();
            let app = app_name.to_string();
            Self::blocking(move || state::remove_third_party(&layout, &app)).await??;
            self.reload_installed().await;
            return Ok(());
        }
        if !installed.egl_guid.is_empty()
            && let Some(prefix) = self.egl_prefix()
        {
            let entry = installed.clone();
            let delete_files = args.delete_files;
            let settings = (self.settings)();
            Self::blocking(move || {
                egl_sync::forget_export(&prefix, &entry, delete_files, &settings)
            })
            .await?;
        }
        if args.delete_files {
            self.delete_install_files(&installed)
                .await
                .context("Uninstalling failed")?;
        }
        remove_quietly(&self.layout.build_manifest(app_name));
        remove_quietly(&self.layout.resume_file(app_name));
        self.update_installed(|map| {
            map.remove(app_name);
        })
        .await
    }

    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        if self.epic_service_offline().await {
            bail!("Epic Servers are having major outage right now, the game cannot be imported!");
        }
        let platform = deploy::platform_arg(platform)?;
        self.import_one(app_name, path, platform, true)
            .await
            .context("Importing failed")
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        self.require_installed(app_name)?;
        let want = path.to_string_lossy().into_owned();
        self.update_installed(|map| {
            if let Some(g) = map.get_mut(app_name) {
                g.install_path = want;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.require_installed(app_name)?;
        self.update_installed(|map| {
            if let Some(g) = map.get_mut(app_name) {
                g.pinned_version = pinned;
            }
        })
        .await
    }

    async fn is_available(&self, app_name: &str) -> bool {
        match self.installed_entry(app_name) {
            Some(i) if i.third_party => true,
            Some(i) => {
                !i.install_path.is_empty()
                    && tokio::fs::try_exists(&i.install_path)
                        .await
                        .unwrap_or(false)
            }
            None => false,
        }
    }

    fn supports_cloud_saves(&self) -> bool {
        true
    }

    async fn default_save_path(&self, app_name: &str, prefix: Option<&Path>) -> Result<String> {
        self.resolve_save_path(app_name, prefix).await
    }

    async fn sync_saves(
        &self,
        app_name: &str,
        direction: SyncDirection,
        save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        self.sync_cloud_saves(app_name, direction, save_path, &ctx)
            .await
    }

    async fn needs_prepare(&self, app_name: &str, prefix: Option<&Path>) -> bool {
        self.game_needs_prepare(app_name, prefix).await
    }

    async fn prepare(
        &self,
        app_name: &str,
        request: &PrepareRequest,
        ctx: OpContext,
    ) -> Result<PrepareReport> {
        self.prepare_game(app_name, request, &ctx).await
    }

    async fn launch_options(&self, app_name: &str) -> Result<Vec<LaunchOption>> {
        let (game, installed) = self.require_installed(app_name)?;
        if game.third_party_managed_app.is_some() || installed.platform.is_empty() {
            return Ok(Vec::new());
        }
        let record = self.require_record(app_name).await?;
        let dlcs = self.dlc_records(&record).await;
        let state = self.state.read();
        Ok(install_info::launch_options(
            &record,
            dlcs.iter().map(|d| d.as_ref()),
            &state.installed,
        ))
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        self.launch_plan(app_name, request, &ctx).await
    }
}
