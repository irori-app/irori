//! Prefix-only Wine tools (Winetricks, prefix profiles, winecfg, regedit,
//! arbitrary executables, installers, wineserver stop) and prefix tool program
//! registration/visibility.

use std::path::Path;

use anyhow::{Result, bail};
use irori_core::{Event, GameId, cmd_spec::CancellationToken};
use irori_core_io::process::ExecResult;
use irori_runtime::PrefixProfileReport;
use irori_runtime::prefix::stop_prefix_servers;
use irori_services::extensions::SaveSnapshotHookRef;
use irori_settings_schema::{GameSettings, OpContext};

use crate::Svc;
use crate::registry::{PrefixRecord, normalize_prefix_key};

impl Svc {
    fn effective_settings_for_prefix(&self, path: &Path) -> GameSettings {
        let app = self.settings.app();
        let rec = self.registry().find_by_path(path);
        let mut settings = rec
            .map(|r| r.settings.apply(&app.game))
            .unwrap_or_else(|| app.game.clone());
        settings.wine_prefix = path.to_string_lossy().into_owned();
        settings
    }

    /// Run Winetricks (GUI when `verbs` is empty, unattended `-q` otherwise) in
    /// `path`, taking an automatic prefix snapshot first when configured.
    pub async fn run_prefix_winetricks(
        &self,
        path: &Path,
        verbs: Vec<String>,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        anyhow::ensure!(!cfg!(windows), "Winetricks is not available on Windows");
        let canon = normalize_prefix_key(path);
        if let Some(hook) = self.extension::<SaveSnapshotHookRef>() {
            hook.0
                .before_prefix_tool(self, &canon, "winetricks")
                .await?;
        }
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        let mut ctx = OpContext::detached();
        ctx.cancel = cancel;
        Box::pin(irori_runtime::run_winetricks_in_prefix_dir(
            &app, &settings, canon, verbs, ctx,
        ))
        .await
    }

    /// Apply a Winetricks prefix profile to `path` without requiring a game.
    pub async fn apply_prefix_profile_to_dir(
        &self,
        path: &Path,
        profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<PrefixProfileReport> {
        anyhow::ensure!(
            !cfg!(windows),
            "Winetricks profiles are not available on Windows"
        );
        let canon = normalize_prefix_key(path);
        if let Some(hook) = self.extension::<SaveSnapshotHookRef>() {
            hook.0
                .before_prefix_tool(self, &canon, "winetricks")
                .await?;
        }
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        let mut ctx = OpContext::detached();
        ctx.cancel = cancel;
        Box::pin(irori_runtime::apply_profile_in_prefix_dir(
            &app, &settings, canon, profile_id, ctx,
        ))
        .await
    }

    /// Open `winecfg` detached inside `path`.
    pub async fn run_prefix_winecfg(&self, path: &Path) -> Result<ExecResult> {
        anyhow::ensure!(!cfg!(windows), "Wine tools are not available on Windows");
        let canon = normalize_prefix_key(path);
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        irori_runtime::run_in_prefix_dir(
            &app,
            &settings,
            canon,
            vec!["winecfg".into()],
            OpContext::detached(),
        )
        .await
    }

    /// Open `regedit` detached inside `path`.
    pub async fn run_prefix_regedit(&self, path: &Path) -> Result<ExecResult> {
        anyhow::ensure!(!cfg!(windows), "Wine tools are not available on Windows");
        let canon = normalize_prefix_key(path);
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        irori_runtime::run_in_prefix_dir(
            &app,
            &settings,
            canon,
            vec!["regedit".into()],
            OpContext::detached(),
        )
        .await
    }

    /// Run an arbitrary Windows executable detached inside `path`.
    pub async fn run_prefix_executable(
        &self,
        path: &Path,
        exe: &Path,
        args: Vec<String>,
    ) -> Result<ExecResult> {
        anyhow::ensure!(!cfg!(windows), "Wine tools are not available on Windows");
        if exe.as_os_str().is_empty() {
            bail!("Choose an executable to run.");
        }
        let canon = normalize_prefix_key(path);
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        let mut argv = vec![exe.to_string_lossy().into_owned()];
        argv.extend(args);
        irori_runtime::run_in_prefix_dir(&app, &settings, canon, argv, OpContext::detached()).await
    }

    /// Run a Windows installer (`.exe` / `.msi`) and wait for completion inside `path`.
    pub async fn run_prefix_installer(
        &self,
        path: &Path,
        installer: &Path,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        anyhow::ensure!(!cfg!(windows), "Wine tools are not available on Windows");
        if !installer.is_file() {
            bail!("Installer file not found: {}", installer.display());
        }
        let canon = normalize_prefix_key(path);
        let app = self.settings.app();
        let settings = self.effective_settings_for_prefix(&canon);
        let mut ctx = OpContext::detached();
        ctx.cancel = cancel;
        Box::pin(irori_runtime::run_installer_in_prefix_dir(
            &app, &settings, canon, installer, ctx,
        ))
        .await
    }

    /// Stop all running Wine processes (`wineserver -k`) inside `path`.
    pub async fn stop_prefix_wine(&self, path: &Path) -> Result<()> {
        let canon = normalize_prefix_key(path);
        let settings = self.effective_settings_for_prefix(&canon);
        let wine = settings
            .wine_version
            .is_set()
            .then_some(settings.wine_version);
        stop_prefix_servers(wine.as_ref(), &canon).await
    }

    /// Associate a sideloaded program (`game_id`) as a tool inside `prefix_path`.
    pub fn register_prefix_tool(
        &self,
        prefix_path: &Path,
        game_id: &GameId,
        show_in_library: bool,
    ) -> Result<PrefixRecord> {
        let rec = self
            .registry()
            .register_tool(prefix_path, game_id, show_in_library)?;
        self.bus.emit(Event::PrefixesChanged);
        Ok(rec)
    }

    /// Toggle whether a prefix tool is shown in the main library view.
    pub fn set_tool_library_visibility(
        &self,
        game_id: &GameId,
        show_in_library: bool,
    ) -> Result<()> {
        if self
            .registry()
            .set_tool_visibility(game_id, show_in_library)?
        {
            self.bus.emit(Event::PrefixesChanged);
        }
        Ok(())
    }

    /// Remove a tool association from its prefix.
    pub fn unregister_prefix_tool(&self, game_id: &GameId) -> Result<()> {
        if self.registry().unregister_tool(game_id)? {
            self.bus.emit(Event::PrefixesChanged);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
