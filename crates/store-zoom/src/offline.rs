//! Installing a ZOOM Platform game from a local offline archive or installer
//! file (`InstallRequest.installer`), without contacting ZOOM's HTTP API.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameInfo, InstallPlatform, InstallRequest, Outcome, Runner, Store as _};
use irori_settings_schema::OpContext;

use crate::ZoomStore;
use crate::detect;
use crate::install::{Mode, Phase, log_line};

impl ZoomStore {
    pub(crate) async fn install_from_request(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.enabled() {
            bail!("ZOOM Platform support is turned off in the settings");
        }
        let game = self
            .game(app_name)
            .with_context(|| format!("{app_name} is not in your ZOOM Platform library"))?;
        let base = irori_core_io::store_helpers::resolve_install_base(
            request,
            &Runner::Zoom,
            &(self.settings)(),
        );
        let folder = game
            .folder_name
            .clone()
            .filter(|f| !f.trim().is_empty())
            .unwrap_or_else(|| game.title.clone());
        let install_path = base.join(irori_core::paths::sanitize(folder.trim()));
        if let Some(installer) = request.installer.as_deref() {
            return Box::pin(self.run_offline_install(
                app_name,
                &game,
                installer,
                &base,
                &install_path,
                request.platform,
                request.language.clone(),
                &ctx,
            ))
            .await;
        }
        Box::pin(self.run_pipeline(
            app_name,
            install_path,
            request.platform,
            request.language.clone(),
            Mode::Install,
            &ctx,
        ))
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )] // offline install entry with its request fields
    async fn run_offline_install(
        &self,
        app: &str,
        game: &GameInfo,
        installer: &Path,
        base: &Path,
        install_path: &Path,
        platform: InstallPlatform,
        language: Option<String>,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        match self
            .offline_install(
                app,
                game,
                installer,
                base,
                install_path,
                platform,
                language,
                ctx,
            )
            .await
        {
            Ok(outcome) => Ok(outcome),
            Err(e) => {
                log_line(ctx, &format!("offline install failed: {e:#}"));
                if ctx.cancel.is_cancelled() {
                    Ok(Outcome::Abort)
                } else {
                    Ok(Outcome::Error(format!("{e:#}")))
                }
            }
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )] // offline install pipeline step
    async fn offline_install(
        &self,
        app: &str,
        game: &GameInfo,
        installer: &Path,
        base: &Path,
        install_path: &Path,
        platform: InstallPlatform,
        language: Option<String>,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        crate::ensure_installable(platform)?;
        let meta = tokio::fs::metadata(installer)
            .await
            .with_context(|| format!("Installer not found: {}", installer.display()))?;
        if !meta.is_file() {
            bail!("{} is not a file", installer.display());
        }
        if let Ok(mut rd) = tokio::fs::read_dir(install_path).await
            && rd.next_entry().await.ok().flatten().is_some()
        {
            bail!(
                "{} already exists and is not empty. Choose another folder, or import the game from there.",
                install_path.display()
            );
        }

        let local = vec![installer.to_path_buf()];
        let phase = match platform {
            InstallPlatform::Linux => self.install_linux(game, &local, install_path, ctx).await?,
            InstallPlatform::Mac => {
                let staging = self.prepare_offline_staging(app, base).await?;
                let res = self
                    .install_mac(game, &local, &staging, install_path, ctx)
                    .await;
                self.cleanup_offline_staging(&staging, installer).await;
                res?
            }
            _ => {
                let staging = self.prepare_offline_staging(app, base).await?;
                let res = self
                    .install_windows(game, &local, &staging, install_path, ctx)
                    .await;
                self.cleanup_offline_staging(&staging, installer).await;
                res?
            }
        };
        let detected = match phase {
            Phase::Done(d) => d,
            Phase::Aborted => return Ok(Outcome::Abort),
        };

        let size = {
            let root = install_path.to_path_buf();
            irori_core::task::spawn_blocking(move || detect::dir_size(&root))
                .await
                .unwrap_or(0)
        };
        let previous = self.installed_record(app);
        let mut record = detected.into_record(app, install_path, platform, size);
        record.language = language;
        record.pinned_version = previous.as_ref().is_some_and(|p| p.pinned_version);
        let missing = record.executable.is_empty() && !record.is_dosbox;
        log_line(
            ctx,
            &format!(
                "installed offline to {} (executable: {})",
                record.install_path,
                if missing {
                    "not found"
                } else {
                    &record.executable
                }
            ),
        );

        self.put_record(record)?;
        if missing {
            self.notice_missing_executable(app, &game.title);
        }
        Ok(Outcome::Done)
    }

    async fn prepare_offline_staging(&self, app: &str, base: &Path) -> Result<PathBuf> {
        let staging = base
            .join(".zoom-offline")
            .join(irori_core::paths::sanitize(app));
        tokio::fs::create_dir_all(&staging)
            .await
            .with_context(|| format!("creating {}", staging.display()))?;
        Ok(staging)
    }

    async fn cleanup_offline_staging(&self, staging: &Path, installer: &Path) {
        if installer.starts_with(staging) {
            return;
        }
        self.remove_dir_if_safe(staging).await;
        if let Some(parent) = staging.parent() {
            let _ = tokio::fs::remove_dir(parent).await;
        }
    }
}
