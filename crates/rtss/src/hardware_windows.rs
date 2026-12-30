//! Windows hardware detection for the Performance HUD studio and telemetry
//! defaults: DXGI GPU enumeration, CPU model/vendor, battery presence, active
//! display refresh rate, and HDR capability.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 DXGI, power, and display FFI")
)]

use std::sync::OnceLock;

use irori_settings_schema::{GpuSelection, HardwareVendor};

/// A GPU adapter discovered via DXGI on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsDetectedGpu {
    pub name: String,
    pub short_label: String,
    pub vendor: HardwareVendor,
    pub vendor_id: String,
    pub device_id: String,
    pub dedicated_vram_mb: u64,
    pub is_software: bool,
}

/// Cached Windows hardware snapshot for `HudPanel`, `HudPreview`, and telemetry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsHudEnv {
    pub gpus: Vec<WindowsDetectedGpu>,
    pub cpu_label: String,
    pub cpu_vendor: HardwareVendor,
    pub has_battery: bool,
    pub refresh_rate_hz: Option<u32>,
    pub hdr_capable: bool,
}

static CACHED_ENV: OnceLock<WindowsHudEnv> = OnceLock::new();

/// Return the cached Windows hardware environment if already probed.
pub fn cached_windows_hud_env() -> Option<&'static WindowsHudEnv> {
    CACHED_ENV.get()
}

/// Probe and cache Windows hardware capabilities for Performance HUD.
pub fn detect_windows_hud_env() -> &'static WindowsHudEnv {
    CACHED_ENV.get_or_init(detect_uncached)
}

/// Shorten a raw GPU adapter name (`"NVIDIA GeForce RTX 4070"` -> `"RTX 4070"`,
/// `"AMD Radeon(TM) Graphics"` -> `"Radeon"`).
pub fn shorten_gpu_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "GPU".to_string();
    }
    let mut s = trimmed
        .replace("(TM)", "")
        .replace("(R)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let is_amd_radeon = s.starts_with("AMD Radeon") || s.starts_with("Radeon");
    for prefix in [
        "NVIDIA GeForce ",
        "NVIDIA ",
        "AMD Radeon ",
        "Radeon ",
        "Intel Arc ",
        "Intel ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
            break;
        }
    }
    s = s.replace(" Graphics ", " ");
    if let Some(rest) = s.strip_suffix(" Graphics") {
        s = rest.trim().to_string();
    }
    if s.is_empty() || s.eq_ignore_ascii_case("Graphics") {
        if is_amd_radeon {
            "Radeon".to_string()
        } else {
            "GPU".to_string()
        }
    } else {
        s
    }
}

/// Shorten a raw CPU brand string (`"AMD Ryzen 7 7800X3D 8-Core Processor"` -> `"7800X3D"`).
pub fn shorten_cpu_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "CPU".to_string();
    }
    if let Some(tok) = trimmed.split_whitespace().find(|t| {
        t.len() >= 4
            && t.bytes().any(|b| b.is_ascii_digit())
            && !t.eq_ignore_ascii_case("core")
            && !t.ends_with("-Core")
            && !t.ends_with("GHz")
    }) {
        return tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .to_string();
    }
    trimmed.chars().take(11).collect()
}

/// Map PCI vendor ID (`0x10DE`, `0x1002`, `0x8086`) to [`HardwareVendor`].
pub fn vendor_from_pci_id(vendor_id: u32) -> HardwareVendor {
    match vendor_id {
        0x10DE => HardwareVendor::Nvidia,
        0x1002 => HardwareVendor::Amd,
        0x8086 => HardwareVendor::Intel,
        _ => HardwareVendor::Unknown,
    }
}

/// Select the preferred GPU short label matching `selection`.
pub fn default_gpu_short_label(selection: &GpuSelection, gpus: &[WindowsDetectedGpu]) -> String {
    pick_gpu(selection, gpus)
        .map(|g| g.short_label.clone())
        .unwrap_or_else(|| "GPU".to_string())
}

/// Select the preferred GPU vendor matching `selection`.
pub fn default_gpu_vendor(selection: &GpuSelection, gpus: &[WindowsDetectedGpu]) -> HardwareVendor {
    pick_gpu(selection, gpus)
        .map(|g| g.vendor)
        .unwrap_or(HardwareVendor::Unknown)
}

fn pick_gpu<'a>(
    selection: &GpuSelection,
    gpus: &'a [WindowsDetectedGpu],
) -> Option<&'a WindowsDetectedGpu> {
    match selection {
        GpuSelection::ByHardwareId {
            vendor_id,
            device_id,
            ..
        } => gpus
            .iter()
            .find(|g| {
                g.vendor_id.eq_ignore_ascii_case(vendor_id)
                    && g.device_id.eq_ignore_ascii_case(device_id)
            })
            .or_else(|| gpus.first()),
        GpuSelection::AutoDedicated | GpuSelection::AllGpus => gpus
            .iter()
            .filter(|g| !g.is_software)
            .max_by_key(|g| g.dedicated_vram_mb)
            .or_else(|| gpus.first()),
    }
}

fn detect_cpu_info() -> (String, HardwareVendor) {
    let brand = match sysinfo::System::new() {
        Ok(mut sys) => {
            sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
            sys.cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_default()
        }
        Err(e) => {
            tracing::warn!("reading CPU info for Windows HUD: {e}");
            String::new()
        }
    };
    let lower = brand.to_ascii_lowercase();
    let vendor = if lower.contains("amd") || lower.contains("ryzen") {
        HardwareVendor::Amd
    } else if lower.contains("intel") {
        HardwareVendor::Intel
    } else {
        HardwareVendor::Unknown
    };
    (shorten_cpu_name(&brand), vendor)
}

#[cfg(target_os = "windows")]
fn detect_uncached() -> WindowsHudEnv {
    let (cpu_label, cpu_vendor) = detect_cpu_info();
    let gpus = enumerate_dxgi_gpus();
    let has_battery = detect_windows_battery();
    let refresh_rate_hz = detect_primary_refresh_rate();
    let hdr_capable = detect_hdr_active();
    WindowsHudEnv {
        gpus,
        cpu_label,
        cpu_vendor,
        has_battery,
        refresh_rate_hz,
        hdr_capable,
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_uncached() -> WindowsHudEnv {
    let (cpu_label, cpu_vendor) = detect_cpu_info();
    WindowsHudEnv {
        cpu_label,
        cpu_vendor,
        ..Default::default()
    }
}

#[cfg(target_os = "windows")]
fn enumerate_dxgi_gpus() -> Vec<WindowsDetectedGpu> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
    };

    let mut out = Vec::new();
    // SAFETY: `CreateDXGIFactory1` initializes a COM factory pointer with no
    // preconditions beyond standard Win32 process state.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };

    let mut idx = 0u32;
    loop {
        // SAFETY: `EnumAdapters1` returns `DXGI_ERROR_NOT_FOUND` when exhausted.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        idx += 1;
        // SAFETY: `adapter` is a valid COM interface returned by `EnumAdapters1`.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let is_software = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
        let nul = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..nul])
            .trim()
            .to_string();
        if name.is_empty() || is_software {
            continue;
        }
        out.push(WindowsDetectedGpu {
            short_label: shorten_gpu_name(&name),
            name,
            vendor: vendor_from_pci_id(desc.VendorId),
            vendor_id: format!("{:04x}", desc.VendorId),
            device_id: format!("{:04x}", desc.DeviceId),
            dedicated_vram_mb: (desc.DedicatedVideoMemory as u64) / (1024 * 1024),
            is_software,
        });
    }
    out
}

#[cfg(target_os = "windows")]
fn detect_windows_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 0,
        BatteryLifePercent: 0,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };
    // SAFETY: `status` is a valid stack-allocated out-parameter for `GetSystemPowerStatus`.
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return false;
    }
    // Bit 7 (128) = No system battery; 255 = Unknown status.
    status.BatteryFlag != 255 && (status.BatteryFlag & 128) == 0
}

#[cfg(target_os = "windows")]
pub fn detect_primary_refresh_rate() -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
    };
    // SAFETY: `DEVMODEW` is a plain C struct safe to zero-initialize before setting `dmSize`.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    // SAFETY: passing null device name queries the primary display; `mode` has valid `dmSize`.
    if unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0
        && mode.dmDisplayFrequency > 1
    {
        Some(mode.dmDisplayFrequency)
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn detect_primary_refresh_rate() -> Option<u32> {
    None
}

#[cfg(target_os = "windows")]
pub fn detect_hdr_active() -> bool {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
    use windows::core::Interface as _;

    // SAFETY: standard DXGI factory enumeration.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return false;
    };
    let mut a_idx = 0u32;
    loop {
        // SAFETY: `factory` is a live `IDXGIFactory1` returned by `CreateDXGIFactory1`.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(a_idx) }) else {
            break;
        };
        a_idx += 1;
        let mut o_idx = 0u32;
        loop {
            // SAFETY: `adapter` is a live DXGI adapter returned by `EnumAdapters1`.
            let Ok(output) = (unsafe { adapter.EnumOutputs(o_idx) }) else {
                break;
            };
            o_idx += 1;
            if let Ok(out6) = output.cast::<IDXGIOutput6>() {
                // SAFETY: `out6` is a valid `IDXGIOutput6` queried from `output`.
                if let Ok(desc) = unsafe { out6.GetDesc1() }
                    && desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn detect_hdr_active() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_gpu_and_cpu_names_cleanly() {
        assert_eq!(shorten_gpu_name("NVIDIA GeForce RTX 4070"), "RTX 4070");
        assert_eq!(shorten_gpu_name("AMD Radeon RX 7800 XT"), "RX 7800 XT");
        assert_eq!(shorten_gpu_name("AMD Radeon(TM) Graphics"), "Radeon");
        assert_eq!(shorten_gpu_name("AMD Radeon(TM) Vega 8 Graphics"), "Vega 8");
        assert_eq!(shorten_gpu_name("Intel(R) Arc(TM) A770 Graphics"), "A770");
        assert_eq!(shorten_gpu_name("Intel(R) UHD Graphics 770"), "UHD 770");
        assert_eq!(shorten_gpu_name("Intel(R) Iris(R) Xe Graphics"), "Iris Xe");
        assert_eq!(
            shorten_cpu_name("AMD Ryzen 7 7800X3D 8-Core Processor"),
            "7800X3D"
        );
        assert_eq!(vendor_from_pci_id(0x10DE), HardwareVendor::Nvidia);
        assert_eq!(vendor_from_pci_id(0x1002), HardwareVendor::Amd);
        assert_eq!(vendor_from_pci_id(0x8086), HardwareVendor::Intel);
    }
}
