//! Non-Linux media player bridge (graceful no-op watcher with macOS Music/Spotify controls).

use std::sync::Arc;

use anyhow::Result;
use irori_core::EventBus;

use super::NowPlayingService;

pub(super) async fn watch(_service: Arc<NowPlayingService>, _bus: EventBus) {}

pub(super) async fn play_pause(
    _id: &str,
    _service: &Arc<NowPlayingService>,
    _bus: &EventBus,
) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core_io::process::run(
            &irori_core::cmd_spec::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to playpause"]),
            irori_core_io::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn next(
    _id: &str,
    _service: &Arc<NowPlayingService>,
    _bus: &EventBus,
) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core_io::process::run(
            &irori_core::cmd_spec::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to next track"]),
            irori_core_io::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn previous(
    _id: &str,
    _service: &Arc<NowPlayingService>,
    _bus: &EventBus,
) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = irori_core_io::process::run(
            &irori_core::cmd_spec::CommandSpec::new("/usr/bin/osascript")
                .args(["-e", "tell application \"Music\" to previous track"]),
            irori_core_io::process::RunOptions::default(),
        )
        .await;
    }
    Ok(())
}

pub(super) async fn set_volume(
    _id: &str,
    _volume: f64,
    _service: &Arc<NowPlayingService>,
    _bus: &EventBus,
) -> Result<()> {
    Ok(())
}
