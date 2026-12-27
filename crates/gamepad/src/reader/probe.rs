//! Device probing, connection-type heuristics, and driver-specific button fixes.

#[cfg(target_os = "linux")]
use gilrs::LinuxGamepadExt as _;

use super::super::input::{
    PadButton, SteamIgnoreList, is_ignored_device, is_steam_virtual_gamepad,
};
use super::super::{Battery, ConnectionKind};

/// The SDL mapping can rename Irori's virtual Xbox pad. Check both names
/// before selecting UI and uinput sources. A Steam hint suffices to suppress
/// duplicate navigation but does not authorize an additional EVIOCGRAB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Excluded,
    Hidden,
    Source,
    Steam,
}

impl Route {
    pub(super) fn classify(
        vid: Option<u16>,
        pid: Option<u16>,
        names: [&str; 2],
        list: &SteamIgnoreList,
    ) -> Self {
        if names.iter().any(|name| is_ignored_device(vid, pid, name)) {
            Self::Excluded
        } else if list.ignores(vid, pid) {
            Self::Hidden
        } else if names
            .iter()
            .any(|name| is_steam_virtual_gamepad(vid, pid, name))
        {
            Self::Steam
        } else {
            Self::Source
        }
    }

    pub(super) fn ignored(self, has_source: bool) -> bool {
        match self {
            Self::Excluded | Self::Hidden => true,
            Self::Steam => has_source,
            Self::Source => false,
        }
    }
}

/// Whether a pad's top and left face buttons must be swapped back.
///
/// The kernel's `xpad` driver reports an Xbox pad's left button (X) as
/// `BTN_X` and its top one (Y) as `BTN_Y`, and the kernel also names those
/// codes `BTN_NORTH` and `BTN_WEST`. SDL's mapping database undoes that per
/// device (its xpad entries read `x:b2,y:b3`), and gilrs uses the database
/// when it lists the pad. A pad it doesn't list (a GameSir G7 SE, `3537:1010`)
/// gets gilrs' default mapping, which reads the codes by their positional
/// names, so X arrives as North and Y as West. Only that case is changed:
/// pads with an SDL mapping and other drivers (hid-playstation,
/// hid-nintendo) already report positions right.
pub(super) fn swaps_north_west(default_mapping: bool, driver: Option<&str>) -> bool {
    default_mapping && driver == Some("xpad")
}

/// `button` as the pad means it.
pub(super) fn face_fix(button: PadButton, swap_north_west: bool) -> PadButton {
    match button {
        PadButton::North if swap_north_west => PadButton::West,
        PadButton::West if swap_north_west => PadButton::North,
        other => other,
    }
}

/// The kernel driver of `pad`'s event device: the name of
/// `/sys/class/input/<eventN>/device/device/driver`, where `device` is the
/// input device and its parent the USB interface the driver holds.
#[cfg(target_os = "linux")]
pub(super) fn kernel_driver(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    let node = pad.devpath().file_name()?;
    let link = std::path::Path::new("/sys/class/input")
        .join(node)
        .join("device/device/driver");
    let target = std::fs::read_link(link).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn kernel_driver(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

/// The Bluetooth address of `pad` read from sysfs (`id/bustype == 0005` + `uniq`),
/// for turning it off from the overlay on Linux.
#[cfg(target_os = "linux")]
pub(super) fn bluetooth_address(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    const BUS_BLUETOOTH: u16 = 0x0005;
    let name = pad.devpath().file_name()?;
    let device = std::path::Path::new("/sys/class/input")
        .join(name)
        .join("device");
    let bustype = std::fs::read_to_string(device.join("id/bustype")).ok()?;
    let bus = u16::from_str_radix(bustype.trim(), 16).ok()?;
    if bus != BUS_BLUETOOTH {
        return None;
    }
    let uniq = std::fs::read_to_string(device.join("uniq")).ok()?;
    let parts: Vec<&str> = uniq.trim().split(':').collect();
    let valid = parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
    valid.then(|| parts.join(":").to_ascii_uppercase())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn bluetooth_address(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

/// Linux input `id/bustype` (`0x0003` = USB, `0x0005` = Bluetooth), read once on connect.
#[cfg(target_os = "linux")]
pub(super) fn input_bus_type(pad: &gilrs::Gamepad<'_>) -> Option<u16> {
    let node = pad.devpath().file_name()?;
    let raw = std::fs::read_to_string(
        std::path::Path::new("/sys/class/input")
            .join(node)
            .join("device/id/bustype"),
    )
    .ok()?;
    u16::from_str_radix(raw.trim(), 16).ok()
}

#[cfg(not(target_os = "linux"))]
pub(super) fn input_bus_type(_pad: &gilrs::Gamepad<'_>) -> Option<u16> {
    None
}

/// USB device `product` string (e.g. "Xbox Wireless Adapter for Windows" or
/// "8BitDo Ultimate 2.4g Receiver") read once from the sysfs USB ancestor.
#[cfg(target_os = "linux")]
pub(super) fn usb_product_string(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    let node = pad.devpath().file_name()?;
    let start = std::path::Path::new("/sys/class/input")
        .join(node)
        .join("device");
    let mut cur = std::fs::canonicalize(start).ok()?;
    for _ in 0..5 {
        if cur.join("idVendor").is_file()
            && let Ok(product) = std::fs::read_to_string(cur.join("product"))
        {
            let trimmed = product.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
pub(super) fn usb_product_string(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

pub(super) const BUS_USB: u16 = 0x0003;
pub(super) const BUS_BLUETOOTH: u16 = 0x0005;

pub(super) struct ConnectionProbe<'a> {
    pub(super) bus_type: Option<u16>,
    pub(super) has_bluetooth_addr: bool,
    pub(super) driver: Option<&'a str>,
    pub(super) name: &'a str,
    pub(super) usb_product: Option<&'a str>,
    pub(super) vendor: Option<u16>,
    pub(super) product: Option<u16>,
    pub(super) sdl_guid: Option<&'a str>,
    pub(super) battery: Battery,
}

pub(super) fn is_wireless_dongle_driver(driver: &str) -> bool {
    matches!(
        driver,
        "xone_dongle"
            | "xone-dongle"
            | "xow"
            | "hid-logitech-dj"
            | "hid-logitech-hidpp"
            | "hid-steam"
    )
}

pub(super) fn is_known_wireless_dongle_vid_pid(vendor: u16, product: u16) -> bool {
    match vendor {
        // Microsoft Xbox Wireless Adapter (Xbox 360 & Xbox One / Series dongles)
        0x045e => matches!(product, 0x0291 | 0x0719 | 0x02e6 | 0x02fe),
        // Valve Steam Controller wireless dongle
        0x28de => product == 0x1142,
        // Sony DualShock 4 USB Wireless Adaptor
        0x054c => product == 0x0ba0,
        // Logitech F710 wireless gamepad receiver
        0x046d => product == 0xc21f,
        // 8BitDo 2.4G & Ultimate wireless receivers
        0x2dc8 => matches!(product, 0x3010..=0x301a | 0x3106..=0x310a),
        _ => false,
    }
}

pub(super) fn has_wireless_24ghz_marker(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "2.4g",
        "2.4 ghz",
        "2.4ghz",
        "wireless adapter",
        "wireless adaptor",
        "wireless receiver",
        "wireless dongle",
        "dongle",
        "receiver",
        "lightspeed",
        "slipstream",
        "hyperspeed",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(super) fn detect_connection_kind(probe: &ConnectionProbe<'_>) -> ConnectionKind {
    // SDL GUID starts with 16-bit little-endian Linux bustype ("0500" = BT, "0300" = USB).
    let guid_bus = probe.sdl_guid.and_then(|g| {
        let lo = u8::from_str_radix(g.get(0..2)?, 16).ok()?;
        let hi = u8::from_str_radix(g.get(2..4)?, 16).ok()?;
        Some(u16::from_le_bytes([lo, hi]))
    });
    let effective_bus = probe.bus_type.or(guid_bus);

    // 1. Bluetooth is unambiguous via kernel bus or Bluetooth MAC address.
    if probe.has_bluetooth_addr || effective_bus == Some(BUS_BLUETOOTH) {
        return ConnectionKind::Bluetooth;
    }

    // 2. Known 2.4 GHz USB wireless receivers / dongles.
    if probe.driver.is_some_and(is_wireless_dongle_driver) {
        return ConnectionKind::Wireless24GHz;
    }
    if let (Some(v), Some(p)) = (probe.vendor, probe.product)
        && is_known_wireless_dongle_vid_pid(v, p)
    {
        return ConnectionKind::Wireless24GHz;
    }
    if has_wireless_24ghz_marker(probe.name)
        || probe.usb_product.is_some_and(has_wireless_24ghz_marker)
    {
        return ConnectionKind::Wireless24GHz;
    }
    // A USB-bus controller reporting a discharging battery cannot be powered over a wire.
    if effective_bus == Some(BUS_USB) && matches!(probe.battery, Battery::Discharging(_)) {
        return ConnectionKind::Wireless24GHz;
    }

    // 3. Standard wired USB controller.
    if effective_bus == Some(BUS_USB) || matches!(probe.battery, Battery::Wired) {
        return ConnectionKind::Wired;
    }

    ConnectionKind::Unknown
}
