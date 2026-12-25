//! Canonical Valve USB and Bluetooth Low Energy identifiers for the Steam
//! Controller (wired USB, 2.4 GHz wireless dongle, and BLE firmware).

use serde::{Deserialize, Serialize};

/// Valve Corporation USB Vendor ID.
pub const VALVE_VID: u16 = 0x28de;

/// Wired Steam Controller USB Product ID (USB micro-B direct).
pub const PID_WIRED: u16 = 0x1102;

/// Valve Steam Controller 2.4 GHz wireless receiver dongle USB Product ID.
pub const PID_DONGLE: u16 = 0x1142;

/// Valve Steam Controller Bluetooth Low Energy (BLE) Product ID.
pub const PID_BLE: u16 = 0x1106;

/// USB interface number carrying the raw HID control/gamepad endpoint on a
/// wired Steam Controller (interfaces 0 and 1 are the lizard keyboard/mouse).
pub const WIRED_CONTROL_INTERFACE: u8 = 2;

/// USB interface numbers carrying the up to 4 wireless controller slots on the
/// 2.4 GHz Steam Controller dongle (interface 0 is the lizard composite device).
pub const DONGLE_INTERFACES: [u8; 4] = [1, 2, 3, 4];

/// HID report ID used by Steam Controller BLE input/feature packets.
pub const BLE_REPORT_ID: u8 = 0x03;

/// Steam Controller BLE GATT service UUID.
pub const BLE_GATT_SERVICE_UUID: &str = "100f6c32-1735-4313-b402-38567131e5f3";

/// Steam Controller BLE GATT input notification characteristic UUID.
pub const BLE_GATT_INPUT_UUID: &str = "100f6c33-1735-4313-b402-38567131e5f3";

/// Steam Controller BLE GATT feature/report characteristic UUID.
pub const BLE_GATT_FEATURE_UUID: &str = "100f6c34-1735-4313-b402-38567131e5f3";

/// Physical transport of a detected Valve Steam Controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    WiredUsb,
    WirelessDongle,
    BluetoothLe,
}

impl TransportKind {
    /// Whether the given USB `bInterfaceNumber` is a raw Steam Controller
    /// control interface for this transport (rather than a lizard mouse/kbd).
    pub fn matches_usb_interface(self, interface_number: Option<u8>) -> bool {
        match self {
            Self::WiredUsb => interface_number == Some(WIRED_CONTROL_INTERFACE),
            Self::WirelessDongle => {
                interface_number.is_some_and(|n| DONGLE_INTERFACES.contains(&n))
            }
            Self::BluetoothLe => true,
        }
    }
}

/// Classify a `(vendor_id, product_id)` pair into a Steam Controller transport.
pub const fn transport_for_vid_pid(vendor: u16, product: u16) -> Option<TransportKind> {
    if vendor != VALVE_VID {
        return None;
    }
    match product {
        PID_WIRED => Some(TransportKind::WiredUsb),
        PID_DONGLE => Some(TransportKind::WirelessDongle),
        PID_BLE => Some(TransportKind::BluetoothLe),
        _ => None,
    }
}

/// Whether `(vendor, product)` is a Valve Steam Controller (wired, dongle, or BLE).
pub const fn is_steam_controller_vid_pid(vendor: u16, product: u16) -> bool {
    transport_for_vid_pid(vendor, product).is_some()
}
