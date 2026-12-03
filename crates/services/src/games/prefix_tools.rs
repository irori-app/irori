//! Running tools, installers, winetricks, and protontricks inside a game's prefix.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::process::{CancellationToken, ExecResult};
use irori_core::{GameId, InstallPlatform, Paths, StatusKind};
use irori_runtime::Target;

use crate::Backend;

#[cfg(windows)]
use super::windows_elevate::run_windows_installer;

impl Backend {
    /// Run a Windows program (or `winecfg`, `regedit`…) in the game's prefix.
    pub async fn run_in_prefix(&self, id: &GameId, argv: Vec<String>) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::run_in_prefix(&app, &settings, target, argv, false, ctx).await
    }

    /// Install Rosetta 2 ([`irori_core::RosettaMissing`], from a launch) with
    /// Apple's `softwareupdate`, which accepts Apple's licence for it. Only
    /// after the user agreed in the dialog that says so.
    pub async fn install_rosetta(&self) -> Result<()> {
        irori_runtime::rosetta::install().await
    }

    /// Run a Windows installer and wait for it to finish: natively on Windows
    /// (falling back to UAC elevation via `ShellExecuteExW("runas")` when
    /// `ERROR_ELEVATION_REQUIRED = 740` is returned), or in the game's Wine
    /// prefix elsewhere.
    pub async fn run_installer_in_prefix(
        &self,
        id: &GameId,
        installer: &Path,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        #[cfg(windows)]
        {
            let _game = self.game(id).context("unknown game")?;
            run_windows_installer(installer, cancel).await
        }
        #[cfg(not(windows))]
        {
            let game = self.game(id).context("unknown game")?;
            let app = self.settings.app();
            let settings = self.settings.game(id);
            let target = Target {
                id,
                game: &game,
                platform: InstallPlatform::Windows,
            };
            #[cfg(target_os = "macos")]
            let _staged: Option<crate::installer_run::StagedInstaller> = {
                let staging_root = Paths::get().cache.join("installer-staging");
                let home = dirs::home_dir().unwrap_or_default();
                let meta = match tokio::fs::metadata(installer).await {
                    Ok(m) => Some(m),
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                        bail!(
                            "macOS denied access to {}. Allow access in System Settings → Privacy & Security → Files and Folders → Irori, or move the installer out of Downloads.",
                            installer.display()
                        );
                    }
                    Err(_) => None,
                };
                if let Some(m) = meta
                    && crate::installer_run::should_stage_macos_installer(installer, &home, m.len())
                {
                    let src = installer.to_path_buf();
                    match self
                        .spawn_blocking(move || {
                            crate::installer_run::stage_installer_in_dir(&src, &staging_root)
                        })
                        .await?
                    {
                        Ok(staged) => Some(staged),
                        Err(err) => {
                            tracing::warn!(
                                "macOS installer staging failed, running in place: {err:#}"
                            );
                            None
                        }
                    }
                } else {
                    None
                }
            };
            #[cfg(target_os = "macos")]
            let effective_installer = _staged.as_ref().map_or(installer, |s| s.path());
            #[cfg(not(target_os = "macos"))]
            let effective_installer = installer;
            let argv = irori_runtime::windows_file::installer_command(effective_installer);
            let ctx = self.op_context(id, cancel);
            irori_runtime::run_in_prefix(&app, &settings, target, argv, true, ctx).await
        }
    }

    /// Install the launcher a game starts through ([`irori_core::LauncherMissing`],
    /// from its launch) in the game's Wine prefix: download the vendor's
    /// installer, then run it there and wait while the user follows it.
    pub async fn install_launcher_for(
        &self,
        id: &GameId,
        missing: &irori_core::LauncherMissing,
        cancel: CancellationToken,
    ) -> Result<()> {
        let game = self.installed_game(id)?;
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let _guard = self.statuses.guard(id, StatusKind::Redist);
        let ctx = self.op_context(id, cancel);
        let file = missing
            .installer_url
            .rsplit('/')
            .next()
            .map(irori_core::paths::sanitize)
            .filter(|f| f.to_ascii_lowercase().ends_with(".exe"))
            .unwrap_or_else(|| "launcher-setup.exe".to_string());
        let installer = Paths::get()
            .store_cache_dir(irori_core::Runner::Launchers)
            .join("installers")
            .join(file);
        ctx.step.as_ref()("Downloading");
        irori_runtime::download::download(
            &missing.installer_url,
            &installer,
            &ctx.progress,
            &ctx.cancel,
        )
        .await
        .with_context(|| format!("Could not download the {} installer", missing.launcher))?;
        ctx.step.as_ref()("Installing");
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let argv = vec![installer.to_string_lossy().into_owned()];
        let result = irori_runtime::run_in_prefix(&app, &settings, target, argv, true, ctx).await;
        let _ = tokio::fs::remove_file(&installer).await;
        result.with_context(|| format!("The {} installer failed", missing.launcher))?;
        anyhow::ensure!(
            tokio::fs::try_exists(&missing.program)
                .await
                .unwrap_or(false),
            "The installer closed before {} was installed",
            missing.launcher
        );
        Ok(())
    }

    pub async fn winetricks(&self, id: &GameId, verbs: Vec<String>) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::winetricks(&app, &settings, target, verbs, ctx)
            .await?
            .check()
    }

    /// Run protontricks on the Proton prefix Steam made for one of its games
    /// (Linux): its window when `verbs` is empty, else the verbs unattended.
    pub async fn protontricks(&self, id: &GameId, verbs: Vec<String>) -> Result<ExecResult> {
        anyhow::ensure!(cfg!(target_os = "linux"), "Protontricks runs on Linux only");
        let game = self.installed_game(id)?;
        anyhow::ensure!(
            id.runner == irori_core::Runner::Steam,
            "Protontricks works with Steam games. Use Winetricks for {}.",
            game.title
        );
        let install = game.install_path().context("unknown install location")?;
        let prefix = irori_runtime::protontricks::prefix_of(&install, &id.app_name)
            .context("unknown install location")?;
        if !tokio::fs::try_exists(&prefix).await.unwrap_or(false) {
            bail!(
                "Steam hasn't made a Proton prefix for {} yet. Play it once with Proton in Steam first.",
                game.title
            );
        }
        let steam_dir = irori_runtime::locations::steam_path(&self.settings.app());
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let ctx = self.op_context(id, CancellationToken::new());
        irori_runtime::protontricks::run(&steam_dir, &id.app_name, &verbs, &ctx)
            .await?
            .check()
    }
}
