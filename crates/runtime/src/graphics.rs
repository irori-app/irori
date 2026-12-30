//! The host's graphics, as far as per-game GPU options need it: the graphics
//! cards (`/sys/class/drm`, named from `pci.ids`), NVIDIA's driver and its
//! Smooth Motion layer, lsfg-vk with Lossless Scaling's DLL, and MAKO
//! Renderer's launcher. Also the variables those options set
//! ([`graphics_env`]).
//!
//! Everything here is Linux only; elsewhere [`HostGraphics::probe`] finds
//! nothing. Probing reads a few small sysfs and manifest files plus `pci.ids`,
//! so it runs on a blocking thread, never the UI thread or a runtime worker.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use irori_settings_schema::{AppSettings, FrameGenLayer, GameSettings};

use crate::env::{EnvMap, HostEnv};

/// PCI vendor ids.
const NVIDIA: u16 = 0x10de;
const AMD: u16 = 0x1002;
const INTEL: u16 = 0x8086;

/// Smooth Motion's Vulkan layer, shipped with NVIDIA's driver from 575.
const SMOOTH_MOTION_LAYER: &str = "VK_LAYER_NV_present";
/// `afmf-linux` implicit Vulkan layer name.
const AFMF_LAYER: &str = "VK_LAYER_AFMF";
/// The first NVIDIA driver with Smooth Motion on Linux.
pub const SMOOTH_MOTION_DRIVER: u32 = 575;
/// lsfg-vk 2's layer manifest. Version 1 used [`LSFG_V1_MANIFEST`] and
/// another configuration, which Irori doesn't write.
const LSFG_MANIFEST: &str = "VkLayer_LSFGVK_frame_generation.json";
const LSFG_V1_MANIFEST: &str = "VkLayer_LS_frame_generation.json";
/// Lossless Scaling's folder in a Steam library. Its "lsfg-vk" branch ships
/// `lsfg-vk.dll`; the regular build's `Lossless.dll` also works.
const LOSSLESS_FOLDER: &str = "Lossless Scaling";
const LOSSLESS_DLLS: [&str; 2] = ["lsfg-vk.dll", "Lossless.dll"];
/// MAKO Renderer's launchers: the standalone install's, then MAKO Decky's.
/// MAKO only runs in a game started through one: it enables its layer from a
/// folder of its own and keeps lsfg-vk's layers out of the game.
const MAKO_LAUNCHERS: [&str; 2] = ["mako-launch", "mako-run"];

/// One graphics card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuAdapter {
    /// PCI address (`0000:03:00.0`), what `iroriGpu` stores.
    pub slot: String,
    pub vendor: u16,
    pub device: u16,
    /// Kernel driver (`amdgpu`, `i915`, `xe`, `nouveau`, `nvidia`).
    pub driver: String,
    /// The card the firmware showed the boot screen on; usually the one
    /// driving the desktop.
    pub boot_vga: bool,
    /// Model from `pci.ids` ("Navi 31 [Radeon RX 7900 XT/7900 XTX]").
    pub model: Option<String>,
}

impl GpuAdapter {
    /// Vendor name, never translated; empty for vendors Irori doesn't know.
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor {
            NVIDIA => "NVIDIA",
            AMD => "AMD",
            INTEL => "Intel",
            0x1af4 => "Virtio",
            0x15ad => "VMware",
            0x1414 => "Microsoft",
            0x1a03 => "ASPEED",
            0x5143 => "Qualcomm",
            _ => "",
        }
    }

    /// `vendor:device` in hex, as Mesa's `MESA_VK_DEVICE_SELECT` takes it.
    pub fn pci_id(&self) -> String {
        format!("{:04x}:{:04x}", self.vendor, self.device)
    }

    /// Whether NVIDIA's own driver runs the card (not nouveau or NVK).
    pub fn nvidia_driver(&self) -> bool {
        self.vendor == NVIDIA && self.driver == "nvidia"
    }

    /// Whether the card is a GeForce RTX 40 series (Ada) or newer, which
    /// Smooth Motion needs. NVIDIA numbers device ids by generation: Ada's
    /// start at 0x2684 (AD102), and every later generation is above them.
    pub fn ada_or_newer(&self) -> bool {
        self.vendor == NVIDIA && self.device >= 0x2684
    }

    /// Name for people: "AMD Radeon RX 7900 XT", "NVIDIA GeForce RTX 4070".
    /// `pci.ids` puts the marketing name in brackets after the chip's.
    pub fn name(&self) -> String {
        let model = self.model.as_deref().map(|m| {
            match (m.find('['), m.rfind(']')) {
                (Some(a), Some(b)) if b > a + 1 => m.get(a + 1..b).unwrap_or(m),
                _ => m,
            }
            .trim()
        });
        let vendor = self.vendor_name();
        match model {
            Some(m) if m.starts_with(vendor) => m.to_string(),
            Some(m) if vendor.is_empty() => m.to_string(),
            Some(m) => format!("{vendor} {m}"),
            None if vendor.is_empty() => self.pci_id(),
            None => format!("{vendor} {}", self.pci_id()),
        }
    }

    /// `DRI_PRIME` value selecting this card by its PCI address.
    pub fn dri_prime(&self) -> String {
        format!("pci-{}", self.slot.replace([':', '.'], "_"))
    }
}

/// An lsfg-vk installation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LsfgVk {
    /// The layer manifest.
    pub manifest: PathBuf,
    /// lsfg-vk 2 or newer, which reads per-game settings from the
    /// environment. Irori only drives these.
    pub current: bool,
    /// Installed `lsfg-vk` version when known (for example `"2.1.0"` from
    /// Irori's managed `~/.local/lib/lsfg-vk/version.json`).
    pub version: Option<String>,
    /// True when the active manifest points at Irori's user-scope install
    /// under `~/.local/lib/lsfg-vk/`.
    pub managed: bool,
    /// Lossless Scaling's DLL, when Irori found it. lsfg-vk also looks in
    /// the usual Steam folders itself.
    pub dll: Option<PathBuf>,
}

/// What [`HostGraphics::probe`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostGraphics {
    /// Graphics cards, in the kernel's order.
    pub adapters: Vec<GpuAdapter>,
    /// The loaded NVIDIA driver's version ("580.95.05").
    pub nvidia_driver: Option<String>,
    /// NVIDIA's Smooth Motion layer is installed.
    pub smooth_motion_layer: bool,
    pub lsfg: Option<LsfgVk>,
    /// MAKO Renderer's launcher (`mako-launch` or `mako-run`).
    pub mako: Option<PathBuf>,
    /// Installed MAKO Renderer version when managed by Irori.
    pub mako_version: Option<String>,
    /// True when MAKO Renderer is installed in user scope by Irori.
    pub mako_managed: bool,
    /// `afmf-linux` implicit Vulkan layer (`VK_LAYER_AFMF`) is installed.
    pub afmf: bool,
    /// Installed `afmf-linux` version when managed by Irori.
    pub afmf_version: Option<String>,
    /// True when `afmf-linux` is installed in user scope by Irori.
    pub afmf_managed: bool,
}

impl HostGraphics {
    /// Probe everything (the settings screens). Blocking.
    pub fn probe(app: &AppSettings) -> Self {
        Self::probe_parts(app, &HostEnv::current(), true, true)
    }

    /// Map detected host graphics layers and pending managed update strings
    /// into a UI-ready [`crate::frame_gen_install::FrameGenToolStatus`].
    pub fn frame_gen_tool_status(
        &self,
        pending: [Option<String>; 3],
    ) -> crate::frame_gen_install::FrameGenToolStatus {
        let [lsfg_avail, mako_avail, afmf_avail] = pending;
        let lsfg = self.lsfg.as_ref();
        let lsfg_vk_installed = lsfg.is_some_and(|l| l.current);
        let lsfg_vk_version = lsfg.and_then(|l| l.version.clone());
        let lsfg_vk_update_available = crate::frame_gen_install::filter_managed_update(
            lsfg.is_some_and(|l| l.current && l.managed),
            lsfg_vk_version.as_deref(),
            lsfg_avail,
        );
        let mako_version = self.mako_version.clone();
        let mako_update_available = crate::frame_gen_install::filter_managed_update(
            self.mako.is_some() && self.mako_managed,
            mako_version.as_deref(),
            mako_avail,
        );
        let afmf_version = self.afmf_version.clone();
        let afmf_update_available = crate::frame_gen_install::filter_managed_update(
            self.afmf && self.afmf_managed,
            afmf_version.as_deref(),
            afmf_avail,
        );
        crate::frame_gen_install::FrameGenToolStatus {
            lsfg_vk_installed,
            lsfg_vk_version,
            lsfg_vk_update_available,
            lsfg_dll_found: lsfg.is_some_and(|l| l.dll.is_some()),
            mako_installed: self.mako.is_some(),
            mako_version,
            mako_update_available,
            afmf_installed: self.afmf,
            afmf_version,
            afmf_update_available,
            has_amd_gpu: self.adapters.iter().any(|a| a.vendor == 0x1002),
            has_nvidia_gpu: self.adapters.iter().any(|a| a.vendor == 0x10de),
        }
    }

    /// Probe host graphics and pending managed frame-generation updates.
    pub fn probe_frame_gen_status(
        app: &AppSettings,
    ) -> crate::frame_gen_install::FrameGenToolStatus {
        use crate::frame_gen_install::{FrameGenTool, load_tool_update_state};
        let host = Self::probe(app);
        host.frame_gen_tool_status([
            load_tool_update_state(FrameGenTool::LsfgVk).available_update,
            load_tool_update_state(FrameGenTool::Mako).available_update,
            load_tool_update_state(FrameGenTool::Afmf).available_update,
        ])
    }

    /// Probe only what `settings` uses (a launch). Blocking.
    /// Whether `probe_for` will perform any filesystem or Steam-library I/O
    /// for `settings`. Callers can skip `spawn_blocking` and settings clones
    /// when false.
    pub fn needs_probe(settings: &GameSettings) -> bool {
        cfg!(target_os = "linux")
            && (!settings.gpu.trim().is_empty()
                || settings.nvidia_prime
                || settings.lsfg.enabled
                || settings.afmf.enabled)
    }

    pub fn probe_for(app: &AppSettings, settings: &GameSettings, host: &HostEnv) -> Self {
        Self::probe_parts(
            app,
            host,
            !settings.gpu.trim().is_empty() || settings.nvidia_prime,
            settings.lsfg.enabled || settings.afmf.enabled,
        )
    }

    fn probe_parts(app: &AppSettings, host: &HostEnv, gpus: bool, lsfg: bool) -> Self {
        if !cfg!(target_os = "linux") {
            return Self::default();
        }
        let mut found = Self::default();
        if gpus {
            let (adapters, nvidia_driver) = cached_host_gpus();
            found.adapters = adapters.clone();
            found.nvidia_driver = nvidia_driver.clone();
            let dirs = implicit_layer_dirs(host, &crate::locations::home());
            found.smooth_motion_layer = has_layer(&dirs, SMOOTH_MOTION_LAYER);
        }
        if lsfg {
            let home = crate::locations::home();
            let data_home =
                crate::frame_gen_install::resolve_data_home(host.get("XDG_DATA_HOME"), &home);
            let dirs = implicit_layer_dirs(host, &home);
            let libraries = crate::vdf::steam_libraries(&crate::locations::steam_path(app));
            found.lsfg = find_lsfg(&dirs, &libraries, host);
            found.mako = find_mako(host, &home);
            found.mako_managed = crate::frame_gen_install::is_managed_tool_installed(
                crate::frame_gen_install::FrameGenTool::Mako,
                &home,
                &data_home,
            );
            found.mako_version = found
                .mako_managed
                .then(|| {
                    crate::frame_gen_install::read_managed_tool_version(
                        crate::frame_gen_install::FrameGenTool::Mako,
                        &home,
                    )
                })
                .flatten();
            found.afmf = has_layer(&dirs, AFMF_LAYER);
            found.afmf_managed = crate::frame_gen_install::is_managed_tool_installed(
                crate::frame_gen_install::FrameGenTool::Afmf,
                &home,
                &data_home,
            );
            found.afmf_version = found
                .afmf_managed
                .then(|| {
                    crate::frame_gen_install::read_managed_tool_version(
                        crate::frame_gen_install::FrameGenTool::Afmf,
                        &home,
                    )
                })
                .flatten();
        }
        found
    }

    /// The card at a PCI address.
    pub fn adapter(&self, slot: &str) -> Option<&GpuAdapter> {
        let slot = slot.trim();
        self.adapters.iter().find(|a| a.slot == slot)
    }

    /// Whether a card runs on NVIDIA's own driver.
    pub fn has_nvidia_driver(&self) -> bool {
        self.adapters.iter().any(GpuAdapter::nvidia_driver)
    }

    /// The NVIDIA driver's major version (580 for "580.95.05").
    pub fn nvidia_major(&self) -> Option<u32> {
        self.nvidia_driver
            .as_deref()?
            .split('.')
            .next()?
            .parse()
            .ok()
    }

    /// Why Smooth Motion can't run here; `None` when it can.
    pub fn smooth_motion_blocker(&self) -> Option<SmoothMotionBlocker> {
        if !self.has_nvidia_driver() {
            return Some(SmoothMotionBlocker::NoNvidia);
        }
        if !self
            .adapters
            .iter()
            .any(|a| a.nvidia_driver() && a.ada_or_newer())
        {
            return Some(SmoothMotionBlocker::OldCard);
        }
        if !self.smooth_motion_layer {
            return Some(SmoothMotionBlocker::OldDriver);
        }
        None
    }

    /// Why lsfg-vk frame generation can't run here; `None` when it can.
    pub fn lsfg_blocker(&self) -> Option<LsfgBlocker> {
        match &self.lsfg {
            None => Some(LsfgBlocker::NotInstalled),
            Some(l) if !l.current => Some(LsfgBlocker::Outdated),
            Some(l) if l.dll.is_none() => Some(LsfgBlocker::NoLosslessScaling),
            Some(_) => None,
        }
    }

    /// Why no frame generation layer can run here; `None` when lsfg-vk or
    /// MAKO can. MAKO needs no Lossless Scaling: its own model is the
    /// default.
    pub fn frame_generation_blocker(&self) -> Option<LsfgBlocker> {
        if self.mako.is_some() {
            return None;
        }
        self.lsfg_blocker()
    }
}

/// Why Smooth Motion is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmoothMotionBlocker {
    /// No card runs on NVIDIA's own driver.
    NoNvidia,
    /// NVIDIA cards older than the GeForce RTX 40 series.
    OldCard,
    /// The driver has no Smooth Motion layer (older than 575).
    OldDriver,
}

/// Why lsfg-vk frame generation is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LsfgBlocker {
    NotInstalled,
    /// lsfg-vk 1, which takes its settings another way.
    Outdated,
    /// Lossless Scaling (whose DLL lsfg-vk runs) isn't in a Steam library.
    NoLosslessScaling,
}

/// Hardware PCI adapters and the loaded kernel NVIDIA driver version are
/// immutable for the lifetime of the process; probe them once via streaming
/// `BufReader` scans instead of re-reading ~1.5 MiB `pci.ids` on every call.
fn cached_host_gpus() -> &'static (Vec<GpuAdapter>, Option<String>) {
    static CACHED: OnceLock<(Vec<GpuAdapter>, Option<String>)> = OnceLock::new();
    CACHED.get_or_init(|| {
        let mut pci_reader = crate::sysinfo::pci::pci_ids_file()
            .and_then(|p| std::fs::File::open(p).ok())
            .map(BufReader::new);
        let mut amd_reader = crate::sysinfo::pci::amdgpu_ids_file()
            .and_then(|p| std::fs::File::open(p).ok())
            .map(BufReader::new);
        let adapters = adapters_in_from_readers(
            Path::new("/sys/class/drm"),
            pci_reader.as_mut().map(|r| r as &mut dyn BufRead),
            amd_reader.as_mut().map(|r| r as &mut dyn BufRead),
        );
        let nvidia_driver = std::fs::read_to_string("/sys/module/nvidia/version")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        (adapters, nvidia_driver)
    })
}

pub fn adapters_in(drm: &Path, pci_ids: Option<&str>) -> Vec<GpuAdapter> {
    adapters_in_with_ids(drm, pci_ids, None)
}

/// Like [`adapters_in`], also refining AMD (`1002`) models using `amdgpu.ids`.
pub fn adapters_in_with_ids(
    drm: &Path,
    pci_ids: Option<&str>,
    amdgpu_ids: Option<&str>,
) -> Vec<GpuAdapter> {
    let mut pci_cursor = pci_ids.map(|s| Cursor::new(s.as_bytes()));
    let mut amd_cursor = amdgpu_ids.map(|s| Cursor::new(s.as_bytes()));
    adapters_in_from_readers(
        drm,
        pci_cursor.as_mut().map(|r| r as &mut dyn BufRead),
        amd_cursor.as_mut().map(|r| r as &mut dyn BufRead),
    )
}

fn adapters_in_from_readers(
    drm: &Path,
    pci_ids: Option<&mut dyn BufRead>,
    amdgpu_ids: Option<&mut dyn BufRead>,
) -> Vec<GpuAdapter> {
    let Ok(entries) = std::fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut cards: Vec<(u32, GpuAdapter, Option<u8>)> = entries
        .flatten()
        .filter_map(|e| {
            let n: u32 = e
                .file_name()
                .to_string_lossy()
                .strip_prefix("card")?
                .parse()
                .ok()?;
            let dev = e.path().join("device");
            let mut a = parse_uevent(&std::fs::read_to_string(dev.join("uevent")).ok()?)?;
            a.boot_vga =
                std::fs::read_to_string(dev.join("boot_vga")).is_ok_and(|v| v.trim() == "1");
            let rev = std::fs::read_to_string(dev.join("revision"))
                .ok()
                .and_then(|s| crate::sysinfo::pci::parse_hex_id(&s))
                .and_then(|v| u8::try_from(v).ok());
            Some((n, a, rev))
        })
        .collect();
    irori_core::util::sort_by_key(&mut cards, |(n, _, _)| *n);
    let mut adapters: Vec<(GpuAdapter, Option<u8>)> = Vec::new();
    for (_, a, rev) in cards {
        if !adapters.iter().any(|(b, _)| b.slot == a.slot) {
            adapters.push((a, rev));
        }
    }
    if let Some(reader) = pci_ids {
        let wanted: Vec<_> = adapters.iter().map(|(a, _)| (a.vendor, a.device)).collect();
        let names = model_names_from_reader(reader, &wanted);
        adapters
            .iter_mut()
            .for_each(|(a, _)| a.model = names.get(&(a.vendor, a.device)).cloned());
    }
    if let Some(reader) = amdgpu_ids {
        let wanted: Vec<_> = adapters
            .iter()
            .filter_map(|(a, r)| (a.vendor == AMD).then_some(*r)?.map(|r| (a.device, r)))
            .collect();
        let names = crate::sysinfo::pci::amd_gpu_names_from_reader(reader, &wanted);
        for (a, rev) in &mut adapters {
            if a.vendor == AMD
                && let Some(n) = rev.and_then(|r| names.get(&(a.device, r)))
            {
                a.model = Some(n.clone());
            }
        }
    }
    adapters.into_iter().map(|(a, _)| a).collect()
}

/// A PCI device's `uevent`: `PCI_SLOT_NAME`, `PCI_ID` and `DRIVER`.
fn parse_uevent(text: &str) -> Option<GpuAdapter> {
    let (mut adapter, mut ids) = (GpuAdapter::default(), None);
    for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
        match key {
            "PCI_SLOT_NAME" => adapter.slot = value.trim().to_string(),
            "DRIVER" => adapter.driver = value.trim().to_string(),
            "PCI_ID" => {
                let (v, d) = value.trim().split_once(':')?;
                ids = Some((
                    u16::from_str_radix(v, 16).ok()?,
                    u16::from_str_radix(d, 16).ok()?,
                ));
            }
            _ => {}
        }
    }
    let (vendor, device) = ids?;
    (!adapter.slot.is_empty()).then(|| {
        (adapter.vendor, adapter.device) = (vendor, device);
        adapter
    })
}

/// Stream-scan a `pci.ids` reader for the `(vendor, device)` pairs in
/// `wanted`, stopping as soon as all unique targets are found or the class
/// section (`C `) begins.
pub(crate) fn model_names_from_reader<R: BufRead>(
    mut reader: R,
    wanted: &[(u16, u16)],
) -> HashMap<(u16, u16), String> {
    let mut names = HashMap::new();
    if wanted.is_empty() {
        return names;
    }
    let unique_wanted: HashSet<(u16, u16)> = wanted.iter().copied().collect();
    let target_count = unique_wanted.len();
    let mut vendor: Option<u16> = None;
    let mut buf = String::with_capacity(256);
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
        if let Some(rest) = line.strip_prefix('\t') {
            if let (false, Some(v), Some((id, name))) = (
                rest.starts_with('\t'),
                vendor,
                rest.split_once(char::is_whitespace),
            ) && let Ok(device) = u16::from_str_radix(id, 16)
                && unique_wanted.contains(&(v, device))
            {
                names.insert((v, device), name.trim().to_string());
                if names.len() == target_count {
                    break;
                }
            }
            continue;
        }
        if line.starts_with("C ") {
            break;
        }
        vendor = line
            .split_once(char::is_whitespace)
            .and_then(|(id, _)| u16::from_str_radix(id, 16).ok())
            .filter(|v| unique_wanted.iter().any(|(w, _)| w == v));
    }
    names
}

/// Device names from a `pci.ids` file for the `(vendor, device)` pairs
/// wanted. Vendors start a line; their devices follow, indented by one tab
/// (two tabs are subsystems).
pub fn model_names(text: &str, wanted: &[(u16, u16)]) -> HashMap<(u16, u16), String> {
    model_names_from_reader(Cursor::new(text.as_bytes()), wanted)
}

/// Folders the Vulkan loader reads implicit layers from, in its order.
pub fn implicit_layer_dirs(host: &HostEnv, home: &Path) -> Vec<PathBuf> {
    fn split(raw: &str) -> impl Iterator<Item = PathBuf> + '_ {
        raw.split(':').filter(|p| !p.is_empty()).map(PathBuf::from)
    }
    let var = |key: &str| host.get(key).filter(|v| !v.is_empty());
    let mut dirs: Vec<PathBuf> =
        std::iter::once(var("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from))
            .chain(split(var("XDG_CONFIG_DIRS").unwrap_or("/etc/xdg")))
            .chain(std::iter::once(PathBuf::from("/etc")))
            .chain(std::iter::once(
                var("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from),
            ))
            .chain(split(
                var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share"),
            ))
            .map(|r| r.join("vulkan/implicit_layer.d"))
            .collect();
    if let Some(extra) = var("VK_ADD_IMPLICIT_LAYER_PATH") {
        dirs.extend(split(extra));
    }
    dirs.dedup();
    dirs
}

/// Whether a manifest in `dirs` declares the layer `name`.
fn has_layer(dirs: &[PathBuf], name: &str) -> bool {
    let quoted = format!("\"{name}\"");
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|entries| entries.flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|text| text.contains(&quoted)))
}

/// lsfg-vk's manifest in `dirs` and Lossless Scaling's DLL: the one the
/// user points lsfg-vk at (`LSFGVK_DLL_PATH`), else the one in a Steam
/// library.
pub fn find_lsfg(dirs: &[PathBuf], libraries: &[PathBuf], host: &HostEnv) -> Option<LsfgVk> {
    let manifest = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    let (manifest, current) = match manifest(LSFG_MANIFEST) {
        Some(m) => (m, true),
        None => (manifest(LSFG_V1_MANIFEST)?, false),
    };
    let dll = host
        .get("LSFGVK_DLL_PATH")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            libraries.iter().find_map(|lib| {
                let folder = lib.join("steamapps/common").join(LOSSLESS_FOLDER);
                LOSSLESS_DLLS
                    .iter()
                    .map(|name| folder.join(name))
                    .find(|p| p.is_file())
            })
        });
    let home = crate::locations::home();
    let managed = current && crate::frame_gen_install::is_managed_lsfg_manifest(&manifest, &home);
    let version = if managed {
        crate::frame_gen_install::read_managed_lsfg_version(&home)
    } else {
        None
    };
    Some(LsfgVk {
        manifest,
        current,
        version,
        managed,
        dll,
    })
}

/// MAKO Renderer's launcher: on `PATH` (the Arch package's), else in
/// `~/.local/bin`, where its installer and MAKO Decky put it and which
/// `PATH` often lacks in a desktop session.
pub fn find_mako(host: &HostEnv, home: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = host
        .get("PATH")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect();
    dirs.push(home.join(".local/bin"));
    MAKO_LAUNCHERS
        .iter()
        .find_map(|name| dirs.iter().map(|d| d.join(name)).find(|p| is_executable(p)))
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Environment variables that route OpenGL and Vulkan to the selected GPU
/// adapter (explicit `iroriGpu` slot or discrete-GPU `nvidiaPrime` offload).
pub fn gpu_selection_env(settings: &GameSettings, graphics: &HostGraphics) -> EnvMap {
    let mut env = EnvMap::new();
    let slot = settings.gpu.trim();
    if !slot.is_empty() {
        match graphics.adapter(slot) {
            Some(card) => env.extend(select_card(card, &graphics.adapters)),
            None => tracing::warn!("graphics card {slot} not found; the system picks one"),
        }
    } else if settings.nvidia_prime
        && let Some(card) = graphics.adapters.iter().find(|a| !a.boot_vga)
    {
        env.extend(select_card(card, &graphics.adapters));
    }
    env
}

/// Variables of the GPU and frame generation options, for a Linux launch:
/// the chosen graphics card, Smooth Motion and lsfg-vk. Variables the user
/// set for the game are left out, so theirs win; the host environment's do
/// not, because these options are chosen per game.
pub fn graphics_env(settings: &GameSettings, graphics: &HostGraphics) -> EnvMap {
    let mut env = gpu_selection_env(settings, graphics);
    if settings.smooth_motion {
        env.insert("NVPRESENT_ENABLE_SMOOTH_MOTION".into(), "1".into());
        if settings.smooth_motion_graphics_queue {
            env.insert("NVPRESENT_QUEUE_FAMILY".into(), "1".into());
        }
    }
    if settings.afmf.enabled {
        crate::afmf_env::apply_afmf_env(&settings.afmf, &mut env);
    }
    let lsfg = &settings.lsfg;
    if lsfg.active_layer() == Some(FrameGenLayer::Mako) {
        crate::mako_env::apply_mako_env(lsfg, &mut env);
    } else if lsfg.active_layer() == Some(FrameGenLayer::LsfgVk) {
        // An environment profile: lsfg-vk ignores its configuration file's
        // profiles for this game.
        crate::mako_env::apply_lsfg_vk_env(lsfg, &mut env);
        if let Some(dll) = graphics.lsfg.as_ref().and_then(|l| l.dll.as_ref()) {
            env.insert("LSFGVK_DLL_PATH".into(), dll.to_string_lossy().into_owned());
        }
    }
    env.retain(|key, _| {
        !settings
            .environment_options
            .iter()
            .any(|v| v.key.trim() == key)
    });
    env
}

/// Variables that make OpenGL and Vulkan use `card`.
///
/// Mesa takes the card's PCI address in `DRI_PRIME` (OpenGL, and Vulkan
/// through its device-select layer). `MESA_VK_DEVICE_SELECT` with `!` then
/// hides the other cards from Vulkan, since DXVK and VKD3D-Proton pick a
/// discrete card over an integrated one whatever order they're listed in;
/// it names cards by model, so it is left out when two cards are the same
/// model. NVIDIA's driver renders on its card through PRIME render offload
/// and steps aside with `__VK_LAYER_NV_optimus` when another card is
/// chosen.
fn select_card(card: &GpuAdapter, all: &[GpuAdapter]) -> EnvMap {
    let mut env = EnvMap::new();
    let mut set = |k: &str, v: String| {
        env.insert(k.to_string(), v);
    };
    let same_model = all
        .iter()
        .filter(|a| a.vendor == card.vendor && a.device == card.device)
        .count();
    if same_model == 1 {
        set("MESA_VK_DEVICE_SELECT", format!("{}!", card.pci_id()));
    }
    if card.nvidia_driver() {
        if !card.boot_vga {
            set("__NV_PRIME_RENDER_OFFLOAD", "1".into());
            set("__VK_LAYER_NV_optimus", "NVIDIA_only".into());
            set("__GLX_VENDOR_LIBRARY_NAME", "nvidia".into());
        }
    } else {
        set("DRI_PRIME", card.dri_prime());
        if all.iter().any(GpuAdapter::nvidia_driver) {
            set("__VK_LAYER_NV_optimus", "non_NVIDIA_only".into());
            set("__GLX_VENDOR_LIBRARY_NAME", "mesa".into());
        }
    }
    env
}

#[cfg(test)]
mod tests;
