//! PCI GPU discovery from sysfs and local naming via `pci.ids`, `amdgpu.ids`,
//! and `lspci` fallback.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::time::Duration;

use irori_core::cmd_spec::CommandSpec;
use once_cell::sync::Lazy;
use regex::Regex;

use super::GpuInfo;
use crate::discovery::run_with_timeout;

fn read_hex_padded(path: &Path, width: usize) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let s = s.trim();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("{:0>width$}", s.to_ascii_lowercase()))
}

/// Display-class PCI devices from sysfs, boot GPU first, named from the local
/// `pci.ids` and `amdgpu.ids` databases.
pub fn read_gpus(root: &Path) -> Vec<GpuInfo> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut gpus: Vec<GpuInfo> = rd
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let class = std::fs::read_to_string(dir.join("class")).ok()?;
            if !class.trim().starts_with("0x03") {
                return None;
            }
            let driver = std::fs::read_link(dir.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let driver_version = driver.as_deref().and_then(driver_version);
            Some(GpuInfo {
                slot: e.file_name().to_string_lossy().into_owned(),
                vendor_id: read_hex_padded(&dir.join("vendor"), 4)?,
                device_id: read_hex_padded(&dir.join("device"), 4)?,
                revision_id: read_hex_padded(&dir.join("revision"), 2),
                subvendor_id: read_hex_padded(&dir.join("subsystem_vendor"), 4),
                subdevice_id: read_hex_padded(&dir.join("subsystem_device"), 4),
                boot_vga: std::fs::read_to_string(dir.join("boot_vga"))
                    .is_ok_and(|s| s.trim() == "1"),
                driver,
                driver_version,
                ..Default::default()
            })
        })
        .collect();
    gpus.sort_by(|a, b| b.boot_vga.cmp(&a.boot_vga).then(a.slot.cmp(&b.slot)));
    if let Some(ids) = pci_ids_file()
        && let Ok(file) = std::fs::File::open(ids)
    {
        name_gpus_from_reader(BufReader::new(file), &mut gpus);
    }
    if gpus
        .iter()
        .any(|g| g.vendor_id.eq_ignore_ascii_case("1002") && g.revision_id.is_some())
        && let Some(ids) = amdgpu_ids_file()
        && let Ok(file) = std::fs::File::open(ids)
    {
        name_amd_gpus_from_reader(BufReader::new(file), &mut gpus);
    }
    gpus
}

fn driver_version(driver: &str) -> Option<String> {
    if driver == "nvidia"
        && let Ok(text) = std::fs::read_to_string("/proc/driver/nvidia/version")
    {
        static NV: Lazy<Regex> =
            lazy_regex::lazy_regex!(r"Kernel Module\s+(?:for \S+\s+)?([\d.]+)");
        if let Some(c) = NV.captures(&text) {
            return Some(c[1].to_string());
        }
    }
    std::fs::read_to_string(format!("/sys/module/{driver}/version"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn first_file(paths: &[&str]) -> Option<PathBuf> {
    paths.iter().map(PathBuf::from).find(|p| p.is_file())
}

pub(crate) fn pci_ids_file() -> Option<PathBuf> {
    first_file(&[
        "/usr/share/hwdata/pci.ids",
        "/usr/share/misc/pci.ids",
        "/usr/share/pci.ids",
        "/run/host/usr/share/hwdata/pci.ids",
    ])
}

pub(crate) fn amdgpu_ids_file() -> Option<PathBuf> {
    first_file(&[
        "/usr/share/libdrm/amdgpu.ids",
        "/run/host/usr/share/libdrm/amdgpu.ids",
        "/usr/lib/x86_64-linux-gnu/GL/default/share/libdrm/amdgpu.ids",
        "/usr/lib/aarch64-linux-gnu/GL/default/share/libdrm/amdgpu.ids",
    ])
}

pub(crate) fn parse_hex_id(raw: &str) -> Option<u32> {
    let s = raw.trim();
    u32::from_str_radix(
        s.strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(s),
        16,
    )
    .ok()
}

pub(crate) fn amd_gpu_names_from_reader<R: BufRead>(
    mut reader: R,
    wanted: &[(u16, u8)],
) -> HashMap<(u16, u8), String> {
    let mut names = HashMap::new();
    if wanted.is_empty() {
        return names;
    }
    let unique_wanted: std::collections::HashSet<(u16, u8)> = wanted.iter().copied().collect();
    let target_count = unique_wanted.len();
    let mut buf = String::with_capacity(128);
    loop {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = buf.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut p = line.splitn(3, ',');
        let (Some(d), Some(r), Some(n)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        let (Some(d), Some(r), n) = (
            parse_hex_id(d).and_then(|v| u16::try_from(v).ok()),
            parse_hex_id(r).and_then(|v| u8::try_from(v).ok()),
            n.trim(),
        ) else {
            continue;
        };
        if !n.is_empty() && unique_wanted.contains(&(d, r)) {
            names.entry((d, r)).or_insert_with(|| n.to_string());
            if names.len() == target_count {
                break;
            }
        }
    }
    names
}

fn name_amd_gpus_from_reader<R: BufRead>(reader: R, gpus: &mut [GpuInfo]) {
    let key = |g: &GpuInfo| -> Option<(u16, u8)> {
        g.vendor_id.eq_ignore_ascii_case("1002").then_some(())?;
        let d = u16::try_from(parse_hex_id(&g.device_id)?).ok()?;
        let r = u8::try_from(parse_hex_id(g.revision_id.as_deref()?)?).ok()?;
        Some((d, r))
    };
    let wanted: Vec<_> = gpus.iter().filter_map(key).collect();
    let names = amd_gpu_names_from_reader(reader, &wanted);
    for g in gpus.iter_mut() {
        if let Some(name) = key(g).and_then(|k| names.get(&k)) {
            g.device_name = Some(name.clone());
        }
    }
}

/// Refine AMD (`1002`) GPU device names from libdrm's `amdgpu.ids` using
/// `(device_id, revision_id)`, overriding generic `pci.ids` grouped names.
pub fn name_amd_gpus(amdgpu_ids: &str, gpus: &mut [GpuInfo]) {
    name_amd_gpus_from_reader(Cursor::new(amdgpu_ids.as_bytes()), gpus);
}

/// Stream-scan a `pci.ids` reader resolving vendor, device, and preferred
/// subsystem board names for `gpus`, exiting early once every GPU is resolved.
pub(crate) fn name_gpus_from_reader<R: BufRead>(mut reader: R, gpus: &mut [GpuInfo]) {
    for g in gpus.iter_mut() {
        g.vendor_name = None;
        g.device_name = None;
    }
    if gpus.is_empty() {
        return;
    }
    let mut done = vec![false; gpus.len()];
    let mut remaining = gpus.len();
    let mut active_device: Vec<usize> = Vec::new();
    let mut in_vendor = false;
    let mut current_vendor = String::new();
    let mut buf = String::with_capacity(256);

    let finalize_active = |active: &mut Vec<usize>, done: &mut [bool], rem: &mut usize| -> bool {
        for idx in active.drain(..) {
            if let Some(flag) = done.get_mut(idx)
                && !*flag
            {
                *flag = true;
                *rem = rem.saturating_sub(1);
            }
        }
        *rem == 0
    };

    loop {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = buf.trim_end_matches(['\r', '\n']);
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if line.starts_with('C') && line.as_bytes().get(1) == Some(&b' ') {
            finalize_active(&mut active_device, &mut done, &mut remaining);
            break;
        }
        if let Some(rest) = line.strip_prefix("\t\t") {
            if active_device.is_empty() {
                continue;
            }
            let Some((sv, after_sv)) = rest.split_once(char::is_whitespace) else {
                continue;
            };
            let Some((sd, name)) = after_sv.trim_start().split_once(char::is_whitespace) else {
                continue;
            };
            let subname = name.trim();
            let mut i = 0;
            while let Some(&idx) = active_device.get(i) {
                let matched_sub = gpus.get_mut(idx).is_some_and(|g| {
                    if g.subvendor_id.as_deref() == Some(sv)
                        && g.subdevice_id.as_deref() == Some(sd)
                    {
                        g.device_name = Some(subname.to_string());
                        true
                    } else {
                        false
                    }
                });
                if matched_sub {
                    if let Some(flag) = done.get_mut(idx)
                        && !*flag
                    {
                        *flag = true;
                        remaining = remaining.saturating_sub(1);
                    }
                    active_device.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            if remaining == 0 {
                return;
            }
        } else if let Some(rest) = line.strip_prefix('\t') {
            if finalize_active(&mut active_device, &mut done, &mut remaining) {
                return;
            }
            if !in_vendor {
                continue;
            }
            let (dev_id, dev_name) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let dev_name = dev_name.trim();
            for (idx, g) in gpus.iter_mut().enumerate() {
                if done.get(idx).copied().unwrap_or(true) {
                    continue;
                }
                if g.vendor_id == current_vendor && g.device_id == dev_id {
                    g.device_name = Some(dev_name.to_string());
                    if g.subvendor_id.is_some() && g.subdevice_id.is_some() {
                        active_device.push(idx);
                    } else if let Some(flag) = done.get_mut(idx) {
                        *flag = true;
                        remaining = remaining.saturating_sub(1);
                    }
                }
            }
            if remaining == 0 {
                return;
            }
        } else {
            if finalize_active(&mut active_device, &mut done, &mut remaining) {
                return;
            }
            let (vend_id, vend_name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let vend_name = vend_name.trim();
            let mut matched = false;
            for (idx, g) in gpus.iter_mut().enumerate() {
                if g.vendor_id == vend_id {
                    g.vendor_name = Some(vend_name.to_string());
                    if !done.get(idx).copied().unwrap_or(true) {
                        matched = true;
                    }
                }
            }
            if matched {
                in_vendor = true;
                current_vendor.clear();
                current_vendor.push_str(vend_id);
            } else {
                in_vendor = false;
            }
        }
    }
    finalize_active(&mut active_device, &mut done, &mut remaining);
}

/// Fill vendor/device names from a `pci.ids` document. The subsystem name is
/// preferred for the device when listed (it carries the board name).
pub fn name_gpus(pci_ids: &str, gpus: &mut [GpuInfo]) {
    name_gpus_from_reader(Cursor::new(pci_ids.as_bytes()), gpus);
}

pub(super) async fn name_gpus_with_lspci(gpus: &mut [GpuInfo]) {
    let Ok(lspci) = which::which("lspci") else {
        return;
    };
    for g in gpus.iter_mut().filter(|g| g.device_name.is_none()) {
        let spec = CommandSpec::new(&lspci).args(["-mm", "-s", g.slot.as_str()]);
        let Some(res) = run_with_timeout(&spec, Duration::from_secs(5)).await else {
            continue;
        };
        let fields = irori_core::cmd_spec::split_args(res.stdout.lines().next().unwrap_or(""));
        if fields.len() >= 4 {
            g.vendor_name.get_or_insert_with(|| fields[2].clone());
            g.device_name = Some(fields[3].clone());
        }
    }
}
