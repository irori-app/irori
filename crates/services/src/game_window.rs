//! [`Backend`] entry points for raising, minimizing, and managing running windows.

use std::collections::HashSet;

use anyhow::Result;
use irori_core::GameId;
pub use irori_platform::game_window::*;

use crate::Backend;

impl GameWindowSource for Backend {
    fn window_process(&self, id: &GameId) -> Option<crate::audio::GameProcess> {
        if self.isolated {
            return None;
        }
        self.game_process(id)
    }
}

impl Backend {
    /// Bring the running game `id`'s window to the front. Fails when the
    /// game isn't running or the desktop refused.
    pub async fn focus_game_window(&self, id: &GameId) -> Result<Raised> {
        let game = self
            .game_process(id)
            .ok_or_else(|| anyhow::anyhow!("The game isn't running"))?;
        irori_platform::game_window::raise(game).await
    }

    /// Ask the desktop to minimize or park the running game `id`'s window
    /// without closing or freezing the game.
    pub(crate) async fn minimize_game_window(&self, id: &GameId) -> Result<Minimized> {
        let game = self
            .game_process(id)
            .ok_or_else(|| anyhow::anyhow!("The game isn't running"))?;
        irori_platform::game_window::minimize(game).await
    }

    /// Process IDs known to belong to currently running Irori-launched games
    /// (for accurate Open Windows deduplication in Quick Access).
    pub fn running_game_pids(&self) -> HashSet<u32> {
        let mut pids = HashSet::new();
        for id in self.running_games() {
            if let Some(gp) = self.game_process(&id) {
                pids.insert(gp.pid);
                pids.extend(gp.extra_pids.iter().copied());
                #[cfg(windows)]
                if let Some(handoff) = &gp.handoff {
                    pids.extend(handoff.pids());
                }
            }
        }
        pids
    }

    /// List visible open windows on the host desktop/session (excluding Irori
    /// itself). Returns an empty list in isolated test backends.
    pub async fn list_open_windows(&self) -> Vec<OpenWindow> {
        if self.isolated {
            return Vec::new();
        }
        irori_platform::game_window::list_open().await
    }

    /// Bring an open desktop window to the foreground.
    pub async fn focus_open_window(&self, id: &WindowRef) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::game_window::focus_open(id).await
    }

    /// Politely request an open desktop window to close.
    pub async fn close_open_window(&self, id: &WindowRef) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::game_window::close_open(id).await
    }
}
