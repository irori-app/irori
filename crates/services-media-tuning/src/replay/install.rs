//! One-click user-scope Flatpak installation for `gpu-screen-recorder`.
//!
//! Installs `com.dec05eba.gpu_screen_recorder` from Flathub under `--user`
//! scope (no root password, no external browser), automatically ensuring the
//! `flathub` user remote exists first. Works both on native Linux and inside
//! Irori's Flatpak sandbox via `irori_core_io::host::command`.

use std::sync::OnceLock;

use anyhow::{Result, bail};
use irori_core::cmd_spec::CancellationToken;

use crate::Svc;
use crate::replay::FLATPAK_ID;

/// Official Flathub `.flatpakrepo` descriptor (domain already documented in `SECURITY.md`).
pub const FLATHUB_REPO_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

static CAN_INSTALL_FLATPAK: OnceLock<bool> = OnceLock::new();

/// Whether `flatpak` is available on this Linux host for 1-click user-scope
/// installation of `gpu-screen-recorder`. Cached after the first probe.
pub fn can_install_flatpak() -> bool {
    *CAN_INSTALL_FLATPAK.get_or_init(detect_flatpak_available)
}

#[cfg(target_os = "linux")]
fn detect_flatpak_available() -> bool {
    if irori_core_io::host::is_flatpak() {
        return true;
    }
    which::which("flatpak").is_ok()
}

#[cfg(not(target_os = "linux"))]
fn detect_flatpak_available() -> bool {
    false
}

/// Install `com.dec05eba.gpu_screen_recorder` in `--user` Flatpak scope without
/// prompting or requiring elevated privileges.
pub async fn install_recorder_flatpak() -> Result<()> {
    let _ = install_recorder_flatpak_with_progress(CancellationToken::new(), |_| {}).await?;
    Ok(())
}

/// Install `com.dec05eba.gpu_screen_recorder` in `--user` Flatpak scope,
/// streaming trimmed progress lines to `on_progress` and honouring `cancel`.
/// Returns `Ok(true)` when installed, `Ok(false)` when cancelled.
pub async fn install_recorder_flatpak_with_progress(
    cancel: CancellationToken,
    on_progress: impl Fn(&str) + Send + Sync + 'static,
) -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        use std::sync::Arc;

        use anyhow::Context as _;
        use irori_core::cmd_spec::CommandSpec;
        use irori_core_io::process::{self, RunOptions};

        let on_progress = Arc::new(on_progress);
        on_progress("Checking Flathub remote...");

        let add_remote = irori_core_io::host::command(CommandSpec::new("flatpak").args([
            "remote-add",
            "--user",
            "--if-not-exists",
            "flathub",
            FLATHUB_REPO_URL,
        ]));
        let remote_out = process::run(&add_remote, RunOptions::default().cancel(cancel.clone()))
            .await
            .context("Could not run flatpak remote-add")?;
        if cancel.is_cancelled() {
            return Ok(false);
        }
        if !remote_out.success() {
            bail!(
                "{}",
                last_output_line(&remote_out.stderr, &remote_out.stdout)
                    .unwrap_or("flatpak remote-add failed")
            );
        }

        on_progress("Downloading gpu-screen-recorder...");
        let cb = on_progress.clone();
        let install = irori_core_io::host::command(CommandSpec::new("flatpak").args([
            "install",
            "--user",
            "--noninteractive",
            "--assumeyes",
            "flathub",
            FLATPAK_ID,
        ]));
        let options = RunOptions::default()
            .cancel(cancel.clone())
            .on_line(move |_, line| {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    cb(trimmed);
                }
            });
        let install_out = process::run(&install, options)
            .await
            .context("Could not run flatpak install")?;
        if cancel.is_cancelled() {
            return Ok(false);
        }
        if install_out.success() {
            return Ok(true);
        }
        bail!(
            "{}",
            last_output_line(&install_out.stderr, &install_out.stdout)
                .unwrap_or("flatpak install failed")
        );
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (FLATPAK_ID, FLATHUB_REPO_URL, cancel, on_progress);
        bail!("gpu-screen-recorder Flatpak installation is only supported on Linux");
    }
}

#[cfg(target_os = "linux")]
fn last_output_line<'a>(stderr: &'a str, stdout: &'a str) -> Option<&'a str> {
    stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .or_else(|| {
            stdout
                .lines()
                .rev()
                .map(str::trim)
                .find(|line| !line.is_empty())
        })
}

impl Svc {
    /// Whether this host can install `gpu-screen-recorder` via Flatpak in one click.
    pub fn can_install_replay_flatpak(&self) -> bool {
        can_install_flatpak()
    }

    /// Install `gpu-screen-recorder` from Flathub in user scope.
    pub async fn install_replay_recorder(&self) -> Result<()> {
        install_recorder_flatpak().await
    }

    /// Install `gpu-screen-recorder` from Flathub in user scope with progress
    /// updates and cancellation. Returns `Ok(true)` if installed or `Ok(false)`
    /// if cancelled.
    pub async fn install_replay_recorder_with_progress(
        &self,
        cancel: CancellationToken,
        on_progress: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<bool> {
        install_recorder_flatpak_with_progress(cancel, on_progress).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flathub_repo_url_uses_https_flathub() {
        assert_eq!(
            FLATHUB_REPO_URL,
            "https://dl.flathub.org/repo/flathub.flatpakrepo"
        );
        assert_eq!(FLATPAK_ID, "com.dec05eba.gpu_screen_recorder");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn picks_last_non_empty_stderr_line_before_stdout() {
        assert_eq!(
            last_output_line("warn\nerror: network unreachable\n  \n", "ok"),
            Some("error: network unreachable")
        );
        assert_eq!(last_output_line("   \n", "fallback\n"), Some("fallback"));
        assert_eq!(last_output_line("", ""), None);
    }
}
