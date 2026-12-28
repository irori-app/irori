//! [`crate::Backend`] entry points for the Windows game sandbox.

use anyhow::Result;
use irori_core::{Event, GameId, SandboxProblem, SandboxUnavailable};
use irori_core_io::json_store;
use irori_settings_schema::FirewallMode;
#[cfg(windows)]
use irori_settings_schema::SandboxSettings;
pub use irori_windows_sandbox::*;

fn parse_game_key(key: &str) -> Option<GameId> {
    let (runner_id, app_name) = key.split_once(':')?;
    let runner = irori_core::Runner::from_id(runner_id)?;
    Some(GameId::new(runner, app_name))
}

impl crate::Backend {
    /// Query Windows sandbox status without triggering UAC.
    pub async fn windows_sandbox_status(&self) -> SandboxStatus {
        let Some(sys) = system() else {
            return SandboxStatus::Unsupported;
        };
        let creds = credentials_path();
        self.spawn_blocking(move || query_status(&*sys, &creds))
            .await
            .unwrap_or(SandboxStatus::NotProvisioned)
    }

    /// Provision the `irori-sandbox` restricted local account (1x UAC).
    pub async fn setup_windows_sandbox(&self) -> Result<()> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        self.spawn_blocking(move || provision_account(&*sys, &creds))
            .await??;
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Remove the `irori-sandbox` local account, registry hiding entry,
    /// WFP firewall filters, and stored secret (1x UAC).
    pub async fn remove_windows_sandbox(&self) -> Result<()> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        let journal = firewall_journal_path();
        self.spawn_blocking(move || teardown_account(&*sys, &creds, &journal))
            .await??;
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Return the title (or key) of an actively running `irori-sandbox` game
    /// whose `noNetwork` and `noHome` settings are both enabled (holding the
    /// SID-scoped WFP network block).
    pub(crate) fn active_no_network_sandbox_game(
        &self,
        exclude: Option<&GameId>,
    ) -> Option<String> {
        let active_id = self
            .running
            .lock()
            .iter()
            .find(|(other_id, running)| {
                exclude != Some(*other_id)
                    && running.sandbox.is_some_and(|s| s.no_network && s.no_home)
            })
            .map(|(other_id, _)| other_id.clone())?;
        Some(
            self.game(&active_id)
                .map_or_else(|| active_id.key(), |g| g.title.clone()),
        )
    }

    /// Return the title (or key) of an actively running normal-user game with
    /// per-executable WFP network blocking (`noNetwork = true`, `noHome = false`).
    pub(crate) fn active_app_firewall_game(&self, exclude: Option<&GameId>) -> Option<String> {
        let active_id = self
            .running
            .lock()
            .iter()
            .find(|(other_id, running)| {
                exclude != Some(*other_id)
                    && running.sandbox.is_some_and(|s| s.no_network && !s.no_home)
            })
            .map(|(other_id, _)| other_id.clone())?;
        Some(
            self.game(&active_id)
                .map_or_else(|| active_id.key(), |g| g.title.clone()),
        )
    }

    /// Remove `id` from `state/sandbox-firewall.json` on uninstall and clear
    /// idle WFP filters if no other blocked games remain.
    pub(crate) async fn cleanup_sandbox_firewall_on_uninstall(&self, id: &GameId) -> Result<()> {
        let Some(sys) = system() else {
            return Ok(());
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return Ok(());
        }
        let game_key = id.key();
        let active_sid = self.active_no_network_sandbox_game(Some(id)).is_some();
        let active_app = self.active_app_firewall_game(Some(id)).is_some();
        self.spawn_blocking(move || {
            windows_firewall::cleanup_for_removed_games_split(
                &*sys,
                &journal,
                &[game_key],
                active_sid,
                active_app,
            )
        })
        .await?
    }

    /// Reconcile WFP firewall state asynchronously when `noNetwork` is turned
    /// off, `noHome` switches firewall scope, or `FirewallMode` switches to
    /// `Temporary`.
    pub(crate) fn reconcile_sandbox_firewall_async(&self, action: FirewallCleanupAction) {
        let Some(sys) = system() else {
            return;
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return;
        }
        let b = self.clone();
        self.spawn(async move {
            let active_sid = b.active_no_network_sandbox_game(None).is_some();
            let active_app = b.active_app_firewall_game(None).is_some();
            let res = match action {
                FirewallCleanupAction::GameDisabled { game_key } => {
                    b.spawn_blocking(move || {
                        windows_firewall::cleanup_for_removed_games_split(
                            &*sys,
                            &journal,
                            &[game_key],
                            active_sid,
                            active_app,
                        )
                    })
                    .await
                }
                FirewallCleanupAction::ModeOrGlobalChanged { new_mode } => {
                    let existing: FirewallJournal = json_store::read_or_default(&journal);
                    let mut still_sid = std::collections::HashSet::new();
                    let mut still_app = std::collections::HashSet::new();
                    if new_mode == FirewallMode::Persistent {
                        for key in &existing.blocked_games {
                            if let Some(gid) = parse_game_key(key) {
                                let sb = b.sandbox_of(&gid);
                                if sb.no_network && sb.no_home {
                                    still_sid.insert(key.clone());
                                }
                            }
                        }
                        for key in existing.app_blocks.keys() {
                            if let Some(gid) = parse_game_key(key) {
                                let sb = b.sandbox_of(&gid);
                                if sb.no_network && !sb.no_home {
                                    still_app.insert(key.clone());
                                }
                            }
                        }
                    }
                    b.spawn_blocking(move || {
                        windows_firewall::cleanup_on_mode_or_global_change_split(
                            &*sys,
                            &journal,
                            new_mode,
                            |k| still_sid.contains(k),
                            |k| still_app.contains(k),
                            active_sid,
                            active_app,
                        )
                    })
                    .await
                }
            };
            match res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!("reconciling Windows sandbox firewall: {e:#}"),
                Err(e) => tracing::warn!("reconciling Windows sandbox firewall task: {e:#}"),
            }
        });
    }

    /// Prepare Windows sandbox ACLs and WFP firewall isolation for a launch.
    #[cfg(windows)]
    pub(crate) async fn prepare_windows_sandbox_for_launch(
        &self,
        id: &GameId,
        game: &irori_core::GameInfo,
        sandbox: SandboxSettings,
    ) -> Result<PreparedWindowsSandbox> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        let journal = firewall_journal_path();
        let active_no_network_game = self.active_no_network_sandbox_game(Some(id));
        let id = id.clone();
        let install_dir = game.install_path();
        let sandbox_home = irori_runtime::sandbox::sandbox_home(&id);
        let app = self.settings.app();
        let firewall_mode = app.firewall_mode;
        let home = dirs::home_dir();
        let protected = irori_core_io::fs_guard::protected_dirs(&app);
        self.spawn_blocking(move || {
            prepare_launch(
                &sys,
                &creds,
                &journal,
                &id,
                install_dir.as_deref(),
                sandbox_home,
                sandbox,
                firewall_mode,
                active_no_network_game.as_deref(),
                home.as_deref(),
                &protected,
            )
        })
        .await?
    }

    /// Prepare per-executable WFP network blocking (`FWPM_CONDITION_ALE_APP_ID`)
    /// for a game launching as the normal Windows user (`noNetwork = true`,
    /// `noHome = false`).
    #[cfg(windows)]
    pub(crate) async fn prepare_windows_app_firewall_for_launch(
        &self,
        id: &GameId,
        command: &irori_core::CommandSpec,
    ) -> Result<PreparedAppFirewall> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let exe = resolve_app_firewall_exe(command)?;
        let journal = firewall_journal_path();
        let firewall_mode = self.settings.app().firewall_mode;
        let id = id.clone();
        self.spawn_blocking(move || {
            prepare_app_firewall_launch(&sys, &journal, &id, &exe, firewall_mode)
        })
        .await?
    }

    /// Clear any persisted per-executable WFP rule for `id`/`command` when
    /// launching with network access allowed (for example a one-off unsandboxed
    /// launch).
    #[cfg(windows)]
    pub(crate) async fn clear_windows_app_firewall_for_unblocked_launch(
        &self,
        id: &GameId,
        command: &irori_core::CommandSpec,
    ) -> Result<()> {
        let Some(sys) = system() else {
            return Ok(());
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return Ok(());
        }
        let Ok(exe) = resolve_app_firewall_exe(command) else {
            return Ok(());
        };
        let active_app_game = self.active_app_firewall_game(Some(id));
        let id = id.clone();
        self.spawn_blocking(move || {
            clear_app_firewall_if_needed(&*sys, &journal, &id, &exe, active_app_game.as_deref())
        })
        .await?
    }

    /// At startup on Windows: recover any hidden GPUs and temporary sandbox
    /// firewall filters left behind by a killed session.
    pub(crate) async fn recover_windows_startup(&self) {
        self.recover_hidden_gpus().await;
        self.recover_sandbox_firewall_rules().await;
    }

    /// At startup: remove any orphaned temporary sandbox firewall filters or
    /// legacy `netsh` rules left by a crash.
    pub(crate) async fn recover_sandbox_firewall_rules(&self) {
        let Some(sys) = system() else {
            return;
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return;
        }
        if let Ok(Err(e)) = self
            .spawn_blocking(move || recover_firewall_rules(&*sys, &journal))
            .await
        {
            tracing::warn!("recovering Windows sandbox firewall state: {e:#}");
        }
    }
}
