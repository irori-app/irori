//! User-scope Flatpak (Flathub) installs on Linux for emulators that do not
//! ship distro-independent portable Linux binaries (such as Dolphin, ScummVM,
//! GZDoom, MAME, M64Py, DeSmuME, and Ryujinx).
//!
//! Uses `--user` exclusively so installs never prompt for root or polkit
//! elevation, and records installed app IDs in [`crate::state::EngineState`]
//! so Irori only offers to uninstall Flatpaks it installed itself.

#[cfg(target_os = "linux")]
use anyhow::Context as _;
use anyhow::{Result, bail};
use irori_core::OpContext;

use crate::manifest::EngineManifest;

/// Official Flathub repository descriptor added to the user installation.
pub const FLATHUB_REPO_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

/// Whether the `flatpak` CLI is available on this host. Cached after the first
/// lookup because `PATH` does not change mid-session.
pub fn is_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(|| which::which("flatpak").is_ok())
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Validate a Flatpak application ID before passing it to `flatpak`.
pub fn is_valid_app_id(app_id: &str) -> bool {
    !app_id.is_empty()
        && !app_id.starts_with('-')
        && app_id.contains('.')
        && app_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Arguments for ensuring the user-level `flathub` remote exists.
pub fn remote_add_args() -> [&'static str; 5] {
    [
        "remote-add",
        "--user",
        "--if-not-exists",
        "flathub",
        FLATHUB_REPO_URL,
    ]
}

/// Arguments for installing `app_id` from Flathub into the user installation.
pub fn install_args(app_id: &str) -> [&str; 6] {
    [
        "install",
        "--user",
        "-y",
        "--noninteractive",
        "flathub",
        app_id,
    ]
}

/// Arguments for uninstalling `app_id` from the user installation.
pub fn uninstall_args(app_id: &str) -> [&str; 5] {
    ["uninstall", "--user", "-y", "--noninteractive", app_id]
}

/// Arguments for updating `app_id` in the user installation.
pub fn update_args(app_id: &str) -> [&str; 5] {
    ["update", "--user", "-y", "--noninteractive", app_id]
}

/// Extract a percentage (`0.0..=100.0`) from a line of `flatpak` output.
pub fn parse_progress_percent(chunk: &str) -> Option<f32> {
    let pct_idx = chunk.rfind('%')?;
    let prefix = chunk.get(..pct_idx)?;
    let digits_start = prefix
        .rfind(|c: char| !c.is_ascii_digit() && c != '.')
        .map_or(0, |i| i + 1);
    let num = prefix.get(digits_start..)?.trim();
    if num.is_empty() {
        return None;
    }
    let parsed: f32 = num.parse().ok()?;
    (0.0..=100.0).contains(&parsed).then_some(parsed)
}

/// Install `app_id` from Flathub into the current user's Flatpak installation.
/// Returns `Ok(true)` when installed, `Ok(false)` when cancelled.
pub async fn install(manifest: &EngineManifest, app_id: &str, ctx: &OpContext) -> Result<bool> {
    if !is_valid_app_id(app_id) {
        bail!("invalid Flatpak application ID: {app_id}");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (manifest, ctx);
        bail!("Flathub installs are only supported on Linux");
    }
    #[cfg(target_os = "linux")]
    {
        use tokio::io::AsyncReadExt as _;
        use tokio::process::Command;

        if !is_available() {
            bail!("Flatpak is not installed on this computer");
        }
        if ctx.cancel.is_cancelled() {
            return Ok(false);
        }

        (ctx.step)("Setting up Flathub…");
        let mut remote_cmd = Command::new("flatpak");
        remote_cmd
            .args(remote_add_args())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let remote_child = remote_cmd
            .spawn()
            .context("Could not start flatpak to configure Flathub")?;
        let remote_out = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                return Ok(false);
            }
            out = remote_child.wait_with_output() => {
                out.context("Failed while configuring Flathub remote")?
            }
        };
        if !remote_out.status.success() {
            let err = String::from_utf8_lossy(&remote_out.stderr)
                .trim()
                .to_string();
            bail!(
                "Could not configure Flathub remote: {}",
                if err.is_empty() {
                    remote_out.status.to_string()
                } else {
                    err
                }
            );
        }

        let step_msg = format!("Installing {} from Flathub…", manifest.name);
        (ctx.step)(&step_msg);
        let mut cmd = Command::new("flatpak");
        cmd.args(install_args(app_id))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Could not start flatpak to install {}", manifest.name))?;

        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let progress = ctx.progress.clone();
        let stdout_task = irori_core::task::spawn(async move {
            let mut buf = [0u8; 512];
            let mut captured = String::new();
            if let Some(out) = stdout.as_mut() {
                while let Ok(n) = out.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(buf.get(..n).unwrap_or_default());
                    if let Some(pct) = parse_progress_percent(&text) {
                        progress(irori_core::InstallProgress {
                            percent: Some(pct),
                            ..Default::default()
                        });
                    }
                    if captured.len() < 4096 {
                        captured.push_str(&text);
                    }
                }
            }
            captured
        });
        let stderr_task = irori_core::task::spawn(async move {
            let mut buf = Vec::new();
            if let Some(err) = stderr.as_mut() {
                let mut tmp = [0u8; 512];
                while let Ok(n) = err.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    let take = n.min(4096usize.saturating_sub(buf.len()));
                    buf.extend_from_slice(tmp.get(..take).unwrap_or_default());
                }
            }
            String::from_utf8_lossy(&buf).trim().to_string()
        });

        let status = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                stdout_task.abort();
                stderr_task.abort();
                return Ok(false);
            }
            status = child.wait() => {
                status.with_context(|| format!("Flatpak install of {} failed", manifest.name))?
            }
        };
        let _ = stdout_task.await;
        let stderr_text = stderr_task.await.unwrap_or_default();
        if !status.success() {
            bail!(
                "Flathub install of {} failed: {}",
                manifest.name,
                if stderr_text.is_empty() {
                    status.to_string()
                } else {
                    stderr_text
                }
            );
        }

        let app_id_owned = app_id.to_string();
        irori_core::task::spawn_blocking(move || {
            crate::state::update(|s| {
                s.managed_flatpaks.insert(app_id_owned);
            })
        })
        .await
        .context("recording Flatpak install")??;
        Ok(true)
    }
}

/// Update a user-scope Flatpak (`flatpak update --user -y --noninteractive <app_id>`).
/// Returns `Ok(true)` when updated, `Ok(false)` when cancelled.
pub async fn update(app_id: &str, name: &str, ctx: &OpContext) -> Result<bool> {
    if !is_valid_app_id(app_id) {
        bail!("invalid Flatpak application ID: {app_id}");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (name, ctx);
        bail!("Flathub updates are only supported on Linux");
    }
    #[cfg(target_os = "linux")]
    {
        use tokio::io::AsyncReadExt as _;
        use tokio::process::Command;

        if !is_available() {
            bail!("Flatpak is not installed on this computer");
        }
        if ctx.cancel.is_cancelled() {
            return Ok(false);
        }

        let step_msg = format!("Updating {name} from Flathub…");
        (ctx.step)(&step_msg);
        let mut cmd = Command::new("flatpak");
        cmd.args(update_args(app_id))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Could not start flatpak to update {name}"))?;

        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let progress = ctx.progress.clone();
        let stdout_task = irori_core::task::spawn(async move {
            let mut buf = [0u8; 512];
            if let Some(out) = stdout.as_mut() {
                while let Ok(n) = out.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(buf.get(..n).unwrap_or_default());
                    if let Some(pct) = parse_progress_percent(&text) {
                        progress(irori_core::InstallProgress {
                            percent: Some(pct),
                            ..Default::default()
                        });
                    }
                }
            }
        });
        let stderr_task = irori_core::task::spawn(async move {
            let mut buf = Vec::new();
            if let Some(err) = stderr.as_mut() {
                let mut tmp = [0u8; 512];
                while let Ok(n) = err.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    let take = n.min(4096usize.saturating_sub(buf.len()));
                    buf.extend_from_slice(tmp.get(..take).unwrap_or_default());
                }
            }
            String::from_utf8_lossy(&buf).trim().to_string()
        });

        let status = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                stdout_task.abort();
                stderr_task.abort();
                return Ok(false);
            }
            status = child.wait() => {
                status.with_context(|| format!("Flatpak update of {name} failed"))?
            }
        };
        let _ = stdout_task.await;
        let stderr_text = stderr_task.await.unwrap_or_default();
        if !status.success() {
            bail!(
                "Flathub update of {name} failed: {}",
                if stderr_text.is_empty() {
                    status.to_string()
                } else {
                    stderr_text
                }
            );
        }
        Ok(true)
    }
}

/// Uninstall a user-scope Flatpak that Irori installed.
pub async fn uninstall(engine: &str, app_id: &str) -> Result<()> {
    if !is_valid_app_id(app_id) {
        bail!("invalid Flatpak application ID: {app_id}");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = engine;
        bail!("Flathub uninstalls are only supported on Linux");
    }
    #[cfg(target_os = "linux")]
    {
        use tokio::process::Command;

        if !is_available() {
            bail!("Flatpak is not installed on this computer");
        }
        let output = Command::new("flatpak")
            .args(uninstall_args(app_id))
            .stdin(std::process::Stdio::null())
            .output()
            .await
            .context("Could not start flatpak to uninstall emulator")?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            bail!(
                "Could not uninstall {app_id}: {}",
                if err.is_empty() {
                    output.status.to_string()
                } else {
                    err
                }
            );
        }
        let engine_owned = engine.to_string();
        let app_id_owned = app_id.to_string();
        irori_core::task::spawn_blocking(move || {
            crate::state::update(|s| {
                s.managed_flatpaks.remove(&app_id_owned);
                if s.preferred.get(&engine_owned).map(String::as_str) == Some("flatpak") {
                    s.preferred.remove(&engine_owned);
                }
            })
        })
        .await
        .context("updating engine state after Flatpak uninstall")??;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_flatpak_app_ids() {
        assert!(is_valid_app_id("org.DolphinEmu.dolphin-emu"));
        assert!(is_valid_app_id("io.github.ryubing.Ryujinx"));
        assert!(is_valid_app_id("net.sourceforge.m64py.M64Py"));
        assert!(!is_valid_app_id(""));
        assert!(!is_valid_app_id("--system"));
        assert!(!is_valid_app_id("no_dots"));
        assert!(!is_valid_app_id("org.bad id"));
    }

    #[test]
    fn builds_user_scope_flatpak_commands() {
        assert_eq!(
            remote_add_args(),
            [
                "remote-add",
                "--user",
                "--if-not-exists",
                "flathub",
                FLATHUB_REPO_URL,
            ]
        );
        assert_eq!(
            install_args("org.zdoom.GZDoom"),
            [
                "install",
                "--user",
                "-y",
                "--noninteractive",
                "flathub",
                "org.zdoom.GZDoom",
            ]
        );
        assert_eq!(
            uninstall_args("org.zdoom.GZDoom"),
            [
                "uninstall",
                "--user",
                "-y",
                "--noninteractive",
                "org.zdoom.GZDoom",
            ]
        );
        assert_eq!(
            update_args("org.zdoom.GZDoom"),
            [
                "update",
                "--user",
                "-y",
                "--noninteractive",
                "org.zdoom.GZDoom",
            ]
        );
    }

    #[test]
    fn parses_flatpak_progress_percentages() {
        assert_eq!(parse_progress_percent("Installing 1/2… 42%"), Some(42.0));
        assert_eq!(parse_progress_percent("100%"), Some(100.0));
        assert_eq!(
            parse_progress_percent("Downloading 7.5%  5.2 MB/s"),
            Some(7.5)
        );
        assert_eq!(parse_progress_percent("No progress here"), None);
        assert_eq!(parse_progress_percent("150%"), None);
    }
}
