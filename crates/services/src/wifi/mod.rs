//! Cross-platform Wi-Fi discovery and connection management for Big Picture's
//! `System` tab:
//! - Linux (`linux.rs`): `org.freedesktop.NetworkManager` over `zbus` (`async-io`).
//! - Windows (`windows.rs`): Win32 `WlanAPI` (`windows-sys`), locale-independent,
//!   zero subprocesses.
//! - macOS (`macos.rs`): `/usr/sbin/networksetup` + `system_profiler SPAirPortDataType`,
//!   detecting macOS 14+ `<redacted>` SSIDs with 1-click fallback to System Settings.
//!
//! Passphrases are never logged.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub(super) async fn status() -> WifiStatus {
        WifiStatus::default()
    }
    pub(super) async fn scan() -> Result<WifiStatus> {
        Ok(WifiStatus::default())
    }
    pub(super) async fn set_enabled(_enabled: bool) -> Result<()> {
        anyhow::bail!(WifiFailure::Unavailable)
    }
    pub(super) async fn connect(_ssid: &str, _password: Option<&str>) -> Result<()> {
        anyhow::bail!(WifiFailure::Unavailable)
    }
    pub(super) async fn disconnect() -> Result<()> {
        anyhow::bail!(WifiFailure::Unavailable)
    }
    pub(super) async fn forget(_ssid: &str) -> Result<()> {
        anyhow::bail!(WifiFailure::Unavailable)
    }
    pub(super) async fn open_settings() -> Result<()> {
        anyhow::bail!(WifiFailure::Unavailable)
    }
}

use std::collections::HashMap;

use anyhow::Result;
use serde_json::Value;

use crate::Backend;

/// Typed Wi-Fi failure category attached to `anyhow::Error` chains so the UI
/// can display localized copy while logging the full diagnostic chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiFailure {
    WrongPassword,
    Timeout,
    NoAdapter,
    Unavailable,
}

impl std::fmt::Display for WifiFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPassword => f.write_str("Wi-Fi authentication failed"),
            Self::Timeout => f.write_str("Wi-Fi connection timed out"),
            Self::NoAdapter => f.write_str("No Wi-Fi adapter found"),
            Self::Unavailable => f.write_str("Wi-Fi management is unavailable"),
        }
    }
}

impl std::error::Error for WifiFailure {}

/// One deduplicated Wi-Fi access point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal_percent: u8,
    pub secured: bool,
    pub security: String,
    pub band: String,
    pub known: bool,
    pub connected: bool,
}

/// Snapshot of host Wi-Fi adapter and nearby networks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WifiStatus {
    pub available: bool,
    pub enabled: bool,
    pub active_ssid: Option<String>,
    /// True on macOS 14+ when Location Services is not granted and macOS masks
    /// nearby network names as `<redacted>`.
    pub redacted_ssids: bool,
    pub networks: Vec<WifiNetwork>,
}

/// Human-readable frequency band from MHz (NetworkManager `Frequency`).
pub fn band_from_freq_mhz(freq: u32) -> &'static str {
    if freq >= 5925 {
        "6 GHz"
    } else if freq >= 4900 {
        "5 GHz"
    } else if freq >= 2400 {
        "2.4 GHz"
    } else {
        ""
    }
}

/// NetworkManager `802-11-wireless-security.key-mgmt` value for an AP's RSN
/// flags (`NM_802_11_AP_SEC_KEY_MGMT_PSK = 0x100`, `SAE = 0x400`).
pub fn nm_key_mgmt_for_rsn(rsn_flags: u32) -> &'static str {
    const NM_SEC_PSK: u32 = 0x100;
    const NM_SEC_SAE: u32 = 0x400;
    if (rsn_flags & NM_SEC_SAE) != 0 && (rsn_flags & NM_SEC_PSK) == 0 {
        "sae"
    } else {
        "wpa-psk"
    }
}

/// Deduplicate networks by SSID (keeping connected state, known state, and
/// strongest signal) and sort connected first, then known, then strongest.
pub fn dedup_and_sort_networks(networks: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    let mut by_ssid: HashMap<String, WifiNetwork> = HashMap::new();
    for mut net in networks {
        let trimmed = net.ssid.trim().to_string();
        if trimmed.is_empty() || trimmed == "<redacted>" {
            continue;
        }
        match by_ssid.get_mut(&trimmed) {
            Some(existing) => {
                existing.connected |= net.connected;
                existing.known |= net.known;
                existing.secured |= net.secured;
                if net.signal_percent > existing.signal_percent {
                    existing.signal_percent = net.signal_percent;
                    if !net.band.is_empty() {
                        existing.band = net.band;
                    }
                    if !net.security.is_empty() {
                        existing.security = net.security;
                    }
                }
            }
            None => {
                net.ssid = trimmed.clone();
                by_ssid.insert(trimmed, net);
            }
        }
    }
    let mut list: Vec<WifiNetwork> = by_ssid.into_values().collect();
    list.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.known.cmp(&a.known))
            .then_with(|| b.signal_percent.cmp(&a.signal_percent))
            .then_with(|| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
    });
    list
}

/// XML-escape an SSID or passphrase for a Windows WlanAPI profile document.
pub fn xml_escape_wlan(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Parse `system_profiler SPAirPortDataType -json` output on macOS.
pub fn parse_macos_airport_json(json: &str) -> WifiStatus {
    let Ok(root) = irori_core::json_store::from_str::<Value>(json) else {
        return WifiStatus::default();
    };
    let Some(items) = root.get("SPAirPortDataType").and_then(Value::as_array) else {
        return WifiStatus::default();
    };
    let mut status = WifiStatus::default();
    let mut raw_networks = Vec::new();
    for entry in items {
        let Some(ifaces) = entry
            .get("spairport_airport_interfaces")
            .and_then(Value::as_array)
        else {
            continue;
        };
        for iface in ifaces {
            status.available = true;
            let state_str = iface
                .get("spairport_status_information")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !state_str.eq_ignore_ascii_case("spairport_status_off") {
                status.enabled = true;
            }
            if let Some(cur) = iface.get("spairport_current_network_information")
                && let Some(ssid) = cur.get("_name").and_then(Value::as_str)
            {
                if ssid == "<redacted>" {
                    status.redacted_ssids = true;
                } else if !ssid.trim().is_empty() {
                    status.active_ssid = Some(ssid.trim().to_string());
                    raw_networks.push(macos_network_entry(cur, ssid, true));
                }
            }
            if let Some(others) = iface
                .get("spairport_airport_other_local_wireless_networks")
                .and_then(Value::as_array)
            {
                for net in others {
                    let Some(ssid) = net.get("_name").and_then(Value::as_str) else {
                        continue;
                    };
                    if ssid == "<redacted>" {
                        status.redacted_ssids = true;
                    } else if !ssid.trim().is_empty() {
                        raw_networks.push(macos_network_entry(net, ssid, false));
                    }
                }
            }
        }
    }
    status.networks = dedup_and_sort_networks(raw_networks);
    status
}

fn macos_network_entry(obj: &Value, ssid: &str, connected: bool) -> WifiNetwork {
    let sec_raw = obj
        .get("spairport_security_mode")
        .and_then(Value::as_str)
        .unwrap_or("");
    let secured = !sec_raw.is_empty() && !sec_raw.contains("none") && !sec_raw.contains("open");
    let security = if !secured {
        "Open".to_string()
    } else if sec_raw.contains("wpa3") {
        "WPA3".to_string()
    } else if sec_raw.contains("wpa2") {
        "WPA2".to_string()
    } else {
        "WPA".to_string()
    };
    let signal_noise = obj
        .get("spairport_signal_noise")
        .and_then(Value::as_str)
        .unwrap_or("");
    let signal_percent = parse_rssi_percent(signal_noise);
    let channel = obj
        .get("spairport_network_channel")
        .and_then(Value::as_str)
        .unwrap_or("");
    let band = if channel.contains("6GHz") {
        "6 GHz"
    } else if channel.contains("5GHz") {
        "5 GHz"
    } else if channel.contains("2GHz") {
        "2.4 GHz"
    } else {
        ""
    }
    .to_string();
    WifiNetwork {
        ssid: ssid.trim().to_string(),
        signal_percent,
        secured,
        security,
        band,
        known: connected,
        connected,
    }
}

fn parse_rssi_percent(signal_noise: &str) -> u8 {
    // Format: "-52 dBm / -92 dBm"
    let first = signal_noise.split_whitespace().next().unwrap_or("");
    let Ok(dbm) = first.parse::<i32>() else {
        return 60;
    };
    // Map -90 dBm -> 0%, -35 dBm -> 100%.
    (((dbm + 90) * 100) / 55).clamp(0, 100) as u8
}

impl Backend {
    /// Current Wi-Fi adapter state and visible networks (empty in test backends).
    pub async fn wifi_status(&self) -> WifiStatus {
        if self.isolated {
            return WifiStatus::default();
        }
        platform::status().await
    }

    /// Trigger a fresh Wi-Fi scan and return the updated status.
    pub async fn wifi_scan(&self) -> Result<WifiStatus> {
        if self.isolated {
            return Ok(WifiStatus::default());
        }
        platform::scan().await
    }

    /// Toggle the Wi-Fi radio on or off.
    pub async fn wifi_set_enabled(&self, enabled: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::set_enabled(enabled).await
    }

    /// Connect to `ssid` using an optional WPA passphrase (never logged).
    pub async fn wifi_connect(&self, ssid: &str, password: Option<&str>) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::connect(ssid, password).await
    }

    /// Disconnect from the active Wi-Fi network.
    pub async fn wifi_disconnect(&self) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::disconnect().await
    }

    /// Forget a saved Wi-Fi profile by SSID.
    pub async fn wifi_forget(&self, ssid: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::forget(ssid).await
    }

    /// Open the OS native Wi-Fi settings panel (used as macOS `<redacted>` fallback).
    pub async fn open_wifi_settings(&self) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::open_settings().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedups_and_sorts_wifi_networks() {
        let nets = vec![
            WifiNetwork {
                ssid: "Guest".into(),
                signal_percent: 40,
                secured: false,
                security: "Open".into(),
                band: "2.4 GHz".into(),
                known: false,
                connected: false,
            },
            WifiNetwork {
                ssid: "Home_5G".into(),
                signal_percent: 60,
                secured: true,
                security: "WPA2".into(),
                band: "2.4 GHz".into(),
                known: false,
                connected: false,
            },
            WifiNetwork {
                ssid: "Home_5G".into(),
                signal_percent: 92,
                secured: true,
                security: "WPA3".into(),
                band: "5 GHz".into(),
                known: true,
                connected: true,
            },
            WifiNetwork {
                ssid: "<redacted>".into(),
                signal_percent: 99,
                secured: true,
                security: "WPA2".into(),
                band: "5 GHz".into(),
                known: false,
                connected: false,
            },
        ];
        let out = dedup_and_sort_networks(nets);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].ssid, "Home_5G");
        assert!(out[0].connected && out[0].known);
        assert_eq!(out[0].signal_percent, 92);
        assert_eq!(out[0].band, "5 GHz");
        assert_eq!(out[1].ssid, "Guest");
    }

    #[test]
    fn parses_macos_airport_json_and_detects_redacted() {
        let normal = r#"{
            "SPAirPortDataType": [{
                "spairport_airport_interfaces": [{
                    "spairport_status_information": "spairport_status_connected",
                    "spairport_current_network_information": {
                        "_name": "HomeFiber_5G",
                        "spairport_security_mode": "spairport_security_mode_wpa3_personal",
                        "spairport_signal_noise": "-48 dBm / -92 dBm",
                        "spairport_network_channel": "36 (5GHz, 80MHz)"
                    },
                    "spairport_airport_other_local_wireless_networks": [{
                        "_name": "CafeOpen",
                        "spairport_security_mode": "spairport_security_mode_none",
                        "spairport_signal_noise": "-70 dBm / -92 dBm",
                        "spairport_network_channel": "6 (2GHz, 20MHz)"
                    }]
                }]
            }]
        }"#;
        let st = parse_macos_airport_json(normal);
        assert!(st.available && st.enabled && !st.redacted_ssids);
        assert_eq!(st.active_ssid.as_deref(), Some("HomeFiber_5G"));
        assert_eq!(st.networks.len(), 2);
        assert_eq!(st.networks[0].security, "WPA3");
        assert_eq!(st.networks[0].band, "5 GHz");
        assert!(!st.networks[1].secured);

        let redacted = r#"{
            "SPAirPortDataType": [{
                "spairport_airport_interfaces": [{
                    "spairport_status_information": "spairport_status_connected",
                    "spairport_current_network_information": { "_name": "<redacted>" },
                    "spairport_airport_other_local_wireless_networks": [{ "_name": "<redacted>" }]
                }]
            }]
        }"#;
        let st_red = parse_macos_airport_json(redacted);
        assert!(st_red.available && st_red.redacted_ssids);
        assert!(st_red.networks.is_empty());
    }

    #[test]
    fn xml_escapes_special_characters_and_maps_bands() {
        assert_eq!(xml_escape_wlan("A&B<\"'C>"), "A&amp;B&lt;&quot;&apos;C&gt;");
        assert_eq!(band_from_freq_mhz(2437), "2.4 GHz");
        assert_eq!(band_from_freq_mhz(5180), "5 GHz");
        assert_eq!(band_from_freq_mhz(6115), "6 GHz");
        assert_eq!(nm_key_mgmt_for_rsn(0x400), "sae");
        assert_eq!(nm_key_mgmt_for_rsn(0x500), "wpa-psk");
        assert_eq!(nm_key_mgmt_for_rsn(0x100), "wpa-psk");
    }
}
