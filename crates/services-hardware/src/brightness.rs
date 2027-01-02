//! [`HardwareService`] entry points for built-in panel backlight brightness.

use anyhow::Result;
pub use irori_platform::brightness::*;

use crate::HardwareService;

impl HardwareService {
    /// The built-in panel's brightness in percent; `None` without a backlight.
    pub async fn brightness(&self) -> Option<Brightness> {
        if self.isolated {
            return None;
        }
        irori_platform::brightness::read().await
    }

    /// Set the panel's brightness (5 to 100%); returns the level applied.
    pub async fn set_brightness(&self, percent: u8) -> Result<u8> {
        if self.isolated {
            return Ok(percent.clamp(MIN_BRIGHTNESS_PERCENT, 100));
        }
        irori_platform::brightness::write(percent).await
    }
}
