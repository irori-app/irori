//! Non-Linux media player bridge (graceful no-op watcher with macOS Music/Spotify controls).

use anyhow::Result;

use crate::Backend;

pub(super) async fn watch(_backend: Backend) {}

pub(super) async fn play_pause(_id: &str, _backend: &Backend) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core::process::run(
            &irori_core::process::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to playpause"]),
            irori_core::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn next(_id: &str, _backend: &Backend) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core::process::run(
            &irori_core::process::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to next track"]),
            irori_core::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn previous(_id: &str, _backend: &Backend) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core::process::run(
            &irori_core::process::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to previous track"]),
            irori_core::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn set_volume(_id: &str, _volume: f64, _backend: &Backend) -> Result<()> {
    Ok(())
}
