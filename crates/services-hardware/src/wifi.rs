//! [`HardwareService`] entry points for Wi-Fi management.

use anyhow::Result;
pub use irori_platform::wifi::*;

use crate::HardwareService;

impl HardwareService {
    /// Current Wi-Fi adapter state and visible networks (empty in test backends).
    pub async fn wifi_status(&self) -> WifiStatus {
        if self.isolated {
            return WifiStatus::default();
        }
        irori_platform::wifi::status().await
    }

    /// Trigger a fresh Wi-Fi scan and return the updated status.
    pub async fn wifi_scan(&self) -> Result<WifiStatus> {
        if self.isolated {
            return Ok(WifiStatus::default());
        }
        irori_platform::wifi::scan().await
    }

    /// Toggle the Wi-Fi radio on or off.
    pub async fn wifi_set_enabled(&self, enabled: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::wifi::set_enabled(enabled).await
    }

    /// Connect to `ssid` using an optional WPA passphrase (never logged).
    pub async fn wifi_connect(&self, ssid: &str, password: Option<&str>) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::wifi::connect(ssid, password).await
    }

    /// Disconnect from the active Wi-Fi network.
    pub async fn wifi_disconnect(&self) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::wifi::disconnect().await
    }

    /// Forget a saved Wi-Fi profile by SSID.
    pub async fn wifi_forget(&self, ssid: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::wifi::forget(ssid).await
    }

    /// Open the OS native Wi-Fi settings panel (used as macOS `<redacted>` fallback).
    pub async fn open_wifi_settings(&self) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        irori_platform::wifi::open_settings().await
    }
}
