//! Safe async [`Backend`] facade for Gamescope live X11 atoms (overlay plane
//! coordination and live FPS / scaling / tearing controls) and `session.conf`
//! integration toggle (`IRORI_GAMESCOPE_INTEGRATION=1`).

use anyhow::Result;
use irori_core::GameId;

pub use irori_platform::gamescope_atoms::{
    GamescopeFrameGenFeedback, GamescopeLiveState, GamescopeLiveUpdate, GamescopeScalingFilter,
    MAX_DYNAMIC_REFRESH, MAX_FLOW_SCALE, MAX_SHARPNESS, MIN_DYNAMIC_REFRESH, MIN_FLOW_SCALE,
    flow_scale_to_quality, quality_to_flow_scale,
};

use crate::Backend;

impl Backend {
    /// Probe live Gamescope X11 atoms for the active standalone Gamescope
    /// session or for a child Gamescope process wrapping `game`.
    pub async fn gamescope_live_state(&self, game: &GameId) -> GamescopeLiveState {
        let pid = self.running.lock().get(game).map(|g| g.pid);
        self.spawn_blocking(move || irori_platform::gamescope_atoms::probe_live_state(pid))
            .await
            .unwrap_or_default()
    }

    /// Apply one or more live Gamescope X11 atom updates (FPS limit, scaling
    /// filter, sharpness, tearing) and return the refreshed state.
    pub async fn apply_gamescope_live(
        &self,
        game: &GameId,
        update: GamescopeLiveUpdate,
    ) -> Result<GamescopeLiveState> {
        let pid = self.running.lock().get(game).map(|g| g.pid);
        self.spawn_blocking(move || irori_platform::gamescope_atoms::apply_live_update(pid, update))
            .await?
    }

    /// Raise or lower Gamescope's overlay plane (`STEAM_OVERLAY` /
    /// `GAMESCOPE_EXTERNAL_OVERLAY`) on `overlay_window` when running under
    /// `gamescope -e`.
    pub async fn set_gamescope_overlay_active(
        &self,
        game: &GameId,
        overlay_window: Option<u32>,
        active: bool,
    ) -> bool {
        let pid = self.running.lock().get(game).map(|g| g.pid);
        self.spawn_blocking(move || {
            irori_platform::gamescope_atoms::set_overlay_plane(pid, overlay_window, active)
        })
        .await
        .unwrap_or(false)
    }

    /// Whether opt-in `IRORI_GAMESCOPE_INTEGRATION=1` is enabled in `session.conf`.
    pub fn gamescope_integration_enabled(&self) -> bool {
        irori_core_io::session_config::read_gamescope_integration()
    }

    /// Atomically enable or disable opt-in `IRORI_GAMESCOPE_INTEGRATION=1` in
    /// `session.conf` (applies on the next `irori-session` start).
    pub async fn set_gamescope_integration(&self, enabled: bool) -> Result<()> {
        self.spawn_blocking(move || {
            irori_core_io::session_config::write_gamescope_integration(enabled)
        })
        .await?
    }
}
