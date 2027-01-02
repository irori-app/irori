//! Helper process spawning utilities shared across UI and feature crates.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;

use anyhow::{Context as _, Result};
use tokio::process::{Child, Command};

/// Environment variable disabling WebKitGTK's DMA-BUF renderer on Linux.
#[cfg(any(target_os = "linux", test))]
const WEBKIT_DMABUF_ENV: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Whether `spawn_sign_in_helper` should inject `WEBKIT_DISABLE_DMABUF_RENDERER=1`
/// for `irori-sign-in` on Linux. Respects any explicit value already set in the
/// parent environment (for example `0` when debugging GPU rendering).
#[cfg(any(target_os = "linux", test))]
fn should_inject_webkit_dmabuf_disable(existing: Option<&OsStr>) -> bool {
    existing.is_none()
}

/// Start the `irori-sign-in` helper process with piped stdout/stderr, optional
/// piped stdin, hidden Windows console, and `kill_on_drop(true)`.
///
/// On Linux, disables WebKitGTK's DMA-BUF renderer by default (unless the user
/// explicitly set `WEBKIT_DISABLE_DMABUF_RENDERER`) to prevent blank grey
/// WebKitGTK windows on X11/Wayland driver combinations where DMA-BUF sharing
/// fails silently.
pub fn spawn_sign_in_helper(program: &Path, args: &[OsString], pipe_stdin: bool) -> Result<Child> {
    let mut command = Command::new(program);
    irori_core::cmd_spec::hide_console(command.as_std_mut());
    #[cfg(target_os = "linux")]
    if should_inject_webkit_dmabuf_disable(std::env::var_os(WEBKIT_DMABUF_ENV).as_deref()) {
        command.env(WEBKIT_DMABUF_ENV, "1");
    }
    command
        .args(args)
        .stdin(if pipe_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    irori_core_io::process::spawn_command(&mut command)
        .with_context(|| format!("starting {}", program.display()))
}

/// Start an external short audio player (`aplay`, `paplay`, `pw-play`, `afplay`)
/// with null stdio and `kill_on_drop(true)` for cancellable intro playback.
pub fn spawn_audio_player(program: &Path, audio_path: &Path) -> std::io::Result<Child> {
    let mut cmd = Command::new(program);
    irori_core::cmd_spec::hide_console(cmd.as_std_mut());
    if program.file_name().is_some_and(|name| name == "aplay") {
        cmd.arg("-q");
    }
    cmd.arg(audio_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    cmd.spawn()
}

/// Reveal `path` in macOS Finder (`open -R`) without blocking the caller or
/// leaving zombie children behind.
pub fn reveal_in_finder(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || child.wait());
        })
}

/// Write live MangoHud preview configs and spawn `vkcube` with MangoHud
/// pointing at those files.
pub async fn spawn_vkcube_preview(
    vkcube_path: &Path,
    conf_path: &Path,
    presets_path: &Path,
    conf_body: &str,
    presets_body: &str,
) -> Result<Child, String> {
    irori_core_io::live_file::write_config_live(presets_path, presets_body)
        .await
        .map_err(|e| e.to_string())?;
    irori_core_io::live_file::write_config_live(conf_path, conf_body)
        .await
        .map_err(|e| e.to_string())?;
    Command::new(vkcube_path)
        .env("MANGOHUD", "1")
        .env("MANGOHUD_CONFIGFILE", conf_path)
        .env("MANGOHUD_PRESETSFILE", presets_path)
        .env_remove("MANGOHUD_CONFIG")
        .env_remove("DISABLE_MANGOHUD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injects_webkit_dmabuf_disable_only_when_unset() {
        assert!(should_inject_webkit_dmabuf_disable(None));
        assert!(!should_inject_webkit_dmabuf_disable(Some(OsStr::new("0"))));
        assert!(!should_inject_webkit_dmabuf_disable(Some(OsStr::new("1"))));
        assert!(!should_inject_webkit_dmabuf_disable(Some(OsStr::new(""))));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn spawn_sign_in_helper_sets_webkit_dmabuf_renderer_on_linux() {
        use std::os::unix::fs::PermissionsExt as _;
        use tokio::io::AsyncReadExt as _;

        let tmp = tempfile::tempdir().expect("create tempdir");
        let helper = tmp.path().join("fake-irori-sign-in");
        std::fs::write(
            &helper,
            "#!/bin/sh\nprintf '%s' \"${WEBKIT_DISABLE_DMABUF_RENDERER:-}\"\n",
        )
        .expect("write helper");
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755))
            .expect("chmod helper");

        let mut child = spawn_sign_in_helper(&helper, &[], false).expect("spawn helper");
        let mut stdout = child.stdout.take().expect("stdout pipe");
        let mut out = String::new();
        stdout.read_to_string(&mut out).await.expect("read stdout");
        let status = child.wait().await.expect("wait helper");
        assert!(status.success());

        let expected = std::env::var(WEBKIT_DMABUF_ENV).unwrap_or_else(|_| "1".to_string());
        assert_eq!(out, expected);
    }
}
