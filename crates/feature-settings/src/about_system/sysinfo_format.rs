//! Pure formatting and gaming-tool readiness helpers for `AboutSystemPanel`.

use gpui_kit::SharedString;
use irori_runtime::sysinfo::{GpuInfo, SoftwareVersions, UmuInfo, UmuManager};
use irori_ui::i18n::t;

pub(super) fn gpu_driver(gpu: &GpuInfo) -> SharedString {
    match (&gpu.driver, &gpu.driver_version) {
        (Some(d), Some(v)) => format!("{d} {v}").into(),
        (Some(d), None) => d.clone().into(),
        _ => t("settings.sysinfo.no_driver"),
    }
}

/// Remove trademark noise from CPU brand strings while keeping model tokens intact.
pub(crate) fn clean_cpu_model(raw: &str) -> String {
    raw.replace("(R)", "")
        .replace("(TM)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shorten PCI database vendor and bracketed device names into a readable GPU title.
pub(crate) fn clean_gpu_name(gpu: &GpuInfo) -> String {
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
pub(crate) fn memory_percent(used: u64, total: u64) -> (u8, f32) {
    if total == 0 {
        return (0, 0.0);
    }
    let ratio = (used as f64 / total as f64).clamp(0.0, 1.0);
    ((ratio * 100.0).round() as u8, ratio as f32)
}

/// Readiness and display metadata for one entry in the Gaming tools card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolStatus {
    pub(crate) name: &'static str,
    pub(crate) installed: bool,
    pub(crate) version: Option<SharedString>,
    pub(crate) source: Option<SharedString>,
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

fn host_gaming_tools_for(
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
pub(crate) fn host_gaming_tools(software: &SoftwareVersions) -> Vec<ToolStatus> {
    host_gaming_tools_for(software, cfg!(target_os = "linux"), cfg!(windows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_helpers_clean_cpu_gpu_and_memory() {
        assert_eq!(
            clean_cpu_model("Intel(R) Core(TM) i5-14600K"),
            "Intel Core i5-14600K"
        );
        assert_eq!(
            clean_cpu_model("AMD   Ryzen(TM) 7 7800X3D"),
            "AMD Ryzen 7 7800X3D"
        );
        assert_eq!(
            (
                memory_percent(0, 0),
                memory_percent(50, 200),
                memory_percent(400, 200)
            ),
            ((0, 0.0), (25, 0.25), (100, 1.0))
        );
        let gpu = |v: Option<&str>, d: Option<&str>| GpuInfo {
            slot: "0000:03:00.0".into(),
            vendor_id: "1002".into(),
            device_id: "7550".into(),
            vendor_name: v.map(str::to_string),
            device_name: d.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(
            clean_gpu_name(&gpu(
                Some("Advanced Micro Devices, Inc. [AMD/ATI]"),
                Some("Navi 48 [Radeon RX 9070]")
            )),
            "AMD Radeon RX 9070"
        );
        assert_eq!(
            clean_gpu_name(&gpu(
                Some("NVIDIA Corporation"),
                Some("AD103 [GeForce RTX 4080 SUPER]")
            )),
            "NVIDIA GeForce RTX 4080 SUPER"
        );
        assert_eq!(clean_gpu_name(&gpu(None, None)), "PCI 1002:7550");
    }

    #[test]
    fn gaming_tools_surface_managed_umu_version_and_source() {
        crate::i18n::register();

        let mut sw = SoftwareVersions::default();
        let tools = host_gaming_tools_for(&sw, true, false);
        assert_eq!(
            tools[1],
            ToolStatus {
                name: "umu-launcher",
                installed: false,
                version: None,
                source: None,
            }
        );

        sw.umu = Some(UmuInfo {
            version: Some("1.4.4".into()),
            manager: UmuManager::Irori,
        });
        assert_eq!(
            host_gaming_tools_for(&sw, true, false)[1],
            ToolStatus {
                name: "umu-launcher",
                installed: true,
                version: Some("1.4.4".into()),
                source: Some("Irori".into()),
            }
        );

        sw.umu = Some(UmuInfo {
            version: Some("1.4.3".into()),
            manager: UmuManager::Heroic,
        });
        assert_eq!(
            host_gaming_tools_for(&sw, true, false)[1],
            ToolStatus {
                name: "umu-launcher",
                installed: true,
                version: Some("1.4.3".into()),
                source: Some("Heroic".into()),
            }
        );

        sw.umu = Some(UmuInfo {
            version: None,
            manager: UmuManager::System,
        });
        assert_eq!(
            host_gaming_tools_for(&sw, true, false)[1],
            ToolStatus {
                name: "umu-launcher",
                installed: true,
                version: None,
                source: Some("System".into()),
            }
        );
    }
}
