//! [`Backend`] entry points for raising and minimizing running game windows.

use anyhow::Result;
use irori_core::GameId;
pub use irori_platform::game_window::*;

use crate::Backend;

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
    pub async fn minimize_game_window(&self, id: &GameId) -> Result<Minimized> {
        let game = self
            .game_process(id)
            .ok_or_else(|| anyhow::anyhow!("The game isn't running"))?;
        irori_platform::game_window::minimize(game).await
    }
}
