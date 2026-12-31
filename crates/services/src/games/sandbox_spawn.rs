//! Spawn wrapper uniting regular child processes and Windows sandboxed jobs,
//! plus fail-closed external-launcher / shell-dispatcher detection for the
//! Windows sandbox.

use std::path::Path;

use anyhow::{Context as _, Result};
use irori_core::{CommandSpec, GameId, GameInfo, SandboxProblem, SandboxUnavailable};
use irori_core_io::process;
use irori_settings_schema::SandboxSettings;

use crate::Backend;
#[cfg(any(windows, test))]
use crate::windows_sandbox::WindowsSandboxMode;
use crate::windows_sandbox::{SandboxFirewallGuard, SandboxJob};

/// Running game process: regular, under `irori-sandbox`, or UAC-elevated on Windows.
pub(super) enum LaunchedChild {
    Regular(Box<tokio::process::Child>),
    #[cfg(windows)]
    WindowsSandbox(crate::windows_sandbox::SandboxedChild),
    #[cfg(windows)]
    WindowsElevated(super::windows_elevate::ElevatedChild),
}

impl LaunchedChild {
    /// Whether this child supports external watch/folder follow loops
    /// (`Regular` and `WindowsElevated`; sandboxed jobs own their full tree).
    pub(super) fn is_watchable(&self) -> bool {
        #[cfg(windows)]
        {
            matches!(self, Self::Regular(_) | Self::WindowsElevated(_))
        }
        #[cfg(not(windows))]
        {
            matches!(self, Self::Regular(_))
        }
    }

    pub(super) fn try_wait(&mut self) -> Option<Option<std::process::ExitStatus>> {
        match self {
            Self::Regular(c) => match c.try_wait() {
                Ok(Some(status)) => Some(Some(status)),
                Ok(None) => None,
                Err(_) => Some(None),
            },
            #[cfg(windows)]
            Self::WindowsElevated(c) => c.try_wait(),
            #[cfg(windows)]
            Self::WindowsSandbox(_) => None,
        }
    }

    pub(super) async fn wait(&mut self) -> Option<std::process::ExitStatus> {
        match self {
            Self::Regular(c) => c.wait().await.ok(),
            #[cfg(windows)]
            Self::WindowsSandbox(c) => c.wait().await,
            #[cfg(windows)]
            Self::WindowsElevated(c) => c.wait().await,
        }
    }
}

impl crate::follow::WaitableChild for LaunchedChild {
    fn try_wait_exit(&mut self) -> Option<Option<std::process::ExitStatus>> {
        self.try_wait()
    }

    async fn wait_exit(&mut self) -> Option<std::process::ExitStatus> {
        self.wait().await
    }
}

/// Result of spawning a game process with optional Windows sandbox resources.
pub(super) struct SpawnedGame {
    pub pid: u32,
    pub child: LaunchedChild,
    pub sandbox_job: Option<SandboxJob>,
    pub process_job: Option<process::ProcessJob>,
    pub firewall: Option<SandboxFirewallGuard>,
    pub elevated: bool,
}

fn program_basename_lower(program: &str) -> String {
    program
        .trim()
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn is_uri_target(raw: &str) -> bool {
    let s = raw.trim().trim_matches('"');
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("shell:") {
        return true;
    }
    let Some((scheme, _)) = s.split_once("://") else {
        return false;
    };
    scheme.len() >= 2
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn is_shell_link_file(raw: &str) -> bool {
    let lower = raw.trim().trim_matches('"').to_ascii_lowercase();
    lower.ends_with(".lnk") || lower.ends_with(".url")
}

/// Detect whether `command` or `has_watch` represents an external launcher
/// hand-off, shell link, or URI dispatcher on Windows that cannot be tracked or
/// safely isolated inside `irori-sandbox`.
pub(super) fn detect_external_launcher_on(
    is_windows: bool,
    has_watch: bool,
    command: &CommandSpec,
) -> Option<String> {
    if !is_windows {
        return None;
    }
    let program = command.program.to_string_lossy();
    let trimmed_program = program.trim().trim_matches('"');
    if is_uri_target(trimmed_program) || is_shell_link_file(trimmed_program) {
        return Some(trimmed_program.to_string());
    }

    let args: Vec<String> = command
        .expanded_args()
        .into_iter()
        .chain(command.raw_args.iter().cloned())
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let basename = program_basename_lower(trimmed_program);

    if matches!(basename.as_str(), "rundll32.exe" | "rundll32") {
        let dispatches_shell = args.iter().any(|a| {
            let lower = a.to_ascii_lowercase();
            lower.contains("shellexec_rundll")
                || lower.contains("fileprotocolhandler")
                || is_uri_target(a)
                || is_shell_link_file(a)
        });
        if dispatches_shell {
            let detail = args
                .iter()
                .find(|a| {
                    let lower = a.to_ascii_lowercase();
                    !lower.contains("shellexec_rundll")
                        && !lower.contains("fileprotocolhandler")
                        && !a.trim().is_empty()
                })
                .cloned()
                .unwrap_or_else(|| format!("{trimmed_program} ShellExec_RunDLL"));
            return Some(detail);
        }
    }

    if matches!(basename.as_str(), "cmd.exe" | "cmd") {
        for (idx, arg) in args.iter().enumerate() {
            if matches!(arg.trim().to_ascii_lowercase().as_str(), "/c" | "/k")
                && let Some(next) = args.get(idx + 1)
                && next.trim().eq_ignore_ascii_case("start")
            {
                let target = args
                    .iter()
                    .skip(idx + 2)
                    .find(|a| !a.starts_with('/') && !a.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("{trimmed_program} /c start"));
                return Some(target);
            }
        }
    }

    if matches!(basename.as_str(), "explorer.exe" | "explorer")
        && let Some(target) = args
            .iter()
            .find(|a| is_uri_target(a) || is_shell_link_file(a))
    {
        return Some(target.clone());
    }

    if has_watch {
        return Some(trimmed_program.to_string());
    }

    None
}

pub(super) fn detect_external_launcher(has_watch: bool, command: &CommandSpec) -> Option<String> {
    detect_external_launcher_on(cfg!(windows), has_watch, command)
}

/// Determine how a Windows launch routes a resolved [`SandboxSettings`]:
/// `no_home == true` uses the restricted `irori-sandbox` local account,
/// `no_network == true && no_home == false` runs as the normal user with
/// per-executable WFP blocking, and non-Windows hosts return `Disabled`.
#[cfg(any(windows, test))]
pub(super) fn windows_launch_route(
    is_windows: bool,
    sandbox: Option<SandboxSettings>,
) -> WindowsSandboxMode {
    if !is_windows {
        return WindowsSandboxMode::Disabled;
    }
    sandbox.map_or(
        WindowsSandboxMode::Disabled,
        WindowsSandboxMode::from_settings,
    )
}

/// Whether `sandbox` runs the game inside an isolated account/namespace
/// (Linux bubblewrap or Windows `irori-sandbox` when `no_home` is on).
pub(super) fn uses_sandbox_account(sandbox: Option<SandboxSettings>) -> bool {
    sandbox.is_some_and(|s| !cfg!(windows) || s.no_home)
}

/// Fail early on Windows before running scripts/mods if the sandbox account or
/// credentials are missing, so the UI can offer 1-click setup immediately.
/// Only applies when home isolation (`noHome`) requires `irori-sandbox`.
pub(super) async fn preflight_windows_sandbox(
    backend: &Backend,
    sandbox: Option<SandboxSettings>,
) -> Result<()> {
    #[cfg(windows)]
    if windows_launch_route(true, sandbox).uses_sandbox_account() {
        use crate::WindowsSandboxStatus;
        match backend.hw.windows_sandbox_status().await {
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

/// Spawn `command` normally, normally with per-executable WFP blocking, or
/// inside the Windows restricted user sandbox (`irori-sandbox`).
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub(super) async fn spawn_game(
    backend: &Backend,
    id: &GameId,
    game: &GameInfo,
    sandbox: Option<SandboxSettings>,
    has_watch: bool,
    track_tree: bool,
    command: &CommandSpec,
    log_file: &Path,
    disable_logs: bool,
) -> Result<SpawnedGame> {
    if sandbox.is_some()
        && let Some(detail) = detect_external_launcher(has_watch, command)
    {
        return Err(SandboxUnavailable {
            problem: SandboxProblem::ExternalLauncher { detail },
        }
        .into());
    }

    #[cfg(windows)]
    let app_firewall: Option<SandboxFirewallGuard> = match windows_launch_route(true, sandbox) {
        mode @ WindowsSandboxMode::RestrictedAccount { .. } => {
            if mode.clears_app_firewall_on_launch() {
                backend
                    .hw
                    .clear_windows_app_firewall_for_unblocked_launch(id, command)
                    .await?;
            }
            if let Some(sb) = sandbox {
                let prepared = backend
                    .hw
                    .prepare_windows_sandbox_for_launch(id, game, sb)
                    .await?;
                super::log::append_log(log_file, &prepared.note);
                let log_path = (!disable_logs).then_some(log_file);
                let (pid, sb_child, job) =
                    match crate::windows_sandbox::spawn_sandboxed(command, &prepared, log_path) {
                        Ok(spawned) => spawned,
                        Err(err) => {
                            cleanup_firewall(prepared.firewall, log_file).await;
                            return Err(err);
                        }
                    };
                return Ok(SpawnedGame {
                    pid,
                    child: LaunchedChild::WindowsSandbox(sb_child),
                    sandbox_job: Some(job),
                    process_job: None,
                    firewall: prepared.firewall,
                    elevated: false,
                });
            }
            None
        }
        WindowsSandboxMode::NormalUserAppFirewall => {
            let prepared = backend
                .hw
                .prepare_windows_app_firewall_for_launch(id, command)
                .await?;
            super::log::append_log(log_file, &prepared.note);
            Some(prepared.firewall)
        }
        WindowsSandboxMode::Disabled => {
            backend
                .hw
                .clear_windows_app_firewall_for_unblocked_launch(id, command)
                .await?;
            None
        }
    };
    #[cfg(not(windows))]
    let app_firewall: Option<SandboxFirewallGuard> = {
        let _ = (backend, id, game, sandbox, disable_logs);
        None
    };

    match process::spawn(command, Some(log_file)) {
        Ok(child) => match child.id().context("game exited immediately") {
            Ok(pid) => {
                let process_job = track_tree
                    .then(|| process::ProcessJob::attach_child(&child))
                    .flatten();
                Ok(SpawnedGame {
                    pid,
                    child: LaunchedChild::Regular(Box::new(child)),
                    sandbox_job: None,
                    process_job,
                    firewall: app_firewall,
                    elevated: false,
                })
            }
            Err(err) => {
                cleanup_firewall(app_firewall, log_file).await;
                Err(err)
            }
        },
        #[cfg(windows)]
        Err(err) if super::windows_elevate::is_elevation_required(&err) => {
            super::log::append_log(
                log_file,
                &super::windows_elevate::elevation_log_note(command),
            );
            match super::windows_elevate::spawn_elevated_game(command).await {
                Ok(elevated) => Ok(SpawnedGame {
                    pid: elevated.id(),
                    child: LaunchedChild::WindowsElevated(elevated),
                    sandbox_job: None,
                    process_job: None,
                    firewall: app_firewall,
                    elevated: true,
                }),
                Err(elev_err) => {
                    if super::LaunchCancelled::of(&elev_err) {
                        super::log::append_log(
                            log_file,
                            "Windows' permission prompt was declined; launch cancelled.\n",
                        );
                    }
                    cleanup_firewall(app_firewall, log_file).await;
                    Err(elev_err)
                }
            }
        }
        Err(err) => {
            cleanup_firewall(app_firewall, log_file).await;
            Err(err)
        }
    }
}

/// Explicitly release an active Windows sandbox firewall guard after session exit.
pub(super) async fn cleanup_firewall(firewall: Option<SandboxFirewallGuard>, log_file: &Path) {
    if let Some(fw) = firewall {
        let ended = irori_core::task::spawn_blocking(move || fw.end()).await;
        if let Ok(Err(e)) = ended {
            tracing::warn!("sandbox firewall cleanup: {e:#}");
            super::log::append_log(log_file, &format!("\n{e:#}\n"));
        }
    }
}
