//! Game lifecycle operations: install, uninstall, repair, import, stop, and forget.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CancellationToken};
use irori_core::{
    Event, GameId, InstallPlatform, Notice, NoticeLevel, Outcome, Paths, RemoveArgs, Runner,
    StatusKind,
};
use serde_json::Value;

use super::{stop_elevated_game, stop_handoff};
use crate::Backend;

impl Backend {
    /// Queue an install of `id` with default options into the default install
    /// folder, as Big Picture and bulk installs do (no install sheet).
    pub async fn install_with_defaults(&self, id: &GameId) -> Result<()> {
        let game = self
            .game(id)
            .with_context(|| format!("{} is not in the library", id.app_name))?;
        let caps = self.store_capabilities(&id.runner);
        if caps.read_only {
            bail!(
                "{} is a read-only library source; its games cannot be installed here.",
                self.store_display_name(&id.runner)
            );
        }
        if !caps.manages_installs {
            return self
                .client_action(id, irori_core::ClientAction::Install)
                .await;
        }
        let supported_tp = game.is_ea_managed || game.is_ubisoft_managed;
        if !supported_tp && let Some(launcher) = &game.third_party_managed_app {
            bail!("{} is installed through {launcher}", game.title);
        }
        let store = self
            .store(&id.runner)
            .with_context(|| format!("{} is not available", self.store_display_name(&id.runner)))?;
        let platform = game.default_platform();
        let info = store
            .install_info(
                &id.app_name,
                platform,
                &irori_core::InstallInfoQuery::default(),
            )
            .await
            .with_context(|| format!("Could not read the install options of {}", game.title))?;
        if !supported_tp && let Some(launcher) = &info.third_party_managed_app {
            bail!("{} is installed through {launcher}", game.title);
        }
        let dir = info
            .default_install_dir
            .clone()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                irori_core::paths::expand_home(&self.settings.app().install_folder(&id.runner))
            });
        let request = irori_core::InstallRequest::with_defaults(&info, &dir, platform);
        self.enqueue_install(id.clone(), game.title.clone(), request, info.download_size);
        Ok(())
    }

    /// Capture the launch identity before presenting a destructive action.
    pub fn session_started(&self, id: &GameId) -> Option<std::time::Instant> {
        self.running
            .lock()
            .get(id)
            .filter(|r| {
                !r.stopping
                    && self
                        .activity
                        .snapshot()
                        .get(id)
                        .is_none_or(|e| e.controls())
            })
            .map(|r| r.started)
    }

    /// Only act on the launch the player confirmed. A stop request may return
    /// before the process watcher has removed the game.
    pub async fn finish_confirmed_game(
        &self,
        id: &GameId,
        started: std::time::Instant,
        restart: bool,
    ) -> Result<()> {
        let generation = self
            .activity
            .snapshot()
            .get(id)
            .map(|e| e.generation)
            .context("game session changed")?;
        self.stop_current(id, Some(generation), Some(started))
            .await?;
        if restart {
            // The process leaves `running` before cloud saves, backups and
            // mod restoration finish. Await the exact lease, not global idle.
            let mut sessions = self.activity.subscribe();
            let vacant = tokio::time::timeout(
                std::time::Duration::from_secs(15),
                sessions.wait_for(|s| s.get(id).is_none_or(|e| e.generation != generation)),
            )
            .await
            .context("Waiting for game session to finish")?
            .context("Game session service closed")?
            .get(id)
            .is_none();
            anyhow::ensure!(vacant, "game session changed");
            self.launch(id, None, Vec::new()).await?;
        }
        Ok(())
    }

    /// Stop a running game and everything in its prefix.
    pub async fn stop(&self, id: &GameId) -> Result<()> {
        self.stop_current(id, None, None).await
    }

    /// Stop only the session the user saw when selecting the action.
    pub async fn stop_session(&self, id: &GameId, generation: u64) -> Result<()> {
        self.stop_current(id, Some(generation), None).await
    }

    async fn stop_current(
        &self,
        id: &GameId,
        generation: Option<u64>,
        expected_start: Option<std::time::Instant>,
    ) -> Result<()> {
        let Some((pid, watch, handoff, wine_prefix, sandbox_job, elevated, started)) = self
            .running
            .lock()
            .get_mut(id)
            .filter(|r| {
                if generation.is_none() && expected_start.is_none() {
                    return !r.stopping;
                }
                !r.stopping
                    && expected_start.is_none_or(|start| start == r.started)
                    && self.activity.snapshot().get(id).is_some_and(|entry| {
                        entry.controls() && generation.is_none_or(|g| g == entry.generation)
                    })
            })
            .map(|r| {
                r.stopping = true;
                (
                    Some(r.pid),
                    r.watch.clone(),
                    r.handoff.clone(),
                    r.wine_prefix.clone(),
                    r.sandbox_job.clone(),
                    r.elevated,
                    r.started,
                )
            })
        else {
            anyhow::ensure!(
                generation.is_none() && expected_start.is_none(),
                "game session changed"
            );
            return Ok(());
        };
        let same_launch = || {
            self.running
                .lock()
                .get(id)
                .is_some_and(|game| game.started == started)
        };
        if let Some(job) = &sandbox_job {
            job.terminate();
        }
        if let Some(watch) = &watch {
            let w = watch.clone();
            let _ = irori_core::task::spawn_blocking(move || w.stop(false)).await;
        } else if elevated {
            stop_elevated_game(pid, handoff.clone()).await;
        } else {
            if let Some(pid) = pid.filter(|&p| p != 0) {
                process::kill_group(pid, false);
            }
            stop_handoff(handoff.clone(), false).await;
        }
        if let Some((wine, prefix)) = wine_prefix {
            let _ = irori_runtime::kill_wine_prefix(&wine, &prefix).await;
        } else if let Some(game) = self.game(id)
            && should_kill_managed_prefix(
                self.store_manages_installs_directly(&id.runner),
                Self::target_platform(&game),
                irori_core::HostPlatform::current(),
            )
        {
            let app = self.settings.app();
            let _ = irori_runtime::kill_game_prefix(&app, &self.settings.game(id), &game).await;
        }
        if let Some(watch) = watch {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if same_launch() {
                let _ = irori_core::task::spawn_blocking(move || watch.stop(true)).await;
            }
        } else if !elevated && let Some(pid) = pid.filter(|&p| p != 0) {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if same_launch() {
                process::kill_group(pid, true);
                stop_handoff(handoff, true).await;
            }
        }
        Ok(())
    }

    pub(crate) async fn after_install(&self, id: &GameId) {
        let Some(game) = self.game(id) else { return };
        // Native Linux GOG builds expect the Steam "scout" runtime (via umu).
        if id.runner == irori_core::Runner::Gog
            && game.installed_platform() == Some(InstallPlatform::Linux)
            && self.settings.game(id).steam_runtime.is_none()
        {
            self.settings.set_game_value(
                id,
                "steamRuntime",
                Some(Value::String("umu-scout".into())),
            );
        }
        let app = self.settings.app();
        let targets = irori_extras::shortcuts::ShortcutTargets::from_settings(&app);
        if (targets.desktop || targets.app_menu || targets.steam)
            && let Err(e) = irori_extras::shortcuts::add(&game, &app, targets).await
        {
            tracing::warn!("adding shortcuts for {id}: {e:#}");
        }
        if !self.isolated && game.is_ubisoft_managed {
            self.rebuild_library();
            let (b, id, title) = (self.clone(), id.clone(), game.title.clone());
            self.spawn(async move {
                if let Err(e) = b.launch(&id, None, Vec::new()).await {
                    tracing::warn!("Ubisoft Connect handoff for {id}: {e:#}");
                    b.bus.notice(
                        Notice::new(NoticeLevel::Error, format!("{title} failed to install"))
                            .keys("shell.notice.install_failed", None, &[("title", &title)])
                            .message(format!("{e:#}"))
                            .game(id),
                    );
                }
            });
        }
    }

    pub async fn uninstall(&self, id: &GameId, args: RemoveArgs) -> Result<()> {
        self.ensure_managed(id)?;
        // An added game whose program is gone is not installed, yet removing
        // it from the library must still work. So must removing an emulation
        // entry that was never downloaded (a RomM game): the store forgets it
        // and excludes it from future syncs without touching any files.
        let game = match id.runner {
            Runner::Sideload | Runner::Recomp => self
                .game(id)
                .with_context(|| format!("{} is not in the library", id.app_name))?,
            Runner::Emulation if !args.delete_files => self
                .game(id)
                .with_context(|| format!("{} is not in the library", id.app_name))?,
            _ => self.installed_game(id)?,
        };
        let store = self.store(&id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Uninstalling);
        let app = self.settings.app();
        let settings = self.settings.game(id);
        if args.remove_prefix && Self::target_platform(&game).needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            anyhow::ensure!(
                !prefix.join("cxbottle.conf").is_file(),
                "This CrossOver bottle may be shared by other games. Keep the prefix when uninstalling, and manage bottles in CrossOver."
            );
            anyhow::ensure!(
                !irori_runtime::prefix_is_shared(&app, &game, &prefix),
                "{} is shared by other games. Keep the prefix when uninstalling.",
                prefix.display()
            );
            anyhow::ensure!(
                !self
                    .extension::<crate::extensions::PrefixHooks>()
                    .is_some_and(|h| (h.is_managed)(&prefix)),
                "{} is a managed prefix. Keep the prefix when uninstalling.",
                prefix.display()
            );
            let sharing = self.games_sharing_prefix(id, &prefix);
            anyhow::ensure!(
                sharing.is_empty(),
                "{} is also the prefix of {}. Keep the prefix when uninstalling.",
                prefix.display(),
                sharing.join(", ")
            );
        }
        store.uninstall(&id.app_name, args).await?;
        // The game is gone from its store now. Each clean-up step runs on its
        // own: a prefix that can't be deleted must not leave the shortcuts,
        // settings and library data of a game that no longer exists.
        let mut problems = Vec::new();
        if args.remove_prefix && Self::target_platform(&game).needs_wine() {
            let prefix = irori_runtime::prefix_path(&app, &settings, &game);
            match remove_prefix_dir(&prefix, &app).await {
                Ok(()) => self.settings.forget_prefix(id),
                Err(e) => problems.push(format!("{e:#}")),
            }
        }
        if let Some(install_dir) = game.install_path() {
            let (id_clone, app_clone) = (id.clone(), app.clone());
            match self
                .spawn_blocking(move || {
                    irori_mods::mirror::remove_game_mirror(&install_dir, &id_clone, &app_clone)
                })
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(e)) => problems.push(format!("{e:#}")),
                Err(e) => problems.push(format!("{e:#}")),
            }
        }
        if let Err(e) = irori_extras::shortcuts::remove(&game, &app).await {
            problems.push(format!("{e:#}"));
        }
        if let Err(e) = self.cleanup_sandbox_firewall_on_uninstall(id).await {
            problems.push(format!("{e:#}"));
        }
        if args.remove_settings {
            self.settings.remove_game(id);
        }
        self.userdata.forget(id);
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        self.bus.notice(uninstalled_notice(&game.title, &problems));
        Ok(())
    }

    /// Verify and repair installed game files.
    pub async fn repair(&self, id: &GameId) -> Result<()> {
        self.repair_with_cancel(id, CancellationToken::new()).await
    }

    pub(crate) async fn repair_with_cancel(
        &self,
        id: &GameId,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.ensure_managed(id)?;
        let game = self.installed_game(id)?;
        let store = self.store(&id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Repairing);
        anyhow::ensure!(!cancel.is_cancelled(), "Cancelled");
        let ctx = self.op_context(id, cancel);
        match store.repair(&id.app_name, ctx).await? {
            Outcome::Done => {
                self.bus.emit(Event::LibraryChanged(id.runner.clone()));
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Success,
                        format!("{} verified and repaired", game.title),
                    )
                    .keys(
                        "shell.notice.repaired",
                        None,
                        &[("title", &game.title)],
                    ),
                );
                Ok(())
            }
            Outcome::Abort => Ok(()),
            Outcome::Error(e) => bail!(e),
        }
    }

    pub async fn import(&self, id: &GameId, path: &Path, platform: InstallPlatform) -> Result<()> {
        self.ensure_managed(id)?;
        let store = self.store(&id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Importing);
        store.import(&id.app_name, path, platform).await?;
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        Ok(())
    }

    /// Record that a game's files now live at `path` (files already moved).
    pub async fn set_install_path(&self, id: &GameId, path: &Path) -> Result<()> {
        self.ensure_managed(id)?;
        let store = self.store(&id.runner).context("store not available")?;
        store.set_install_path(&id.app_name, path).await?;
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        Ok(())
    }

    /// Whether `runner` supports choosing or re-detecting its executable
    /// through the shared ranked chooser.
    pub fn supports_executable_picker(&self, runner: &Runner) -> bool {
        self.store(runner)
            .is_some_and(|store| store.descriptor().capabilities.executable_picker)
    }

    /// Ranked runnable executable candidates inside an installed game's folder.
    pub async fn executable_candidates(
        &self,
        id: &GameId,
    ) -> Result<Vec<irori_core::ExecutableCandidate>> {
        let store = self.store(&id.runner).context("store not available")?;
        store.executable_candidates(&id.app_name).await
    }

    /// Save a user-picked executable for `id` (`Some(path)`), or reset to
    /// automatic detection (`None`).
    pub async fn set_game_executable(&self, id: &GameId, executable: Option<String>) -> Result<()> {
        let store = self.store(&id.runner).context("store not available")?;
        store.set_executable(&id.app_name, executable).await?;
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        Ok(())
    }

    /// Whether a game whose files are missing can be forgotten as installed
    /// ([`Backend::forget_install`]): store games Irori installs. An added
    /// game or a ROM has no install apart from its files; it is located again
    /// or removed from the library instead.
    pub fn can_forget_install(id: &GameId) -> bool {
        (id.runner.manages_installs() || id.runner.is_extension())
            && !matches!(id.runner, Runner::Sideload | Runner::Emulation)
    }

    /// Forget that a game is installed without touching any file, for an
    /// install whose files are gone. Its settings, prefix and library data
    /// stay, so installing it again picks them up.
    pub async fn forget_install(&self, id: &GameId) -> Result<()> {
        let can_forget = self.store_capabilities(&id.runner).manages_installs
            && !matches!(id.runner, Runner::Sideload | Runner::Emulation);
        anyhow::ensure!(
            can_forget,
            "Irori can only forget the installs of store games"
        );
        let game = self.installed_game(id)?;
        if self.is_running(id) {
            bail!("{} is running", game.title);
        }
        let store = self.store(&id.runner).context("store not available")?;
        let _guard = self.statuses.guard(id, StatusKind::Uninstalling);
        store.forget_install(&id.app_name).await?;
        self.bus.emit(Event::LibraryChanged(id.runner.clone()));
        Ok(())
    }

    /// Path of the last session log of a game.
    pub fn game_log(&self, id: &GameId) -> PathBuf {
        Paths::get().game_log_file(id)
    }

    /// Refresh existing desktop and application-menu shortcuts of `id` (e.g.
    /// after changing its icon or title). Never creates shortcuts that do not
    /// already exist, and is a no-op on isolated test backends.
    pub async fn refresh_game_shortcuts(&self, id: &GameId) {
        if self.isolated {
            return;
        }
        let Some(game) = self.game(id) else {
            return;
        };
        let app = self.settings.app();
        if let Err(e) = irori_extras::shortcuts::refresh_existing(&game, &app).await {
            tracing::warn!("refreshing shortcuts for {id}: {e:#}");
        }
    }

    /// Replace a game's user overrides and refresh any existing desktop/menu
    /// shortcuts when the custom icon or title changed.
    pub async fn set_game_overrides(&self, id: &GameId, overrides: irori_core::GameOverrides) {
        let prev = self.userdata.snapshot().overrides.get(&id.key()).cloned();
        let prev_icon = prev.as_ref().and_then(|o| o.art_icon.clone());
        let prev_title = prev.as_ref().and_then(|o| o.title.clone());
        let icon_or_title_changed =
            prev_icon != overrides.art_icon || prev_title != overrides.title;
        self.userdata.set_overrides(id, overrides);
        if icon_or_title_changed {
            self.rebuild_library();
            self.refresh_game_shortcuts(id).await;
        }
    }
}

/// The notice after an uninstall: success, or a warning listing every
/// clean-up step that failed after the store removed the game.
fn uninstalled_notice(title: &str, problems: &[String]) -> Notice {
    if problems.is_empty() {
        return Notice::new(NoticeLevel::Success, format!("{title} uninstalled")).keys(
            "shell.notice.uninstalled",
            None,
            &[("title", title)],
        );
    }
    for problem in problems {
        tracing::warn!("cleaning up after uninstalling {title}: {problem}");
    }
    Notice::new(
        NoticeLevel::Warning,
        format!("{title} uninstalled, but not everything was cleaned up"),
    )
    .message(problems.join("\n"))
    .keys(
        "shell.notice.uninstalled_with_problems",
        None,
        &[("title", title)],
    )
}

/// The titles among `others` (title and prefix of each other installed
/// game) whose prefix is `prefix`, sorted and each once.
pub(super) fn titles_in_prefix(
    others: impl Iterator<Item = (String, PathBuf)>,
    prefix: &Path,
) -> Vec<String> {
    let mut titles: Vec<String> = others
        .filter(|(_, theirs)| theirs == prefix)
        .map(|(title, _)| title)
        .collect();
    irori_core::util::sort_by_key(&mut titles, |t| t.to_lowercase());
    titles.dedup();
    titles
}

/// Delete a prefix after sanity checks: never the shared prefix root, a
/// protected folder, or a directory that is not actually a Wine prefix.
pub(super) async fn remove_prefix_dir(prefix: &Path, app: &irori_core::AppSettings) -> Result<()> {
    anyhow::ensure!(
        !prefix.join("cxbottle.conf").is_file(),
        "Manage shared CrossOver bottles in CrossOver"
    );
    if !irori_runtime::is_prefix(prefix) {
        tracing::warn!("not deleting {}: not a Wine prefix", prefix.display());
        return Ok(());
    }
    irori_core::fs_guard::ensure_deletable(prefix, app)?;
    irori_core::fs_guard::remove_dir_all_async(prefix)
        .await
        .with_context(|| format!("Could not delete {}", prefix.display()))
}

/// Whether stopping a game without a tracked Wine process should also run
/// `kill_game_prefix` on Irori's Wine prefix. Non-managed stores (Steam,
/// third-party launchers) own their own prefixes and must never be touched.
fn should_kill_managed_prefix(
    manages_installs: bool,
    platform: InstallPlatform,
    host: irori_core::HostPlatform,
) -> bool {
    manages_installs && host.needs_wine(platform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::HostPlatform;

    #[test]
    fn steam_proton_stop_does_not_kill_irori_prefix() {
        assert!(!should_kill_managed_prefix(
            Runner::Steam.manages_installs(),
            InstallPlatform::Windows,
            HostPlatform::Linux,
        ));
        assert!(!should_kill_managed_prefix(
            Runner::Launchers.manages_installs(),
            InstallPlatform::Windows,
            HostPlatform::Linux,
        ));
        assert!(should_kill_managed_prefix(
            Runner::Gog.manages_installs(),
            InstallPlatform::Windows,
            HostPlatform::Linux,
        ));
        assert!(!should_kill_managed_prefix(
            Runner::Gog.manages_installs(),
            InstallPlatform::Linux,
            HostPlatform::Linux,
        ));
    }
}
