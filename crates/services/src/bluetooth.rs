//! [`Backend`] entry point for disconnecting Bluetooth controllers.

use anyhow::Result;
pub use irori_platform::bluetooth::*;

use crate::Backend;

impl Backend {
    /// Disconnect the Bluetooth device at `address` (as [`address_of`]
    /// gives it), which turns a controller off.
    pub async fn disconnect_bluetooth(&self, address: &str) -> Result<()> {
        irori_platform::bluetooth::disconnect(address).await
    }
}
