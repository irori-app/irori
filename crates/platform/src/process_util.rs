//! Helper process spawning utilities shared across UI and feature crates.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;

use anyhow::{Context as _, Result};
use tokio::process::{Child, Command};

/// Start the `irori-sign-in` helper process with piped stdout/stderr, optional
/// piped stdin, hidden Windows console, and `kill_on_drop(true)`.
pub fn spawn_sign_in_helper(program: &Path, args: &[OsString], pipe_stdin: bool) -> Result<Child> {
    let mut command = Command::new(program);
    irori_core::cmd_spec::hide_console(command.as_std_mut());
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
