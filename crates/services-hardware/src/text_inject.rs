//! [`HardwareService`] entry points for in-game On-Screen Keyboard key injection.

use anyhow::Result;
pub use irori_platform::text_inject::*;

use crate::HardwareService;

impl HardwareService {
    /// Whether this host/session supports the floating Live Overlay in-game OSK
    /// with `EVIOCGRAB` controller isolation. When `false`, Irori uses Compose &
    /// Send automatically.
    pub fn supports_live_game_osk(&self) -> bool {
        irori_platform::text_inject::supports_live_game_osk()
    }

    /// Inject `key` into the currently focused game window.
    pub async fn inject_game_key(&self, key: InjectedKey) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::text_inject::inject(key).await
    }
}
