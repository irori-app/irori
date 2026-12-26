//! Pure Linux `/sys/class/hidraw/*` discovery, `uevent` parsing, and permission
//! diagnostics for Valve Steam Controllers (zero `unsafe`).

use std::path::{Path, PathBuf};

use irori_steam_controller::{TransportKind, transport_for_vid_pid};

/// Hardware / permission diagnostic for native Steam Controller HID access.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SteamHidDiagnostic {
    /// At least one Steam Controller raw HID control interface is readable and writable.
    Ready,
    /// No Valve Steam Controller (`0x28de:0x1102/0x1142/0x1106`) is currently detected.
    #[default]
    NoDevice,
    /// A Steam Controller is connected, but OS permissions block raw HID access
    /// (e.g. missing `steam-devices` / `game-devices-udev` udev rules on Linux
    /// or Input Monitoring permission on macOS).
    PermissionDenied { path: String },
    /// Current host platform does not support raw HID transport.
    Unsupported,
}

/// Discovered Valve Steam Controller HID interface metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamHidDeviceInfo {
    pub dev_path: PathBuf,
    pub hidraw_name: String,
    pub transport: TransportKind,
    pub vendor: u16,
    pub product: u16,
    pub interface_number: Option<u8>,
    pub readable: bool,
    pub writable: bool,
}

/// Parse `HID_ID=BBBB:VVVVVVVV:PPPPPPPP` from a Linux `/sys/class/hidraw/hidrawN/device/uevent` file.
pub fn parse_hid_id(uevent: &str) -> Option<(u16, u16, u16)> {
    for line in uevent.lines() {
        let Some(value) = line.trim().strip_prefix("HID_ID=") else {
            continue;
        };
        let mut parts = value.split(':');
        let bus = u16::from_str_radix(parts.next()?.trim(), 16).ok()?;
        let vid = u32::from_str_radix(parts.next()?.trim(), 16).ok()?;
        let pid = u32::from_str_radix(parts.next()?.trim(), 16).ok()?;
        return Some((bus, vid as u16, pid as u16));
    }
    None
}

/// Parse a Linux sysfs `bInterfaceNumber` file (typically two hex digits such as `"02\n"`).
pub fn parse_usb_interface_number(raw: &str) -> Option<u8> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    u8::from_str_radix(trimmed, 16).ok()
}

/// Probe `/sys/class/hidraw` and `/dev` (or test directories) for Valve Steam
/// Controller raw HID control endpoints.
pub fn probe_sysfs_hidraw_in(dev_dir: &Path, sys_hidraw_dir: &Path) -> Vec<SteamHidDeviceInfo> {
    let Ok(entries) = std::fs::read_dir(sys_hidraw_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("hidraw"))
        .collect();
    names.sort_by(|a, b| {
        let na = a
            .strip_prefix("hidraw")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(u32::MAX);
        let nb = b
            .strip_prefix("hidraw")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(u32::MAX);
        na.cmp(&nb).then_with(|| a.cmp(b))
    });

    let mut out = Vec::new();
    for name in names {
        let device_dir = sys_hidraw_dir.join(&name).join("device");
        let Ok(uevent) = std::fs::read_to_string(device_dir.join("uevent")) else {
            continue;
        };
        let Some((_bus, vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        let Some(transport) = transport_for_vid_pid(vendor, product) else {
            continue;
        };
        let interface_number = read_ancestor_interface_number(&device_dir);
        if !transport.matches_usb_interface(interface_number) {
            continue;
        }
        let dev_path = dev_dir.join(&name);
        let (readable, writable) = probe_rw(&dev_path);
        out.push(SteamHidDeviceInfo {
            dev_path,
            hidraw_name: name,
            transport,
            vendor,
            product,
            interface_number,
            readable,
            writable,
        });
    }
    out
}

fn read_ancestor_interface_number(device_dir: &Path) -> Option<u8> {
    let mut cur = std::fs::canonicalize(device_dir).unwrap_or_else(|_| device_dir.to_path_buf());
    for _ in 0..4 {
        let iface_file = cur.join("bInterfaceNumber");
        if let Ok(raw) = std::fs::read_to_string(&iface_file)
            && let Some(num) = parse_usb_interface_number(&raw)
        {
            return Some(num);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn probe_rw(path: &Path) -> (bool, bool) {
    use std::fs::OpenOptions;
    let rw = OpenOptions::new().read(true).write(true).open(path).is_ok();
    if rw {
        return (true, true);
    }
    let ro = OpenOptions::new().read(true).open(path).is_ok();
    (ro, false)
}

/// Classify discovered Steam Controller HID endpoints into a UI diagnostic.
pub fn classify_devices(devices: &[SteamHidDeviceInfo]) -> SteamHidDiagnostic {
    if devices.is_empty() {
        return SteamHidDiagnostic::NoDevice;
    }
    if devices.iter().any(|d| d.readable && d.writable) {
        return SteamHidDiagnostic::Ready;
    }
    let path = devices
        .first()
        .map(|d| d.dev_path.display().to_string())
        .unwrap_or_else(|| "/dev/hidraw*".to_owned());
    SteamHidDiagnostic::PermissionDenied { path }
}

/// Probe host Linux `/dev/hidraw*` and `/sys/class/hidraw` for Steam Controllers.
#[cfg(target_os = "linux")]
pub fn probe_host_hidraw() -> Vec<SteamHidDeviceInfo> {
    probe_sysfs_hidraw_in(Path::new("/dev"), Path::new("/sys/class/hidraw"))
}

/// Filter Windows SetupDi HID device interface paths (`\\?\hid#vid_28de&pid_...&mi_02#...`)
/// so only the raw Valve control interface(s) are opened, skipping hardware lizard
/// mouse/keyboard endpoints (`mi_00`).
pub fn windows_path_matches_transport(path_lower: &str, transport: TransportKind) -> bool {
    match transport {
        TransportKind::WiredUsb => path_lower.contains("&mi_02"),
        TransportKind::WirelessDongle => {
            path_lower.contains("&mi_01")
                || path_lower.contains("&mi_02")
                || path_lower.contains("&mi_03")
                || path_lower.contains("&mi_04")
        }
        TransportKind::BluetoothLe => true,
    }
}
