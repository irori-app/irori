//! Fast, zero-subprocess Vulkan ICD discovery and version detection on Linux,
//! plus a lazy, on-demand `vulkaninfo --summary` probe for full device reports.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use irori_core::cmd_spec::CommandSpec;
use once_cell::sync::Lazy;
use regex::Regex;
use tokio::sync::{Mutex as AsyncMutex, OnceCell};

use super::{GpuInfo, VulkanInfo};
use crate::discovery::run_with_timeout;

/// Upper bound for a single Vulkan ICD JSON manifest (~200 B in practice).
const MAX_ICD_MANIFEST_BYTES: u64 = 64 * 1024;
const LOADER_PATHS: &[&str] = &[
    "/usr/lib64/libvulkan.so.1",
    "/usr/lib/libvulkan.so.1",
    "/usr/lib/x86_64-linux-gnu/libvulkan.so.1",
    "/usr/lib/aarch64-linux-gnu/libvulkan.so.1",
    "/app/lib/libvulkan.so.1",
    "/usr/lib/x86_64-linux-gnu/GL/default/lib/libvulkan.so.1",
    "/run/opengl-driver/lib/libvulkan.so.1",
    "/run/host/usr/lib/libvulkan.so.1",
    "/run/host/usr/lib64/libvulkan.so.1",
];
const STANDARD_ICD_DIRS: &[&str] = &[
    "/usr/share/vulkan/icd.d",
    "/etc/vulkan/icd.d",
    "/usr/local/share/vulkan/icd.d",
    "/run/opengl-driver/share/vulkan/icd.d",
    "/run/host/usr/share/vulkan/icd.d",
    "/usr/lib/x86_64-linux-gnu/GL/vulkan/icd.d",
    "/usr/lib/aarch64-linux-gnu/GL/vulkan/icd.d",
];

pub(super) type VulkanSummary = (Option<String>, Vec<(String, String)>);
/// `(vendor_id_hex, kernel_driver)` for PCI display devices.
pub(super) type PciGpuHint = (String, Option<String>);

static VULKAN_API_VERSION: OnceCell<Option<(u32, u32)>> = OnceCell::const_new();
static VULKAN_PROBE_CACHE: parking_lot::Mutex<Option<VulkanSummary>> =
    parking_lot::Mutex::new(None);
static VULKAN_PROBE_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

/// Lightweight sysfs scan of display-class PCI devices (`0x03*`) for scoping
/// distro-installed Mesa ICDs to GPUs present on this machine.
pub(super) fn read_pci_gpu_hints(root: &Path) -> Vec<PciGpuHint> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let d = e.path();
            let cls = std::fs::read_to_string(d.join("class")).ok()?;
            cls.trim().starts_with("0x03").then_some(())?;
            let raw = std::fs::read_to_string(d.join("vendor")).ok()?;
            let vendor = format!(
                "{:0>4}",
                raw.trim().trim_start_matches("0x").to_ascii_lowercase()
            );
            let drv = std::fs::read_link(d.join("driver")).ok().and_then(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
            });
            Some((vendor, drv))
        })
        .collect()
}

fn push_dir_jsons(dir: &Path, out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.is_file())
        .collect();
    entries.sort();
    out.extend(entries.into_iter().filter(|p| seen.insert(p.clone())));
}

fn push_env_paths(raw: &OsString, out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
    for p in std::env::split_paths(raw) {
        if p.is_dir() {
            push_dir_jsons(&p, out, seen);
        } else if p.is_file() && seen.insert(p.clone()) {
            out.push(p);
        }
    }
}

/// Discover Vulkan ICD manifests following the Khronos Linux loader search order.
pub(super) fn discover_icd_paths_with(
    env: impl Fn(&str) -> Option<OsString>,
    host_defaults: bool,
    fallback_dirs: &[&Path],
) -> (Vec<PathBuf>, bool) {
    let get = |k: &str| env(k).filter(|v| !v.is_empty());
    let (mut paths, mut seen) = (Vec::new(), HashSet::new());
    let override_var = get("VK_DRIVER_FILES").or_else(|| get("VK_ICD_FILENAMES"));
    if let Some(raw) = &override_var {
        push_env_paths(raw, &mut paths, &mut seen);
    } else {
        let (mut dirs, mut seen_d) = (Vec::new(), HashSet::new());
        let mut add = |p: PathBuf| {
            if !p.as_os_str().is_empty() && seen_d.insert(p.clone()) {
                dirs.push(p);
            }
        };
        let home = get("HOME").map(PathBuf::from);
        let xdg = [
            (
                "XDG_CONFIG_HOME",
                ".config",
                "XDG_CONFIG_DIRS",
                &["/etc/xdg/vulkan/icd.d", "/etc/vulkan/icd.d"][..],
            ),
            (
                "XDG_DATA_HOME",
                ".local/share",
                "XDG_DATA_DIRS",
                &["/usr/local/share/vulkan/icd.d", "/usr/share/vulkan/icd.d"][..],
            ),
        ];
        for (hk, hrel, dk, defaults) in xdg {
            if let Some(d) = get(hk)
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|h| h.join(hrel)))
            {
                add(d.join("vulkan/icd.d"));
            }
            if let Some(v) = get(dk) {
                std::env::split_paths(&v).for_each(|b| add(b.join("vulkan/icd.d")));
            } else if host_defaults {
                defaults.iter().for_each(|d| add(PathBuf::from(d)));
            }
        }
        fallback_dirs.iter().for_each(|d| add(d.to_path_buf()));
        dirs.iter()
            .for_each(|d| push_dir_jsons(d, &mut paths, &mut seen));
    }
    if let Some(raw) = get("VK_ADD_DRIVER_FILES") {
        push_env_paths(&raw, &mut paths, &mut seen);
    }
    (paths, override_var.is_some())
}

/// Parse a Vulkan `api_version` (`"1.4.363"` or `"1.3"`) into `(major, minor, patch)`.
pub(super) fn parse_api_version(raw: &str) -> Option<(u32, u32, u32)> {
    let mut p = raw.trim().split('.');
    let (maj, min) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    let patch = p.next().map_or(Some(0), |s| s.parse().ok())?;
    p.next().is_none().then_some((maj, min, patch))
}

fn is_software_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    ["lavapipe", "swiftshader", "llvmpipe"]
        .iter()
        .any(|k| l.contains(k))
        || l.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|t| t == "lvp")
}

/// Vendor tag (`0` = other, `1` = nvidia, `2` = nouveau, `3` = amd, `4` = intel, `5` = virtio).
fn vendor_tag(name: &str) -> u8 {
    let mut tag = 0;
    for tok in name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
    {
        match tok {
            "nouveau" | "nvk" => return 2,
            "nvidia" => tag = 1,
            "radeon" | "amd" | "radv" => tag = 3,
            t if t.starts_with("amdvlk") => tag = 3,
            "intel" | "hasvk" | "anv" => tag = 4,
            "virtio" | "venus" => tag = 5,
            _ => {}
        }
    }
    tag
}

fn vendor_matches_pci(tag: u8, gpus: &[PciGpuHint]) -> bool {
    match tag {
        1 => gpus
            .iter()
            .any(|(v, d)| v == "10de" && d.as_deref().is_none_or(|n| n == "nvidia")),
        2 => gpus.iter().any(|(v, d)| {
            v == "10de" && d.as_deref().is_none_or(|n| n == "nouveau" || n == "nova")
        }),
        3 => gpus.iter().any(|(v, _)| v == "1002"),
        4 => gpus.iter().any(|(v, _)| v == "8086"),
        5 => gpus.iter().any(|(v, _)| v == "1af4"),
        _ => true,
    }
}

fn read_icd_manifest(path: &Path) -> Option<(u8, (u32, u32, u32), String)> {
    if std::fs::metadata(path).ok()?.len() > MAX_ICD_MANIFEST_BYTES {
        return None;
    }
    let root: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let icd = root.get("ICD")?;
    let file = path.file_name()?.to_string_lossy();
    let lib = icd
        .get("library_path")
        .and_then(|v| v.as_str())
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str());
    if is_software_name(&file) || lib.is_some_and(is_software_name) {
        return None;
    }
    let raw = icd.get("api_version")?.as_str()?.trim().to_string();
    let ver = parse_api_version(&raw)?;
    let tag = match vendor_tag(&file) {
        0 => lib.map_or(0, vendor_tag),
        t => t,
    };
    Some((tag, ver, raw))
}

/// Scan ICD manifests with the given env lookup and PCI GPU hints.
pub(super) fn probe_icds_with(
    env: impl Fn(&str) -> Option<OsString>,
    host_defaults: bool,
    fallback_dirs: &[&Path],
    pci_gpus: &[PciGpuHint],
) -> (Vec<String>, Option<String>) {
    let (paths, is_override) = discover_icd_paths_with(env, host_defaults, fallback_dirs);
    let mut names: Vec<String> = paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names.dedup();
    let parsed: Vec<_> = paths.iter().filter_map(|p| read_icd_manifest(p)).collect();
    let best = if !is_override && !pci_gpus.is_empty() {
        parsed
            .iter()
            .filter(|(t, _, _)| vendor_matches_pci(*t, pci_gpus))
            .max_by_key(|(_, v, _)| *v)
            .or_else(|| parsed.iter().max_by_key(|(_, v, _)| *v))
    } else {
        parsed.iter().max_by_key(|(_, v, _)| *v)
    }
    .map(|(_, _, raw)| raw.clone());
    (names, best)
}

pub(super) fn probe_host_icds(gpus: &[GpuInfo]) -> VulkanInfo {
    let loader = LOADER_PATHS.iter().any(|p| Path::new(p).exists());
    let dirs: Vec<&Path> = STANDARD_ICD_DIRS.iter().map(Path::new).collect();
    let hints: Vec<PciGpuHint> = gpus
        .iter()
        .map(|g| {
            (
                g.vendor_id.to_ascii_lowercase(),
                g.driver.as_deref().map(str::to_ascii_lowercase),
            )
        })
        .collect();
    let (icds, icd_api_version) = probe_icds_with(|k| std::env::var_os(k), true, &dirs, &hints);
    VulkanInfo {
        loader,
        icds,
        icd_api_version,
        instance_version: None,
        devices: Vec::new(),
    }
}

/// Highest Vulkan API version `(major, minor)` of any physical GPU (for
/// DXVK/VKD3D builds). Reads ICD JSON manifests in-process without spawning `vulkaninfo`.
pub async fn vulkan_api_version() -> Option<(u32, u32)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    *VULKAN_API_VERSION
        .get_or_init(|| async {
            irori_core::task::spawn_blocking(|| {
                let dirs: Vec<&Path> = STANDARD_ICD_DIRS.iter().map(Path::new).collect();
                let is_override = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"]
                    .iter()
                    .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
                let hints = if is_override {
                    Vec::new()
                } else {
                    read_pci_gpu_hints(Path::new("/sys/bus/pci/devices"))
                };
                probe_icds_with(|k| std::env::var_os(k), true, &dirs, &hints)
                    .1
                    .as_deref()
                    .and_then(parse_api_version)
                    .map(|(maj, min, _)| (maj, min))
            })
            .await
            .ok()
            .flatten()
        })
        .await
}

/// Parse `vulkaninfo --summary`: instance version and `(deviceName, apiVersion)` pairs.
pub fn parse_vulkan_summary(text: &str) -> VulkanSummary {
    static INSTANCE: Lazy<Regex> = lazy_regex::lazy_regex!(r"Vulkan Instance Version:\s*([\d.]+)");
    let instance = INSTANCE.captures(text).map(|c| c[1].to_string());
    let (mut devices, mut api) = (Vec::new(), None);
    for line in text.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("apiVersion") {
            api = Some(
                v.trim_start_matches([' ', '='])
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .into(),
            );
        } else if let Some(n) = line.strip_prefix("deviceName") {
            devices.push((
                n.trim_start_matches([' ', '=']).trim().into(),
                api.take().unwrap_or_default(),
            ));
        }
    }
    (instance, devices)
}

/// Whether the on-demand `vulkaninfo --summary` probe has run since the last refresh.
pub fn has_probed_vulkan_details() -> bool {
    VULKAN_PROBE_CACHE.lock().is_some()
}

pub(super) fn cached_vulkan_summary() -> Option<VulkanSummary> {
    VULKAN_PROBE_CACHE.lock().clone()
}

pub(super) fn clear_vulkan_probe_cache() {
    *VULKAN_PROBE_CACHE.lock() = None;
}

pub(super) async fn probe_vulkan_summary_cached() -> VulkanSummary {
    if let Some(cached) = cached_vulkan_summary() {
        return cached;
    }
    let _guard = VULKAN_PROBE_LOCK.lock().await;
    if let Some(cached) = cached_vulkan_summary() {
        return cached;
    }
    let summary = if cfg!(target_os = "linux")
        && let Ok(bin) = which::which("vulkaninfo")
    {
        run_with_timeout(
            &CommandSpec::new(bin).arg("--summary"),
            Duration::from_secs(10),
        )
        .await
        .map_or_else(Default::default, |r| parse_vulkan_summary(&r.stdout))
    } else {
        VulkanSummary::default()
    };
    *VULKAN_PROBE_CACHE.lock() = Some(summary.clone());
    summary
}
