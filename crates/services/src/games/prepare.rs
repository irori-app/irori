//! First-launch preparation decoupled from starting the game: runtime prefix
//! initialization, store prerequisites, per-prefix locking, install-time
//! dependency prefetching, and "Start when ready" coordination with `launch`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    CancellationToken, CommandSpec, DEFAULT_PREPARE_STEP_TIMEOUT, GameId, InstallPlatform, Paths,
    PrepareMode, PrepareReport, PrepareStepOutcome, classify_installer_exit,
};
use irori_core_io::process::{self, RunOptions};
use irori_runtime::Target;
use irori_settings_schema::{AppSettings, GameSettings, OpContext, PrepareRequest};
use tokio::sync::Notify;

use crate::Backend;
use crate::troubleshoot::{
    BUNDLED_REDIST_MARKER, BundledRedist, BundledRedistRecord, RedistMatch, bundled_redist,
};

use super::log::write_log_header;
use super::{LAUNCH_CANCEL_GRACE, check_launch, launch_sandbox, launch_steam_runtime, launch_step};

/// Whether a game's first `Play` click should offer `Prepare for first launch`
/// vs `Play directly` (kept if the previous launch crashed, hidden permanently
/// after a clean launch).
#[derive(Debug, Clone, Default)]
pub struct FirstLaunchOffer {
    /// True when the first-launch prompt should be shown before starting.
    pub should_prompt: bool,
    /// True when the previous recorded attempt crashed and no clean launch or
    /// clean prepare has happened since.
    pub after_crash: bool,
    /// Uninstalled PE-matched bundled redistributables (itch.io, ZOOM, sideload).
    pub matched_bundled: Vec<BundledRedist>,
}

/// Removes the preparing entry and wakes any `launch_with` waiting on
/// "Start when ready", even on error, cancellation, or drop.
struct PrepareWaitGuard {
    backend: Backend,
    id: GameId,
    notify: Arc<Notify>,
}

impl Drop for PrepareWaitGuard {
    fn drop(&mut self) {
        self.backend.preparing.lock().remove(&self.id);
        self.notify.notify_waiters();
    }
}

impl Backend {
    /// If `id` is currently running [`Self::prepare_game`], return the notifier
    /// that fires once preparation finishes so `launch_with` can wait for it.
    pub(super) fn preparing_waiter(&self, id: &GameId) -> Option<Arc<Notify>> {
        self.preparing.lock().get(id).cloned()
    }

    /// Whether `id` is currently running first-launch preparation.
    pub fn is_preparing(&self, id: &GameId) -> bool {
        self.preparing.lock().contains_key(id)
    }

    /// Cancel an in-progress [`Self::prepare_game`] for `id`.
    pub fn cancel_prepare(&self, id: &GameId) -> bool {
        self.statuses.cancel_launch(id)
    }

    /// Most recent [`PrepareReport`] recorded for `id` this session.
    #[cfg(test)]
    pub(crate) fn last_prepare_report(&self, id: &GameId) -> Option<PrepareReport> {
        self.last_prepare_reports.lock().get(id).cloned()
    }

    /// Whether `id` still has un-run prefix or store preparation (purely local,
    /// no network or subprocesses).
    pub async fn needs_prepare(&self, id: &GameId) -> bool {
        if !self.store_manages_installs_directly(&id.runner) {
            return false;
        }
        let Ok(game) = self.installed_game(id) else {
            return false;
        };
        if game.install.is_none() {
            return false;
        }
        let platform = Self::target_platform(&game);
        if platform == InstallPlatform::Browser {
            return false;
        }
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform,
        };
        if irori_runtime::needs_prefix_setup(&app, &settings, target).await {
            return true;
        }
        let prefix = platform
            .needs_wine()
            .then(|| irori_runtime::prefix_path(&app, &settings, &game));
        let Some(store) = self.store(&id.runner) else {
            return false;
        };
        store.needs_prepare(&id.app_name, prefix.as_deref()).await
    }

    /// Decide whether pressing `Play` on `id` should offer the first-launch
    /// choice (`Prepare for first launch` vs `Play directly`).
    ///
    /// Rules:
    /// - Never prompts while preparation is already running (so `Play` acts as
    ///   "Start when ready").
    /// - Never prompts once the game has at least one clean (non-crashed)
    ///   session or recorded playtime of at least one minute.
    /// - Prompts when prefix/store setup is pending, when PE-matched bundled
    ///   redists are uninstalled, or when the last launch crashed and no clean
    ///   prepare has run since.
    pub async fn first_launch_offer(&self, id: &GameId) -> FirstLaunchOffer {
        if self.is_preparing(id)
            || !self.store_manages_installs_directly(&id.runner)
            || matches!(
                id.runner,
                irori_core::Runner::Emulation | irori_core::Runner::Recomp
            )
        {
            return FirstLaunchOffer::default();
        }
        let Ok(game) = self.installed_game(id) else {
            return FirstLaunchOffer::default();
        };
        if game.install.is_none()
            || game.browser_url.is_some()
            || Self::target_platform(&game) != InstallPlatform::Windows
        {
            return FirstLaunchOffer::default();
        }
        let key = id.key();
        let plays = crate::sessions::stats().get(&key);
        if plays.is_some_and(|p| p.count > 0) {
            return FirstLaunchOffer::default();
        }
        let total_minutes = self
            .userdata
            .snapshot()
            .playtime
            .get(&key)
            .map_or(0, |r| r.total_minutes);
        if total_minutes > 0 {
            return FirstLaunchOffer::default();
        }
        let needs_prepare = self.needs_prepare(id).await;
        let matched_bundled: Vec<BundledRedist> = if matches!(
            id.runner,
            irori_core::Runner::Itch
                | irori_core::Runner::GameJolt
                | irori_core::Runner::Zoom
                | irori_core::Runner::Sideload
        ) {
            self.bundled_redists(id)
                .await
                .into_iter()
                .filter(|r| !r.already_installed && r.match_kind == RedistMatch::RequiredByImports)
                .collect()
        } else {
            Vec::new()
        };
        let prepared_cleanly = self
            .last_prepare_reports
            .lock()
            .get(id)
            .is_some_and(|r| !r.has_failures());
        let last_crashed =
            plays.is_some_and(|p| p.last_crashed) || self.last_crash_diagnosis(id).is_some();
        let after_crash = last_crashed && !prepared_cleanly;
        let should_prompt = needs_prepare || !matched_bundled.is_empty() || after_crash;
        FirstLaunchOffer {
            should_prompt,
            after_crash,
            matched_bundled,
        }
    }

    /// Discover bundled Windows redistributables in `id`'s install directory
    /// (for non-manifested stores such as itch.io, ZOOM Platform, and sideloaded
    /// games). Never executes anything: surfaced for an explicit 1-click user
    /// action in `Prepare`, `Troubleshooter`, or the game menu.
    pub async fn bundled_redists(&self, id: &GameId) -> Vec<BundledRedist> {
        if !self.store_manages_installs_directly(&id.runner) {
            return Vec::new();
        }
        let Ok(game) = self.installed_game(id) else {
            return Vec::new();
        };
        let platform = Self::target_platform(&game);
        if platform != InstallPlatform::Windows {
            return Vec::new();
        }
        let Some(install_dir) = game.install_path() else {
            return Vec::new();
        };
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let primary_exe = {
            let target = settings.target_exe.trim();
            if !target.is_empty() {
                Some(irori_core::paths::expand_home(target))
            } else {
                game.install.as_ref().and_then(|i| {
                    let exe = i.executable.trim();
                    (!exe.is_empty()).then(|| install_dir.join(exe))
                })
            }
        };
        let prefix = platform
            .needs_wine()
            .then(|| irori_runtime::prefix_path(&app, &settings, &game));
        self.spawn_blocking(move || {
            bundled_redist::scan(&install_dir, primary_exe.as_deref(), prefix.as_deref())
        })
        .await
        .unwrap_or_default()
    }

    fn preparation_settings(
        &self,
        id: &GameId,
        platform: InstallPlatform,
    ) -> (Arc<AppSettings>, GameSettings) {
        let app = self.settings.app();
        let mut settings = self.settings.game(id);
        settings.sandbox = launch_sandbox(
            &id.runner,
            platform,
            self.settings.overrides(id).is_overridden("iroriSandbox"),
            settings.sandbox,
            app.store_sandbox.get(id.runner.id()).copied(),
            app.game.sandbox,
            None,
        );
        settings.steam_runtime = launch_steam_runtime(
            &id.runner,
            self.settings.overrides(id).is_overridden("steamRuntime"),
            settings.steam_runtime.take(),
        );
        (app, settings)
    }

    /// Run user-selected bundled redistributable installers (`rel_paths`
    /// relative to `id`'s install folder) inside the game's prefix (or natively
    /// on Windows). Every path is re-validated against [`Self::bundled_redists`]
    /// so only allowlisted installers inside the game directory with fixed
    /// unattended flags are executed.
    pub async fn install_bundled_redists(
        &self,
        id: &GameId,
        rel_paths: Vec<PathBuf>,
    ) -> Result<PrepareReport> {
        self.install_bundled_with_cancel(id, rel_paths, CancellationToken::new())
            .await
    }

    pub(crate) async fn install_bundled_with_cancel(
        &self,
        id: &GameId,
        rel_paths: Vec<PathBuf>,
        cancel: CancellationToken,
    ) -> Result<PrepareReport> {
        self.ensure_managed(id)?;
        anyhow::ensure!(!rel_paths.is_empty(), "No prerequisites were selected");
        if self.is_running(id) {
            bail!("already running");
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let game = self.installed_game(id)?;
        let install_dir = game
            .install_path()
            .context("The game has no install folder")?;
        let platform = Self::target_platform(&game);
        anyhow::ensure!(
            platform == InstallPlatform::Windows,
            "Bundled Windows prerequisites apply to Windows builds only"
        );

        let discovered = self.bundled_redists(id).await;
        check_launch(&cancel)?;
        anyhow::ensure!(
            !self.statuses.is_busy(id),
            "another operation is in progress"
        );
        let selected: Vec<BundledRedist> = rel_paths
            .iter()
            .filter_map(|wanted| {
                let wanted_key = BundledRedistRecord::key(wanted);
                discovered
                    .iter()
                    .find(|d| BundledRedistRecord::key(&d.rel_path) == wanted_key)
                    .cloned()
            })
            .collect();
        anyhow::ensure!(
            !selected.is_empty(),
            "None of the selected files are recognized redistributable installers"
        );

        let notify = Arc::new(Notify::new());
        self.preparing.lock().insert(id.clone(), notify.clone());
        // Declared before `_status_guard` so `_status_guard` drops first and
        // clears `statuses.is_busy(id)` before `notify_waiters()` wakes `launch`.
        let _wait_guard = PrepareWaitGuard {
            backend: self.clone(),
            id: id.clone(),
            notify,
        };
        let (_status_guard, cancel) = self.statuses.redist_guard(id, cancel);

        let (app, settings) = self.preparation_settings(id, platform);

        let _prefix_guard = if platform.needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            let lock = self.prefix_lock(&prefix);
            let guard = launch_step(&cancel, async { Ok(lock.clone().lock_owned().await) }).await?;
            if let Some(other) = self.running_game_in_prefix(id, &prefix) {
                bail!(
                    "{other} is currently running in the same Wine prefix; wait for it to close before preparing {}",
                    game.title
                );
            }
            Some(guard)
        } else {
            None
        };

        let ctx = self.op_context(id, cancel.clone());
        let target = Target {
            id,
            game: &game,
            platform,
        };
        ctx.step.as_ref()("Preparing");

        let (environment, runtime_steps) = Box::pin(launch_step(
            &cancel,
            irori_runtime::prepare_launch_with_report(&app, &settings, target, &ctx),
        ))
        .await?;
        check_launch(&cancel)?;

        let log_file = if app.disable_logs {
            PathBuf::from(irori_core::platform::null_device())
        } else {
            Paths::get().game_log_file(id)
        };
        write_log_header(&log_file, &game, &settings, None)?;

        let marker = environment
            .wine
            .as_ref()
            .map(|w| w.prefix.join(BUNDLED_REDIST_MARKER))
            .unwrap_or_else(|| install_dir.join(BUNDLED_REDIST_MARKER));
        let mut record = {
            let m = marker.clone();
            self.spawn_blocking(move || BundledRedistRecord::load(&m))
                .await
                .unwrap_or_default()
        };

        let mut report = PrepareReport {
            steps: runtime_steps,
            log_file: Some(log_file.clone()),
        };

        for item in selected {
            check_launch(&cancel)?;
            let exe_path = install_dir.join(&item.rel_path);
            if !exe_path.is_file() {
                report.push(
                    item.label,
                    PrepareStepOutcome::Failed {
                        reason: format!("installer {} is missing", exe_path.display()),
                    },
                );
                continue;
            }
            ctx.step.as_ref()(&format!("Installing {}", item.label));

            let mut argv: Vec<String> = Vec::new();
            if let Some(wine) = &environment.wine {
                argv.extend(wine.exec_prefix());
            }
            if item.family.is_msi() {
                argv.push("msiexec".into());
                argv.push("/i".into());
                let msi_arg = if environment.wine.is_some() {
                    format!("Z:{}", exe_path.to_string_lossy().replace('/', "\\"))
                } else {
                    exe_path.to_string_lossy().into_owned()
                };
                argv.push(msi_arg);
            } else {
                argv.push(exe_path.to_string_lossy().into_owned());
            }
            argv.extend(item.silent_args.iter().cloned());

            let program = argv.remove(0);
            let mut spec = CommandSpec::new(program)
                .args(argv)
                .envs(environment.env.clone());
            if let Some(parent) = exe_path.parent() {
                spec = spec.cwd(parent);
            }
            let opts = RunOptions::default()
                .cancel(cancel.clone())
                .log_file(log_file.clone());

            match process::run_with_timeout(&spec, opts, DEFAULT_PREPARE_STEP_TIMEOUT).await {
                Ok((r, false)) if r.aborted => return Err(super::LaunchCancelled.into()),
                Ok((_, true)) => {
                    let reason = format!(
                        "timed out after {} seconds",
                        DEFAULT_PREPARE_STEP_TIMEOUT.as_secs()
                    );
                    tracing::warn!("installing {}: {reason}", item.label);
                    report.push(item.label, PrepareStepOutcome::Failed { reason });
                }
                Ok((r, false)) => {
                    if let Some(outcome) = classify_installer_exit(r.code) {
                        record.mark_installed(&item.rel_path, item.file_size);
                        let (m, rec_clone) = (marker.clone(), record.clone());
                        if let Err(e) = self
                            .spawn_blocking(move || rec_clone.save(&m))
                            .await
                            .unwrap_or_else(|e| Err(std::io::Error::other(e)))
                        {
                            tracing::warn!(
                                "saving bundled redist marker {}: {e:#}",
                                marker.display()
                            );
                        }
                        report.push(item.label, outcome);
                    } else {
                        let reason = r.error_summary();
                        tracing::warn!("installing {}: {reason}", item.label);
                        report.push(item.label, PrepareStepOutcome::Failed { reason });
                    }
                }
                Err(e) => {
                    let reason = format!("{e:#}");
                    tracing::warn!("installing {}: {reason}", item.label);
                    report.push(item.label, PrepareStepOutcome::Failed { reason });
                }
            }
        }

        self.last_prepare_reports
            .lock()
            .insert(id.clone(), report.clone());
        Ok(report)
    }

    /// Prepare `id`'s Wine prefix and store prerequisites without starting the
    /// game (skipping cloud saves, before-launch scripts, mods, and playtime).
    pub async fn prepare_game(&self, id: &GameId, mode: PrepareMode) -> Result<PrepareReport> {
        self.ensure_managed(id)?;
        if self.is_running(id) {
            bail!("already running");
        }
        if self.statuses.is_busy(id) {
            bail!("another operation is in progress");
        }
        let game = self.installed_game(id)?;
        let store = self
            .store(&id.runner)
            .with_context(|| format!("{} is not available", id.runner))?;
        let platform = Self::target_platform(&game);
        if platform == InstallPlatform::Browser {
            return Ok(PrepareReport::default());
        }

        let notify = Arc::new(Notify::new());
        self.preparing.lock().insert(id.clone(), notify.clone());
        // Declared before `_status_guard` so `_status_guard` drops first and
        // clears `statuses.is_busy(id)` before `notify_waiters()` wakes `launch`.
        let _wait_guard = PrepareWaitGuard {
            backend: self.clone(),
            id: id.clone(),
            notify,
        };
        let (_status_guard, cancel) = self.statuses.redist_guard(id, CancellationToken::new());

        if !launch_step(&cancel, async {
            Ok(store.is_available(&id.app_name).await)
        })
        .await?
        {
            return Err(irori_core::GameFilesMissing {
                title: game.title.clone(),
                path: game.install_path(),
            }
            .into());
        }

        let (app, settings) = self.preparation_settings(id, platform);

        // Serialize concurrent preparations sharing the same Wine prefix, and
        // refuse to touch a prefix while another game is actively running in it.
        let prefix_mutex = if platform.needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            if mode == PrepareMode::Background
                && cfg!(target_os = "macos")
                && prefix.join("cxbottle.conf").is_file()
            {
                let mut skipped = PrepareReport::default();
                skipped.push_interactive_skipped(
                    "CrossOver bottle",
                    "Shared CrossOver bottles are skipped in background mode",
                );
                return Ok(skipped);
            }
            let lock = self.prefix_lock(&prefix);
            let _guard =
                launch_step(&cancel, async { Ok(lock.clone().lock_owned().await) }).await?;
            if let Some(other) = self.running_game_in_prefix(id, &prefix) {
                bail!(
                    "{other} is currently running in the same Wine prefix; wait for it to close before preparing {}",
                    game.title
                );
            }
            Some(_guard)
        } else {
            None
        };
        let _prefix_guard = prefix_mutex;

        let ctx = self.op_context(id, cancel.clone());
        let target = Target {
            id,
            game: &game,
            platform,
        };
        ctx.step.as_ref()("Preparing");

        let (environment, runtime_steps) = match Box::pin(launch_step(
            &cancel,
            irori_runtime::prepare_launch_with_report(&app, &settings, target, &ctx),
        ))
        .await
        {
            Ok(pair) => pair,
            Err(e)
                if mode == PrepareMode::Background
                    && irori_core::RosettaMissing::of(&e).is_some() =>
            {
                let mut skipped = PrepareReport::default();
                skipped.push_interactive_skipped(
                    "Rosetta 2",
                    "Rosetta 2 requires explicit user agreement and is skipped in background mode",
                );
                return Ok(skipped);
            }
            Err(e) => return Err(e),
        };
        check_launch(&cancel)?;

        let sandbox = (settings.sandbox.is_enabled()
            && irori_runtime::sandbox::applies_to(&id.runner)
            && platform != InstallPlatform::Browser)
            .then_some(settings.sandbox);
        let log_file = if app.disable_logs {
            PathBuf::from(irori_core::platform::null_device())
        } else {
            Paths::get().game_log_file(id)
        };
        write_log_header(&log_file, &game, &settings, sandbox)?;

        let request = PrepareRequest {
            settings: settings.clone(),
            environment,
            offline: settings.offline_mode || !self.is_online(),
            log_file: log_file.clone(),
            mode,
            step_timeout: DEFAULT_PREPARE_STEP_TIMEOUT,
        };
        let store_report = match crate::downloads::stop_within(
            store.prepare(&id.app_name, &request, ctx),
            &cancel,
            LAUNCH_CANCEL_GRACE,
        )
        .await
        {
            Some(Ok(report)) if !cancel.is_cancelled() => report,
            Some(Err(e)) if !cancel.is_cancelled() => return Err(e),
            _ => return Err(super::LaunchCancelled.into()),
        };

        let mut report = PrepareReport {
            steps: runtime_steps,
            log_file: Some(log_file),
        };
        report.extend(store_report);
        self.last_prepare_reports
            .lock()
            .insert(id.clone(), report.clone());
        Ok(report)
    }

    /// Pre-download shared store and runtime dependencies at the end of an
    /// explicit `install` or `update` so the first Play works offline without
    /// creating a Wine prefix yet. Errors are logged and never fail the install.
    pub(crate) async fn prefetch_for_install(&self, id: &GameId, ctx: &OpContext) {
        let Some(game) = self.game(id) else {
            return;
        };
        if let Some(store) = self.store(&id.runner)
            && let Err(e) = store.prefetch_dependencies(&id.app_name, ctx.clone()).await
        {
            tracing::warn!("prefetching store dependencies for {id}: {e:#}");
        }
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: Self::target_platform(&game),
        };
        if let Err(e) = Box::pin(irori_runtime::prefetch_runtime_tools(
            &app, &settings, target, ctx,
        ))
        .await
        {
            tracing::warn!("prefetching runtime tools for {id}: {e:#}");
        }
    }

    pub fn prefix_lock(&self, prefix: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let key = std::fs::canonicalize(prefix).unwrap_or_else(|_| prefix.to_path_buf());
        self.prefix_locks
            .lock()
            .entry(key)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    pub(super) fn running_game_in_prefix(&self, id: &GameId, prefix: &Path) -> Option<String> {
        let running_ids: Vec<GameId> = self
            .running
            .lock()
            .keys()
            .filter(|other| *other != id)
            .cloned()
            .collect();
        if running_ids.is_empty() {
            return None;
        }
        let app = self.settings.app();
        for other_id in running_ids {
            let Some(other_game) = self.game(&other_id) else {
                continue;
            };
            let other_settings = self.settings.game(&other_id);
            if irori_runtime::prefix_path(&app, &other_settings, &other_game) == prefix {
                return Some(other_game.title.clone());
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
