//! [`HardwareService`] entry points for the native media mini-player service.

use anyhow::Result;
pub use irori_platform::now_playing::*;

use crate::HardwareService;

impl HardwareService {
    /// Latest system media player snapshot (lock-protected, safe in `render`).
    pub fn now_playing(&self) -> NowPlayingState {
        self.now_playing.snapshot()
    }

    /// Start the event-driven background media watcher and probe `ytm-rs`.
    pub fn start_now_playing_watcher(&self) {
        let svc = self.now_playing.clone();
        let bus = self.bus.clone();
        self.spawn(async move {
            svc.watch(bus).await;
        });
    }

    /// Toggle play/pause on the active media player.
    pub async fn now_playing_play_pause(&self) -> Result<()> {
        self.now_playing.play_pause(&self.bus).await
    }

    /// Skip to the next track on the active media player.
    pub async fn now_playing_next(&self) -> Result<()> {
        self.now_playing.next(&self.bus).await
    }

    /// Go to the previous track on the active media player.
    pub async fn now_playing_previous(&self) -> Result<()> {
        self.now_playing.previous(&self.bus).await
    }

    /// Adjust the active media player's own volume by `delta_percent`
    /// (independent of system and game audio).
    pub async fn now_playing_step_volume(&self, delta_percent: i32) -> Result<()> {
        self.now_playing.step_volume(&self.bus, delta_percent).await
    }

    /// Cycle to the next discovered media player.
    pub fn now_playing_cycle_player(&self) {
        self.now_playing.cycle_player(&self.bus);
    }

    /// Launch `ytm-rs` (lightweight Rust YouTube Music client) in the background
    /// if installed on `PATH`.
    pub async fn launch_ytm_rs(&self) -> Result<()> {
        let program = irori_core_io::host::find_program("ytm-rs")
            .await
            .ok_or_else(|| anyhow::anyhow!("ytm-rs is not installed"))?;
        let spec = irori_core_io::host::command(irori_core::CommandSpec::new(program));
        drop(irori_core_io::process::spawn(&spec, None)?);
        Ok(())
    }
}
