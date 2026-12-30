//! [`HardwareService`] entry points for Bluetooth management and controller disconnect.

use anyhow::Result;
pub use irori_platform::bluetooth::*;

use crate::HardwareService;

impl HardwareService {
    /// Disconnect the Bluetooth device at `address` (as [`address_of`]
    /// gives it), which turns a controller off.
    pub async fn disconnect_bluetooth(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::disconnect(address).await
    }

    /// Current Bluetooth adapter state and paired/nearby devices.
    pub async fn bluetooth_status(&self) -> BluetoothStatus {
        if self.isolated {
            return BluetoothStatus::default();
        }
        irori_platform::bluetooth::status().await
    }

    /// Power the Bluetooth adapter on or off (Linux BlueZ).
    pub async fn bluetooth_set_powered(&self, powered: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::set_powered(powered).await
    }

    /// Start or stop on-demand Bluetooth discovery (Linux BlueZ; caller must
    /// stop discovery when closing the Bluetooth sheet to keep 0% idle CPU).
    pub async fn bluetooth_set_discovery(&self, discovering: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::set_discovery(discovering).await
    }

    /// Connect to a paired Bluetooth device by address (Linux BlueZ).
    pub async fn bluetooth_connect(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::connect(address).await
    }

    /// Pair, trust, and connect a nearby Bluetooth device (Linux BlueZ).
    pub async fn bluetooth_pair_and_connect(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::pair_and_connect(address).await
    }

    /// Unpair / remove a Bluetooth device by address (Linux BlueZ).
    pub async fn bluetooth_remove(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::remove(address).await
    }

    /// Open the OS Bluetooth settings dialog (Windows / macOS).
    pub async fn open_bluetooth_settings(&self) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::bluetooth::open_settings().await
    }
}
