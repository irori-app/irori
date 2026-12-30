//! Pure formatting and gaming-tool readiness helpers for `AboutSystemPanel`.

use gpui_kit::SharedString;
use irori_runtime::sysinfo::{GpuInfo, SoftwareVersions, UmuInfo, UmuManager};
use irori_ui::i18n::t;

/// Format a GPU's driver name and version for display.
pub fn gpu_driver(gpu: &GpuInfo) -> SharedString {
    match (&gpu.driver, &gpu.driver_version) {
        (Some(d), Some(v)) => format!("{d} {v}").into(),
        (Some(d), None) => d.clone().into(),
        _ => t("settings.sysinfo.no_driver"),
    }
}

/// Remove trademark noise from CPU brand strings while keeping model tokens intact.
pub fn clean_cpu_model(raw: &str) -> String {
    raw.replace("(R)", "")
        .replace("(TM)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shorten PCI database vendor and bracketed device names into a readable GPU title.
pub fn clean_gpu_name(gpu: &GpuInfo) -> String {
    let vendor = gpu
        .vendor_name
        .as_deref()
        .map(shorten_vendor)
        .filter(|v| !v.is_empty());
    if let Some(dev) = gpu.device_name.as_deref().filter(|s| !s.trim().is_empty()) {
        let model = dev
            .split_once('[')
            .and_then(|(_, r)| r.rsplit_once(']'))
            .map(|(m, _)| m.trim())
            .filter(|m| !m.is_empty())
            .unwrap_or(dev.trim());
        let dup = vendor.is_some_and(|v| {
            model
                .to_ascii_lowercase()
                .starts_with(&v.to_ascii_lowercase())
        });
        return match vendor.filter(|_| !dup) {
            Some(v) => format!("{v} {model}"),
            None => model.to_string(),
        };
    }
    match vendor {
        Some(v) => format!("{v} ({}:{})", gpu.vendor_id, gpu.device_id),
        None => format!("PCI {}:{}", gpu.vendor_id, gpu.device_id),
    }
}

fn shorten_vendor(vendor: &str) -> &str {
    match vendor.to_ascii_lowercase().as_str() {
        l if l.contains("advanced micro devices") || l.contains("[amd") => "AMD",
        l if l.contains("nvidia") => "NVIDIA",
        l if l.contains("intel") => "Intel",
        _ => vendor.trim(),
    }
}

/// Percentage `(0..=100, 0.0..=1.0)` of memory in use, safe when `total == 0`.
pub fn memory_percent(used: u64, total: u64) -> (u8, f32) {
    if total == 0 {
        return (0, 0.0);
    }
    let ratio = (used as f64 / total as f64).clamp(0.0, 1.0);
    ((ratio * 100.0).round() as u8, ratio as f32)
}

/// Readiness and display metadata for one entry in the Gaming tools card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStatus {
    pub name: &'static str,
    pub installed: bool,
    pub version: Option<SharedString>,
    pub source: Option<SharedString>,
}

fn plain_tool(name: &'static str, ver: Option<&str>) -> ToolStatus {
    ToolStatus {
        name,
        installed: ver.is_some(),
        version: ver.map(|v| v.to_string().into()),
        source: None,
    }
}

fn umu_manager_label(manager: UmuManager) -> SharedString {
    match manager {
        UmuManager::System => t("settings.sysinfo.umu_source_system"),
        UmuManager::Irori => "Irori".into(),
        UmuManager::Heroic => "Heroic".into(),
    }
}

fn umu_tool_status(umu: Option<&UmuInfo>) -> ToolStatus {
    match umu {
        Some(info) => ToolStatus {
            name: "umu-launcher",
            installed: true,
            version: info.version.clone().map(Into::into),
            source: Some(umu_manager_label(info.manager)),
        },
        None => ToolStatus {
            name: "umu-launcher",
            installed: false,
            version: None,
            source: None,
        },
    }
}

/// Compute host-relevant gaming helper tool readiness rows for explicit OS flags.
pub fn host_gaming_tools_for(
    software: &SoftwareVersions,
    is_linux: bool,
    is_windows: bool,
) -> Vec<ToolStatus> {
    [
        plain_tool("Wine", software.wine.as_deref()),
        umu_tool_status(software.umu.as_ref()),
        plain_tool("gamescope", software.gamescope.as_deref()),
        plain_tool("MangoHud", software.mangohud.as_deref()),
        plain_tool("GameMode", software.gamemode.as_deref()),
    ]
    .into_iter()
    .filter(|tool| is_linux || (tool.name == "Wine" && !is_windows))
    .collect()
}

/// Host-relevant gaming helper tools shown in the readiness strip.
pub fn host_gaming_tools(software: &SoftwareVersions) -> Vec<ToolStatus> {
    host_gaming_tools_for(software, cfg!(target_os = "linux"), cfg!(windows))
}
