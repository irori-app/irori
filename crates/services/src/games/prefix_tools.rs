//! Running tools, installers, winetricks, and protontricks inside a game's prefix.

use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    time::Instant,
};

use anyhow::{Context as _, Result, bail};
use irori_core::log_cap;
use irori_core::process::{self, CancellationToken, CommandSpec, ExecResult};
use irori_core::{GameId, InstallPlatform, Paths, StatusKind, WineInstallation};
use irori_runtime::Target;

use super::RunningGame;
use crate::Backend;

mod components;
pub use components::{ComponentPlan, PrefixComponents, SnapshotFailure};
pub type ToolAfterExit = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

pub trait TrackedToolHost {
    fn tool_op_context(&self, id: &GameId, cancel: CancellationToken) -> irori_core::OpContext;
    fn spawn_tracked_tool(
        &self,
        id: &GameId,
        command: CommandSpec,
        wine_prefix: Option<(WineInstallation, PathBuf)>,
        after_exit: Option<ToolAfterExit>,
    ) -> Result<ExecResult>;
}

#[cfg(windows)]
use super::windows_elevate::run_windows_installer;

impl Backend {
    /// Create and initialize a Wine prefix ahead of launch (for example, from
    /// Add game for a portable Windows game without an installer), along with
    /// `<drive_c>/Games/<sanitized_title>` ready for game files.
    pub async fn create_wine_prefix(
        &self,
        title: &str,
        wine: Option<irori_core::WineInstallation>,
        prefix: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<irori_runtime::CreatedPrefix> {
        let app = self.settings.app();
        let mut settings = app.game.clone();
        if let Some(wine) = wine {
            settings.wine_version = wine;
        }
        settings.wine_prefix = match prefix.map(str::trim).filter(|s| !s.is_empty()).or_else(|| {
            let shared = app.game.wine_prefix.trim();
            (!shared.is_empty()).then_some(shared)
        }) {
            Some(raw) => irori_runtime::prefix::validate_prefix_path(raw)?
                .to_string_lossy()
                .into_owned(),
            None => String::new(),
        };
        let mut ctx = irori_core::OpContext::detached();
        ctx.cancel = cancel;
        Box::pin(irori_runtime::create_wine_prefix(
            &app, &settings, title, &ctx,
        ))
        .await
    }

    /// Create and initialize a managed game's Wine prefix ahead of installation
    /// or first launch (using its configured build, prefix path, and resolved
    /// umu `GAMEID` + `STORE`), without running post-install game setup yet.
    pub async fn create_game_prefix(
        &self,
        id: &GameId,
        cancel: CancellationToken,
    ) -> Result<irori_runtime::PreparedPrefix> {
        let game = self.game(id).context("unknown game")?;
        if self.is_running(id) {
            bail!("already running");
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let lock = self.prefix_lock(&prefix);
        let _prefix_guard =
            super::launch_step(&cancel, async { Ok(lock.clone().lock_owned().await) }).await?;
        if let Some(other) = self.running_game_in_prefix(id, &prefix) {
            bail!(
                "{other} is currently running in the same Wine prefix; wait for it to close before preparing {}",
                game.title
            );
        }
        let _status_guard = self.statuses.guard(id, StatusKind::Winetricks);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, cancel);
        Box::pin(irori_runtime::create_game_prefix(
            &app, &settings, target, &ctx,
        ))
        .await
    }

    /// Run a Windows program (or `winecfg`, `regedit`…) in the game's prefix.
    /// When the game is idle, tracks it in `self.running` with
    /// [`StatusKind::Playing`] and streams output to the game log so the game
    /// page shows it as running, displays its logs, and lets Stop end it.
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
        let p = irori_runtime::prepare_in_prefix(&app, &settings, target, argv, ctx).await?;
        self.spawn_tracked_tool(id, p.command, Some((p.wine, p.prefix)), None)
    }
}

impl TrackedToolHost for Backend {
    fn tool_op_context(&self, id: &GameId, cancel: CancellationToken) -> irori_core::OpContext {
        self.op_context(id, cancel)
    }

    fn spawn_tracked_tool(
        &self,
        id: &GameId,
        command: CommandSpec,
        wine_prefix: Option<(WineInstallation, PathBuf)>,
        after_exit: Option<ToolAfterExit>,
    ) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let (app, settings, already_running) = (
            self.settings.app(),
            self.settings.game(id),
            self.is_running(id),
        );
        let can_track = !already_running && !self.statuses.is_busy(id);
        let log_file = (!app.disable_logs).then(|| {
            if can_track || already_running {
                Paths::get().game_log_file(id)
            } else {
                Paths::get().operation_log_file(id)
            }
        });
        let (log_header, op_log_keep) = match &log_file {
            Some(path) if can_track => {
                let mut ls = settings.clone();
                if let Some((w, p)) = &wine_prefix {
                    if !ls.wine_version.is_set() {
                        ls.wine_version = w.clone();
                    }
                    if ls.wine_prefix.is_empty() {
                        ls.wine_prefix = p.to_string_lossy().into_owned();
                    }
                }
                super::write_log_header(path, &game, &ls, None)?;
                super::append_log(path, &format!("Launch command: {command}\n\n"));
                (std::fs::metadata(path).map(|m| m.len()).unwrap_or(0), None)
            }
            Some(path) if already_running => {
                super::append_log(path, &format!("\nRunning in prefix: {command}\n\n"));
                (0, None)
            }
            Some(path) => (
                0,
                Some(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)),
            ),
            None => (0, None),
        };

        let mut child = process::spawn(&command, log_file.as_deref())?;
        let open = can_track.then(|| child.id()).flatten().and_then(|pid| {
            let mut running = self.running.lock();
            if running.contains_key(id) || self.statuses.is_busy(id) {
                return None;
            }
            let handoff = crate::follow::Handoff::new(pid);
            running.insert(
                id.clone(),
                RunningGame {
                    pid,
                    started: Instant::now(),
                    stopping: false,
                    watch: None,
                    sandbox: None,
                    sandbox_job: None,
                    elevated: false,
                    handoff: Some(handoff.clone()),
                    wine_prefix: wine_prefix.clone(),
                    background: Default::default(),
                    auto_play_revert: None,
                },
            );
            drop(running);
            self.statuses.set(id, StatusKind::Playing);
            Some((crate::power::OpenSession::new(self), pid, handoff))
        });
        let bound_cfg = open
            .as_ref()
            .map(|_| (log_header, log_cap::GAME_LOG_CAP))
            .or_else(|| op_log_keep.map(|k| (k, log_cap::OPERATION_LOG_CAP)));
        let bound = log_file
            .as_ref()
            .zip(bound_cfg)
            .map(|(l, (k, c))| self.spawn(log_cap::bound_log(l.clone(), k, c)));
        let (b, id) = (self.clone(), id.clone());
        self.spawn(async move {
            let _ = child.wait().await;
            if let Some((_, _, handoff)) = &open {
                let h = handoff.clone();
                if irori_core::task::spawn_blocking(move || h.running())
                    .await
                    .unwrap_or(false)
                {
                    if let Some(log) = &log_file {
                        super::append_log(
                            log,
                            "\nThe started program exited and left a process running; following it.\n",
                        );
                    }
                    crate::follow::wait_while_with(handoff.probe(), handoff.wait_fn()).await;
                }
                if !b.running.lock().get(&id).is_some_and(|r| r.stopping)
                    && let Some((wine, prefix)) = wine_prefix
                {
                    let _ = irori_runtime::wait_wine_prefix(&wine, &prefix).await;
                }
            }
            if let Some(bound) = bound {
                bound.abort();
                if open.is_some()
                    && let Some(log) = &log_file
                {
                    let _ = log_cap::cut_back(log, log_header, log_cap::GAME_LOG_CAP);
                }
            }
            if let Some(after_exit) = after_exit {
                after_exit.await;
            }
            if let Some((_open, pid, _)) = open {
                let mut r = b.running.lock();
                let removed = r.get(&id).is_some_and(|g| g.pid == pid) && r.remove(&id).is_some();
                drop(r);
                if removed {
                    b.statuses.clear(&id);
                }
            }
        });

        Ok(ExecResult {
            code: Some(0),
            ..Default::default()
        })
    }
}

impl Backend {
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
            .store_cache_dir(&irori_core::Runner::Launchers)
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
        self.winetricks_with_cancel(id, verbs, CancellationToken::new())
            .await
    }

    pub(crate) async fn winetricks_with_cancel(
        &self,
        id: &GameId,
        verbs: Vec<String>,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        let game = self.game(id).context("unknown game")?;
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let _lock = self
            .prefix_lock(&prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        self.before_prefix_tool_hook(&prefix, "winetricks").await?;
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        anyhow::ensure!(!cancel.is_cancelled(), "Cancelled");
        let ctx = self.op_context(id, cancel);
        Box::pin(irori_runtime::winetricks(
            &app, &settings, target, verbs, ctx,
        ))
        .await?
        .check()
    }

    /// Run protontricks on the Proton prefix Steam made for one of its games
    /// (Linux): its window when `verbs` is empty, else the verbs unattended.
    pub async fn protontricks(&self, id: &GameId, verbs: Vec<String>) -> Result<ExecResult> {
        self.protontricks_with_cancel(id, verbs, CancellationToken::new())
            .await
    }

    pub(crate) async fn protontricks_with_cancel(
        &self,
        id: &GameId,
        verbs: Vec<String>,
        cancel: CancellationToken,
    ) -> Result<ExecResult> {
        anyhow::ensure!(cfg!(target_os = "linux"), "Protontricks runs on Linux only");
        let game = self.installed_game(id)?;
        anyhow::ensure!(
            id.runner == irori_core::Runner::Steam,
            "Protontricks works with Steam games. Use Winetricks for {}.",
            game.title
        );
        let prefix = self.component_prefix(id)?;
        let _lock = self
            .prefix_lock(&prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        let steam_dir = irori_runtime::locations::steam_path(&self.settings.app());
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        self.verify_component_target(id, &prefix)?;
        self.before_prefix_tool_hook(&prefix, "protontricks")
            .await?;
        self.verify_component_target(id, &prefix)?;
        anyhow::ensure!(!cancel.is_cancelled(), "Cancelled");
        let ctx = self.op_context(id, cancel);
        irori_runtime::protontricks::run(&steam_dir, &id.app_name, &verbs, &ctx)
            .await?
            .check()
    }

    /// Apply a Winetricks prefix profile (`"gaming"`, or a custom profile id
    /// from `AppSettings::prefix_profiles`) to `id`'s prefix, installing only
    /// verbs missing from `winetricks.log` and updating
    /// `.irori-prefix-profile.json`.
    pub async fn apply_prefix_profile(
        &self,
        id: &GameId,
        profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<irori_runtime::PrefixProfileReport> {
        Box::pin(self.apply_prefix_profile_inner(id, profile_id, cancel)).await
    }

    async fn apply_prefix_profile_inner(
        &self,
        id: &GameId,
        profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<irori_runtime::PrefixProfileReport> {
        anyhow::ensure!(
            !cfg!(windows),
            "Winetricks profiles are not used for native Windows games"
        );
        let app = self.settings.app();
        if id.runner == irori_core::Runner::Steam {
            anyhow::ensure!(cfg!(target_os = "linux"), "Protontricks runs on Linux only");
            let prefix = self.component_prefix(id)?;
            let _lock = self
                .prefix_lock(&prefix)
                .try_lock_owned()
                .context("Prefix in use")?;
            let steam_dir = irori_runtime::locations::steam_path(&app);
            let _guard = self.statuses.guard(id, StatusKind::Winetricks);
            let ctx = self.op_context(id, cancel);
            let profile =
                irori_core::prefix_profiles::resolve_profile(profile_id, &app.prefix_profiles);
            let wanted = irori_core::prefix_profiles::sanitize_verbs(&profile.verbs);
            let installed_before = irori_runtime::tools::checked_winetricks_log(&prefix).await?;
            let missing = irori_core::prefix_profiles::missing_verbs(&wanted, &installed_before);
            if !missing.is_empty() && !ctx.cancel.is_cancelled() {
                self.before_prefix_tool_hook(&prefix, "protontricks")
                    .await?;
            }
            let missing_set: std::collections::HashSet<String> =
                missing.iter().map(|v| v.to_ascii_lowercase()).collect();
            let mut outcomes = Vec::with_capacity(wanted.len());
            for verb in &wanted {
                if !missing_set.contains(&verb.to_ascii_lowercase()) {
                    outcomes.push(irori_runtime::VerbOutcome {
                        verb: verb.clone(),
                        installed: false,
                        skipped: true,
                        error: None,
                    });
                }
            }
            let total = missing.len();
            let mut newly_installed = Vec::new();
            for (idx, verb) in missing.iter().enumerate() {
                if ctx.cancel.is_cancelled() {
                    return Err(irori_runtime::download::Cancelled.into());
                }
                (ctx.step)(&format!("Installing {} ({}/{})...", verb, idx + 1, total));
                match irori_runtime::protontricks::run(
                    &steam_dir,
                    &id.app_name,
                    std::slice::from_ref(verb),
                    &ctx,
                )
                .await
                {
                    Ok(res) if res.aborted => {
                        return Err(irori_runtime::download::Cancelled.into());
                    }
                    Ok(res) if res.success() => {
                        newly_installed.push(verb.clone());
                        outcomes.push(irori_runtime::VerbOutcome {
                            verb: verb.clone(),
                            installed: true,
                            skipped: false,
                            error: None,
                        });
                    }
                    Ok(res) => {
                        outcomes.push(irori_runtime::VerbOutcome {
                            verb: verb.clone(),
                            installed: false,
                            skipped: false,
                            error: Some(res.error_summary()),
                        });
                    }
                    Err(e) if irori_runtime::is_cancelled(&e) => return Err(e),
                    Err(e) => {
                        outcomes.push(irori_runtime::VerbOutcome {
                            verb: verb.clone(),
                            installed: false,
                            skipped: false,
                            error: Some(format!("{e:#}")),
                        });
                    }
                }
            }
            let mut installed_after = irori_runtime::tools::read_winetricks_log(&prefix).await;
            installed_after.extend(newly_installed);
            let marker = irori_runtime::tools::build_marker(&profile.id, installed_after);
            if let Err(e) =
                irori_runtime::tools::write_prefix_profile_marker_async(&prefix, marker).await
            {
                tracing::warn!("could not save prefix profile marker: {e:#}");
            }
            return Ok(irori_runtime::PrefixProfileReport {
                profile_id: profile.id,
                profile_name: profile.name,
                outcomes,
            });
        }

        let game = self.game(id).context("unknown game")?;
        let settings = self.settings.game(id);
        let prefix = irori_runtime::prefix_path(&app, &settings, &game);
        let _guard = self.statuses.guard(id, StatusKind::Winetricks);
        let _lock = self
            .prefix_lock(&prefix)
            .try_lock_owned()
            .context("Prefix in use")?;
        self.before_prefix_tool_hook(&prefix, "winetricks").await?;
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, cancel);
        irori_runtime::apply_prefix_profile(&app, &settings, target, profile_id, ctx).await
    }
}
