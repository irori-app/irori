//! Cross-platform Bluetooth status, battery, discovery, pairing, and
//! controller disconnect support:
//! - Linux (`linux.rs`): `org.bluez` over `zbus` (`async-io`), including
//!   `Adapter1`, `Device1`, `Battery1`, on-demand `StartDiscovery`/`StopDiscovery`,
//!   and sysfs controller Bluetooth address lookup (`address_of`).
//! - Windows (`windows.rs`): `Win32_Devices_Bluetooth` paired/connected device
//!   enumeration + 1-click launch of `ms-settings:bluetooth`.
//! - macOS (`macos.rs`): `system_profiler SPBluetoothDataType -json` devices
//!   and battery + 1-click launch of macOS Bluetooth Settings.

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

    pub(super) async fn disconnect(_address: &str) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn status() -> BluetoothStatus {
        BluetoothStatus::default()
    }
    pub(super) async fn set_powered(_powered: bool) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn set_discovery(_discovering: bool) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn connect(_address: &str) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn pair_and_connect(_address: &str) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn remove(_address: &str) -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
    pub(super) async fn open_settings() -> Result<()> {
        anyhow::bail!(BluetoothFailure::Unavailable)
    }
}

use anyhow::Result;
use serde_json::Value;

use crate::Backend;

/// Whether this system lets Irori disconnect a Bluetooth controller inline.
pub const DISCONNECTS: bool = cfg!(target_os = "linux");

/// The kernel's bus number for Bluetooth (`BUS_BLUETOOTH`).
const BUS_BLUETOOTH: u16 = 0x0005;

/// Typed Bluetooth failure category attached to `anyhow::Error` chains so the
/// UI can display localized copy while logging the full diagnostic chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothFailure {
    PairFailed,
    ConnectFailed,
    NoAdapter,
    Unavailable,
}

impl std::fmt::Display for BluetoothFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PairFailed => f.write_str("Bluetooth pairing failed"),
            Self::ConnectFailed => f.write_str("Bluetooth connection failed"),
            Self::NoAdapter => f.write_str("No Bluetooth adapter found"),
            Self::Unavailable => f.write_str("Bluetooth management is unavailable"),
        }
    }
}

impl std::error::Error for BluetoothFailure {}

/// Broad device category for Bluetooth icon medallions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BluetoothDeviceKind {
    Gamepad,
    Audio,
    Keyboard,
    Mouse,
    #[default]
    Other,
}

/// One known or discovered Bluetooth peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub kind: BluetoothDeviceKind,
    pub paired: bool,
    pub connected: bool,
    pub battery_percent: Option<u8>,
}

/// Snapshot of host Bluetooth adapter and devices.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BluetoothStatus {
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// True on Linux (BlueZ inline scan/pair/connect/disconnect); false on
    /// Windows/macOS where pairing uses the OS native dialog.
    pub can_manage_inline: bool,
    pub devices: Vec<BluetoothDevice>,
}

/// Classify a Bluetooth device from its standard 24-bit Class of Device (`CoD`,
/// used by Windows `BLUETOOTH_DEVICE_INFO::ulClassofDevice`).
pub fn classify_bluetooth_cod(cod: u32) -> Option<BluetoothDeviceKind> {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    match major {
        // Audio/Video major class
        0x04 => Some(BluetoothDeviceKind::Audio),
        // Peripheral major class (bits 7..6 = keyboard/pointing, bits 5..2 = subtype)
        0x05 => {
            let subtype = minor & 0x0F;
            if matches!(subtype, 0x01 | 0x02) {
                Some(BluetoothDeviceKind::Gamepad)
            } else if (minor & 0x10) != 0 {
                Some(BluetoothDeviceKind::Keyboard)
            } else if (minor & 0x20) != 0 {
                Some(BluetoothDeviceKind::Mouse)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Classify a Bluetooth device into an icon category from its BlueZ icon,
/// macOS minor type, or display name.
pub fn classify_device_kind(
    icon: Option<&str>,
    minor_type: Option<&str>,
    name: &str,
) -> BluetoothDeviceKind {
    let joined = format!(
        "{} {} {}",
        icon.unwrap_or(""),
        minor_type.unwrap_or(""),
        name
    )
    .to_ascii_lowercase();
    if joined.contains("gaming")
        || joined.contains("gamepad")
        || joined.contains("joystick")
        || joined.contains("controller")
        || joined.contains("dualsense")
        || joined.contains("dualshock")
        || joined.contains("xbox")
        || joined.contains("8bitdo")
        || joined.contains("pro controller")
    {
        BluetoothDeviceKind::Gamepad
    } else if joined.contains("audio")
        || joined.contains("headphone")
        || joined.contains("headset")
        || joined.contains("speaker")
        || joined.contains("airpod")
        || joined.contains("buds")
        || joined.contains("wh-1000")
    {
        BluetoothDeviceKind::Audio
    } else if joined.contains("keyboard") || joined.contains("keychron") {
        BluetoothDeviceKind::Keyboard
    } else if joined.contains("mouse") || joined.contains("trackpad") {
        BluetoothDeviceKind::Mouse
    } else {
        BluetoothDeviceKind::Other
    }
}

/// Sort Bluetooth devices: connected first, then paired, then alphabetical.
pub fn sort_devices(devices: &mut [BluetoothDevice]) {
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Parse `system_profiler SPBluetoothDataType -json` output on macOS.
pub fn parse_macos_bluetooth_json(json: &str) -> BluetoothStatus {
    let Ok(root) = irori_core::json_store::from_str::<Value>(json) else {
        return BluetoothStatus::default();
    };
    let Some(items) = root.get("SPBluetoothDataType").and_then(Value::as_array) else {
        return BluetoothStatus::default();
    };
    let mut status = BluetoothStatus {
        can_manage_inline: false,
        ..Default::default()
    };
    for entry in items {
        if let Some(ctrl) = entry.get("controller_properties") {
            status.available = true;
            let state = ctrl
                .get("controller_state")
                .and_then(Value::as_str)
                .unwrap_or("");
            status.powered = state.eq_ignore_ascii_case("attrib_on")
                || state.eq_ignore_ascii_case("on")
                || state.eq_ignore_ascii_case("state_on");
        }
        for (key, connected) in [("device_connected", true), ("device_not_connected", false)] {
            let Some(list) = entry.get(key).and_then(Value::as_array) else {
                continue;
            };
            status.available = true;
            for item in list {
                let Some(map) = item.as_object() else {
                    continue;
                };
                for (name, props) in map {
                    let addr = props
                        .get("device_address")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_ascii_uppercase();
                    if addr.is_empty() {
                        continue;
                    }
                    let minor = props.get("device_minorType").and_then(Value::as_str);
                    let battery = props
                        .get("device_batteryLevelMain")
                        .or_else(|| props.get("device_batteryLevelLeft"))
                        .and_then(Value::as_str)
                        .and_then(|s| s.trim().trim_end_matches('%').parse::<u8>().ok());
                    status.devices.push(BluetoothDevice {
                        address: addr,
                        name: name.clone(),
                        kind: classify_device_kind(None, minor, name),
                        paired: true,
                        connected,
                        battery_percent: battery,
                    });
                }
            }
        }
    }
    sort_devices(&mut status.devices);
    status
}

/// The Bluetooth address of an input device from its sysfs `id/bustype`
/// and `uniq` files: `uniq` written as BlueZ writes addresses (upper case,
/// colons), and only for a device on the Bluetooth bus.
pub fn address_from_sysfs(bustype: &str, uniq: &str) -> Option<String> {
    let bus = u16::from_str_radix(bustype.trim(), 16).ok()?;
    if bus != BUS_BLUETOOTH {
        return None;
    }
    let parts: Vec<&str> = uniq.trim().split(':').collect();
    let valid = parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
    valid.then(|| parts.join(":").to_ascii_uppercase())
}

/// The Bluetooth address of the controller read from `event_device`
/// (`/dev/input/eventN`); `None` for one on USB, or when the system says
/// nothing. Reads sysfs: call it off the UI thread.
pub fn address_of(event_device: &std::path::Path) -> Option<String> {
    if !DISCONNECTS {
        return None;
    }
    let name = event_device.file_name()?;
    let device = std::path::Path::new("/sys/class/input")
        .join(name)
        .join("device");
    let bustype = std::fs::read_to_string(device.join("id/bustype")).ok()?;
    let uniq = std::fs::read_to_string(device.join("uniq")).ok()?;
    address_from_sysfs(&bustype, &uniq)
}

impl Backend {
    /// Disconnect the Bluetooth device at `address` (as [`address_of`]
    /// gives it), which turns a controller off.
    pub async fn disconnect_bluetooth(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::disconnect(address).await
    }

    /// Current Bluetooth adapter state and paired/nearby devices.
    pub async fn bluetooth_status(&self) -> BluetoothStatus {
        if self.isolated {
            return BluetoothStatus::default();
        }
        platform::status().await
    }

    /// Power the Bluetooth adapter on or off (Linux BlueZ).
    pub async fn bluetooth_set_powered(&self, powered: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::set_powered(powered).await
    }

    /// Start or stop on-demand Bluetooth discovery (Linux BlueZ; caller must
    /// stop discovery when closing the Bluetooth sheet to keep 0% idle CPU).
    pub async fn bluetooth_set_discovery(&self, discovering: bool) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::set_discovery(discovering).await
    }

    /// Connect to a paired Bluetooth device by address (Linux BlueZ).
    pub async fn bluetooth_connect(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::connect(address).await
    }

    /// Pair, trust, and connect a nearby Bluetooth device (Linux BlueZ).
    pub async fn bluetooth_pair_and_connect(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::pair_and_connect(address).await
    }

    /// Unpair / remove a Bluetooth device by address (Linux BlueZ).
    pub async fn bluetooth_remove(&self, address: &str) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::remove(address).await
    }

    /// Open the OS Bluetooth settings dialog (Windows / macOS).
    pub async fn open_bluetooth_settings(&self) -> Result<()> {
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
    fn reads_the_address_of_bluetooth_controllers_only() {
        assert_eq!(
            address_from_sysfs("0005\n", "aa:bb:cc:dd:ee:0f\n").as_deref(),
            Some("AA:BB:CC:DD:EE:0F")
        );
        // USB (0003) has a serial number or nothing in `uniq`.
        assert_eq!(address_from_sysfs("0003", "aa:bb:cc:dd:ee:ff"), None);
        assert_eq!(address_from_sysfs("0005", ""), None);
        assert_eq!(address_from_sysfs("0005", "not-an-address"), None);
        assert_eq!(address_from_sysfs("0005", "aa:bb:cc:dd:ee"), None);
        assert_eq!(address_from_sysfs("zz", "aa:bb:cc:dd:ee:ff"), None);
    }

    #[test]
    fn classifies_device_kinds_and_parses_macos_bluetooth_json() {
        assert_eq!(
            classify_device_kind(Some("input-gaming"), None, "DualSense"),
            BluetoothDeviceKind::Gamepad
        );
        assert_eq!(
            classify_device_kind(Some("audio-headphones"), None, "Sony WH-1000XM5"),
            BluetoothDeviceKind::Audio
        );
        assert_eq!(
            classify_device_kind(None, Some("Keyboard"), "Keychron K2"),
            BluetoothDeviceKind::Keyboard
        );
        assert_eq!(
            classify_bluetooth_cod(0x002508),
            Some(BluetoothDeviceKind::Gamepad)
        );
        assert_eq!(
            classify_bluetooth_cod(0x240404),
            Some(BluetoothDeviceKind::Audio)
        );
        assert_eq!(
            classify_bluetooth_cod(0x002540),
            Some(BluetoothDeviceKind::Keyboard)
        );
        assert_eq!(
            classify_bluetooth_cod(0x002580),
            Some(BluetoothDeviceKind::Mouse)
        );

        let json = r#"{
            "SPBluetoothDataType": [{
                "controller_properties": { "controller_state": "attrib_on" },
                "device_connected": [{
                    "DualSense Wireless Controller": {
                        "device_address": "aa:bb:cc:11:22:33",
                        "device_minorType": "Gamepad",
                        "device_batteryLevelMain": "82%"
                    }
                }],
                "device_not_connected": [{
                    "Sony WH-1000XM5": {
                        "device_address": "aa:bb:cc:44:55:66",
                        "device_minorType": "Headphones"
                    }
                }]
            }]
        }"#;
        let st = parse_macos_bluetooth_json(json);
        assert!(st.available && st.powered && !st.can_manage_inline);
        assert_eq!(st.devices.len(), 2);
        assert_eq!(st.devices[0].address, "AA:BB:CC:11:22:33");
        assert_eq!(st.devices[0].kind, BluetoothDeviceKind::Gamepad);
        assert_eq!(st.devices[0].battery_percent, Some(82));
        assert!(st.devices[0].connected);
        assert_eq!(st.devices[1].kind, BluetoothDeviceKind::Audio);
        assert!(!st.devices[1].connected);
    }
}
