//! Spawn wrapper uniting regular child processes and Windows sandboxed jobs.

use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::process::{self, CommandSpec};
use irori_core::{GameId, GameInfo, SandboxSettings};

use crate::Backend;
use crate::windows_sandbox::{SandboxFirewallGuard, SandboxJob};

/// Running game process, either spawned normally or under `irori-sandbox`.
pub(super) enum LaunchedChild {
    Regular(tokio::process::Child),
    #[cfg(windows)]
    WindowsSandbox(crate::windows_sandbox::SandboxedChild),
}

impl LaunchedChild {
    pub(super) async fn wait(&mut self) -> Option<std::process::ExitStatus> {
        match self {
            Self::Regular(c) => c.wait().await.ok(),
            #[cfg(windows)]
            Self::WindowsSandbox(c) => c.wait().await,
        }
    }
}

/// Result of spawning a game process with optional Windows sandbox resources.
pub(super) struct SpawnedGame {
    pub pid: u32,
    pub child: LaunchedChild,
    pub sandbox_job: Option<SandboxJob>,
    pub firewall: Option<SandboxFirewallGuard>,
}

/// Fail early on Windows before running scripts/mods if the sandbox account or
/// credentials are missing, so the UI can offer 1-click setup immediately.
pub(super) async fn preflight_windows_sandbox(
    backend: &Backend,
    sandbox: Option<SandboxSettings>,
) -> Result<()> {
    #[cfg(windows)]
    if sandbox.is_some() {
        use crate::WindowsSandboxStatus;
        use irori_core::{SandboxProblem, SandboxUnavailable};
        match backend.windows_sandbox_status().await {
            WindowsSandboxStatus::Ready => {}
            WindowsSandboxStatus::NotProvisioned => {
                return Err(SandboxUnavailable {
                    problem: SandboxProblem::NotProvisioned,
                }
                .into());
            }
            WindowsSandboxStatus::CredentialsMissing => {
                return Err(SandboxUnavailable {
                    problem: SandboxProblem::CredentialsMissing,
                }
                .into());
            }
            WindowsSandboxStatus::Unsupported => {
                return Err(SandboxUnavailable {
                    problem: SandboxProblem::Unsupported,
                }
                .into());
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (backend, sandbox);
    Ok(())
}

/// Spawn `command` either normally or inside the Windows restricted user sandbox.
#[allow(clippy::too_many_arguments)]
pub(super) async fn spawn_game(
    backend: &Backend,
    id: &GameId,
    game: &GameInfo,
    sandbox: Option<SandboxSettings>,
    has_watch: bool,
    command: &CommandSpec,
    log_file: &Path,
    disable_logs: bool,
) -> Result<SpawnedGame> {
    #[cfg(windows)]
    if let Some(sb) = sandbox.filter(|_| !has_watch) {
        let prepared = backend
            .prepare_windows_sandbox_for_launch(id, game, sb, command)
            .await?;
        super::log::append_log(log_file, &prepared.note);
        let log_path = (!disable_logs).then_some(log_file);
        let (pid, sb_child, job) =
            crate::windows_sandbox::spawn_sandboxed(command, &prepared, log_path)?;
        return Ok(SpawnedGame {
            pid,
            child: LaunchedChild::WindowsSandbox(sb_child),
            sandbox_job: Some(job),
            firewall: prepared.firewall,
        });
    }
    #[cfg(not(windows))]
    let _ = (backend, id, game, sandbox, has_watch, disable_logs);

    let child = process::spawn(command, Some(log_file))?;
    let pid = child.id().context("game exited immediately")?;
    Ok(SpawnedGame {
        pid,
        child: LaunchedChild::Regular(child),
        sandbox_job: None,
        firewall: None,
    })
}

/// Explicitly release an active Windows sandbox firewall rule after session exit.
pub(super) async fn cleanup_firewall(firewall: Option<SandboxFirewallGuard>, log_file: &Path) {
    if let Some(fw) = firewall {
        let ended = tokio::task::spawn_blocking(move || fw.end()).await;
        if let Ok(Err(e)) = ended {
            tracing::warn!("sandbox firewall cleanup: {e:#}");
            super::log::append_log(log_file, &format!("\n{e:#}\n"));
        }
    }
}
