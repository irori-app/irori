//! OptiScaler per game: official GitHub release catalog with ETag/TTL
//! caching and mandatory SHA-256 verification, streaming archive unpacking,
//! surgical INI patching, and journaled installs through [`crate::journal`].
//!
//! Nothing is bundled. Stable releases come from `optiscaler/OptiScaler`,
//! nightly builds from `optiscaler/OptiScaler-nightly`, FakeNVAPI from
//! `optiscaler/fakenvapi` (when [`GpuDriverMode::MesaAuto`] is chosen), and
//! OptiPatcher from `optiscaler/OptiPatcher` (when enabled). Every download is
//! verified against the release asset's SHA-256 digest before extraction,
//! unpacked streaming to disk without holding the archive in RAM, and written
//! into the game folder through [`GraphicsMod::Optiscaler`]'s journal.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::archive_guard::{ensure_no_symlinks, relative_entry_path};
use irori_core::install::ProgressSink;
use irori_core::json_store;
use irori_core::process::CancellationToken;
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::compat::CompatList;
use crate::detect::{self, Detection};
use crate::install::Step;
use crate::journal::{self, Existing, Manifest, ModSource, StagedFile, sha256_file_with_size};
use crate::layer::GraphicsMod;
use crate::pe::{self, Machine};
use crate::{Api, ReshadeError};

/// Official GitHub API endpoint for the latest stable OptiScaler release.
pub const STABLE_RELEASE_URL: &str =
    "https://api.github.com/repos/optiscaler/OptiScaler/releases/latest";
/// Official GitHub API endpoint for recent nightly OptiScaler releases
/// (pre-releases are included when listing `/releases`).
pub const NIGHTLY_RELEASES_URL: &str =
    "https://api.github.com/repos/optiscaler/OptiScaler-nightly/releases?per_page=5";
/// Official GitHub API endpoint for the latest FakeNVAPI release.
pub const FAKENVAPI_RELEASE_URL: &str =
    "https://api.github.com/repos/optiscaler/fakenvapi/releases/latest";
/// Official GitHub API endpoint for the latest OptiPatcher release.
pub const OPTIPATCHER_RELEASE_URL: &str =
    "https://api.github.com/repos/optiscaler/OptiPatcher/releases/latest";
/// Official GitHub API endpoint for Apex Neural Rendering (ANR) releases.
/// Lists recent releases rather than `/releases/latest` so non-FG releases
/// (such as `nr-record` or future SR/RR packages) do not shadow ANR FG.
pub const ANR_FG_RELEASES_URL: &str =
    "https://api.github.com/repos/apex-compute/ANR/releases?per_page=10";

/// Minimum TTL before revalidating a cached GitHub release response (15 minutes).
pub const CATALOG_TTL: Duration = Duration::from_secs(15 * 60);

/// Relative install path for OptiPatcher inside the game directory.
pub const OPTIPATCHER_REL_PATH: &str = "plugins/OptiPatcher.asi";
/// Custom provider folder name expected by OptiScaler's `FGNvngxReplacement`.
pub const ANR_FG_PROVIDER_NAME: &str = "Apex Neural Rendering FG";
/// Relative path to ANR FG's DLL inside its custom provider folder.
pub const ANR_FG_DLL_REL: &str = "dlssg/nvngx_dlssg.dll";
/// Relative path to ANR FG's INI inside its custom provider folder.
pub const ANR_FG_INI_REL: &str = "dlssg/nr_fg.ini";

/// Bounds on extracted archive contents to prevent decompression bombs.
const MAX_ARCHIVE_FILES: usize = 2048;
const MAX_ARCHIVE_BYTES: u64 = 512 << 20;
const MAX_INI_BYTES: u64 = 2 << 20;

static SHA256_RE: Lazy<Regex> = lazy_regex::lazy_regex!(r"^[0-9a-f]{64}$");

/// OptiScaler release channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptiscalerChannel {
    #[default]
    Stable,
    Nightly,
}

impl OptiscalerChannel {
    /// Stable identifier used in cache names and manifest sources.
    pub fn id(self) -> &'static str {
        match self {
            OptiscalerChannel::Stable => "stable",
            OptiscalerChannel::Nightly => "nightly",
        }
    }

    /// Display label; brand/channel name.
    pub fn label(self) -> &'static str {
        match self {
            OptiscalerChannel::Stable => "Stable",
            OptiscalerChannel::Nightly => "Nightly",
        }
    }
}

/// GPU driver mode controlling FakeNVAPI deployment and launch environment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuDriverMode {
    /// Non-NVIDIA or auto mode: installs FakeNVAPI (`nvapi64.dll` and
    /// `fakenvapi.ini`) and sets `UseFakenvapi=true` in `OptiScaler.ini`.
    #[default]
    MesaAuto,
    /// Proprietary NVIDIA driver: skips FakeNVAPI so native NVAPI is used
    /// (`UseFakenvapi=false` in `OptiScaler.ini`).
    Nvidia,
}

/// Target file name OptiScaler is installed as in the game directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyDll {
    #[default]
    Dxgi,
    Version,
    Dbghelp,
    D3d12,
    Wininet,
    Winhttp,
    Winmm,
    #[serde(rename = "optiscaler.asi")]
    OptiScalerAsi,
}

impl ProxyDll {
    /// All supported proxy file names in UI presentation order.
    pub const ALL: &'static [ProxyDll] = &[
        ProxyDll::Dxgi,
        ProxyDll::Version,
        ProxyDll::Dbghelp,
        ProxyDll::D3d12,
        ProxyDll::Wininet,
        ProxyDll::Winhttp,
        ProxyDll::Winmm,
        ProxyDll::OptiScalerAsi,
    ];

    /// File name written into the game folder.
    pub fn file_name(self) -> &'static str {
        match self {
            ProxyDll::Dxgi => "dxgi.dll",
            ProxyDll::Version => "version.dll",
            ProxyDll::Dbghelp => "dbghelp.dll",
            ProxyDll::D3d12 => "d3d12.dll",
            ProxyDll::Wininet => "wininet.dll",
            ProxyDll::Winhttp => "winhttp.dll",
            ProxyDll::Winmm => "winmm.dll",
            ProxyDll::OptiScalerAsi => "OptiScaler.asi",
        }
    }

    /// DLL stem for `WINEDLLOVERRIDES` (`<stem>=n,b`), or `None` for
    /// `OptiScaler.asi` which is loaded by an ASI loader rather than Wine's
    /// DLL loader.
    pub fn override_stem(self) -> Option<&'static str> {
        match self {
            ProxyDll::Dxgi => Some("dxgi"),
            ProxyDll::Version => Some("version"),
            ProxyDll::Dbghelp => Some("dbghelp"),
            ProxyDll::D3d12 => Some("d3d12"),
            ProxyDll::Wininet => Some("wininet"),
            ProxyDll::Winhttp => Some("winhttp"),
            ProxyDll::Winmm => Some("winmm"),
            ProxyDll::OptiScalerAsi => None,
        }
    }

    /// Look up a `ProxyDll` by its file name (ASCII case-insensitive).
    pub fn from_file_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|p| p.file_name().eq_ignore_ascii_case(name))
    }
}

/// Preferred upscaler backend for OptiScaler `[Upscalers]` INI keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpscalerChoice {
    #[default]
    Auto,
    Xess,
    Fsr21,
    Fsr22,
    Fsr31,
    Dlss,
}

impl UpscalerChoice {
    /// Choices supported for DirectX 12 (`Dx12Upscaler`).
    pub const ALL_DX12: &'static [UpscalerChoice] = &[
        UpscalerChoice::Auto,
        UpscalerChoice::Xess,
        UpscalerChoice::Fsr21,
        UpscalerChoice::Fsr22,
        UpscalerChoice::Fsr31,
        UpscalerChoice::Dlss,
    ];

    /// Choices supported for DirectX 11 and Vulkan (`Dx11Upscaler`, `VulkanUpscaler`).
    pub const ALL_DX11_VK: &'static [UpscalerChoice] = &[
        UpscalerChoice::Auto,
        UpscalerChoice::Xess,
        UpscalerChoice::Fsr22,
        UpscalerChoice::Fsr31,
        UpscalerChoice::Dlss,
    ];

    pub const fn as_ini_value(self) -> &'static str {
        match self {
            UpscalerChoice::Auto => "auto",
            UpscalerChoice::Xess => "xess",
            UpscalerChoice::Fsr21 => "fsr21",
            UpscalerChoice::Fsr22 => "fsr22",
            UpscalerChoice::Fsr31 => "fsr31",
            UpscalerChoice::Dlss => "dlss",
        }
    }

    /// DX11 and Vulkan do not support `fsr21`; map it safely to `fsr22`.
    pub const fn as_dx11_vk_ini_value(self) -> &'static str {
        match self {
            UpscalerChoice::Fsr21 => "fsr22",
            other => other.as_ini_value(),
        }
    }

    pub fn from_ini_value(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(UpscalerChoice::Auto),
            "xess" => Some(UpscalerChoice::Xess),
            "fsr21" => Some(UpscalerChoice::Fsr21),
            "fsr22" => Some(UpscalerChoice::Fsr22),
            "fsr31" => Some(UpscalerChoice::Fsr31),
            "dlss" => Some(UpscalerChoice::Dlss),
            _ => None,
        }
    }
}

/// OptiScaler `[FrameGen] FGInput` selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FgInput {
    #[default]
    Auto,
    NoFg,
    Dlssg,
    NvngxFg,
    FsrFg,
    XeFg,
    Nukems,
}

impl FgInput {
    pub const ALL: &'static [FgInput] = &[
        FgInput::Auto,
        FgInput::NoFg,
        FgInput::Dlssg,
        FgInput::NvngxFg,
        FgInput::FsrFg,
        FgInput::XeFg,
        FgInput::Nukems,
    ];

    pub const fn as_ini_value(self) -> &'static str {
        match self {
            FgInput::Auto => "auto",
            FgInput::NoFg => "nofg",
            FgInput::Dlssg => "dlssg",
            FgInput::NvngxFg => "nvngxfg",
            FgInput::FsrFg => "fsrfg",
            FgInput::XeFg => "xefg",
            FgInput::Nukems => "nukems",
        }
    }

    pub fn from_ini_value(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(FgInput::Auto),
            "nofg" => Some(FgInput::NoFg),
            "dlssg" => Some(FgInput::Dlssg),
            "nvngxfg" => Some(FgInput::NvngxFg),
            "fsrfg" => Some(FgInput::FsrFg),
            "xefg" => Some(FgInput::XeFg),
            "nukems" => Some(FgInput::Nukems),
            _ => None,
        }
    }
}

/// OptiScaler `[FrameGen] FGOutput` selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FgOutput {
    #[default]
    Auto,
    NoFg,
    OptiFg,
    FsrFg,
    Nukems,
}

impl FgOutput {
    pub const ALL: &'static [FgOutput] = &[
        FgOutput::Auto,
        FgOutput::NoFg,
        FgOutput::OptiFg,
        FgOutput::FsrFg,
        FgOutput::Nukems,
    ];

    pub const fn as_ini_value(self) -> &'static str {
        match self {
            FgOutput::Auto => "auto",
            FgOutput::NoFg => "nofg",
            FgOutput::OptiFg => "optifg",
            FgOutput::FsrFg => "fsrfg",
            FgOutput::Nukems => "nukems",
        }
    }

    pub fn from_ini_value(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(FgOutput::Auto),
            "nofg" => Some(FgOutput::NoFg),
            "optifg" => Some(FgOutput::OptiFg),
            "fsrfg" => Some(FgOutput::FsrFg),
            "nukems" => Some(FgOutput::Nukems),
            _ => None,
        }
    }
}

/// Per-game OptiScaler configuration persisted in the install manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OptiscalerConfig {
    pub channel: OptiscalerChannel,
    pub gpu_driver: GpuDriverMode,
    pub proxy_dll: ProxyDll,
    pub enable_optipatcher: bool,
    /// Per-game `[Menu] ShortcutKey` override (`None` = inherit global default / user's INI).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut_key: Option<String>,
    /// `[Upscalers] Dx12Upscaler` override (`Auto` leaves OptiScaler's default).
    pub dx12_upscaler: UpscalerChoice,
    /// `[Upscalers] Dx11Upscaler` and `VulkanUpscaler` override.
    pub dx11_upscaler: UpscalerChoice,
    /// `[Spoofing] Dxgi` override (`None` = `auto`, `Some(true)` = `true`, `Some(false)` = `false`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spoof_dxgi: Option<bool>,
    /// `[Spoofing] StreamlineSpoofing` override (`None` = `auto`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streamline_spoofing: Option<bool>,
    /// Set `PROTON_FSR4_UPGRADE=1` on Linux Proton launches.
    pub fsr4_upgrade: bool,
    /// `[FrameGen] FGInput` override (`Auto` leaves OptiScaler's default).
    pub fg_input: FgInput,
    /// `[FrameGen] FGOutput` override (`Auto` leaves OptiScaler's default).
    pub fg_output: FgOutput,
    /// `[fakenvapi] ForceReflex` (`0` = follow game, `1` = force disable, `2` = force enable).
    pub force_reflex: u8,
    /// `[fakenvapi] ForceLatencyFlex` low-latency override.
    pub force_latency_flex: bool,
    /// `[fakenvapi] LatencyFlexMode` (`0` = conservative, `1` = aggressive, `2` = reflex frame IDs).
    pub latency_flex_mode: u8,
    /// Legacy INT8 flag; prefer [`Self::fsr4_gpu_mode`].
    pub force_fsr4_i8: bool,
    /// Set `PROTON_MLFG_UPGRADE=1` on Linux Proton for RDNA 3 MLFG.
    pub force_mlfg_rdna3: bool,
    /// `[fakenvapi] LowLatencyOutput` override (`Auto` picks Anti-Lag Vk / Anti-Lag 2 / XeLL).
    pub low_latency_output: LowLatencyOutput,
    /// `[FSR] Fsr4GpuSupport` override (`Auto`, `Fp8`, `Int8`, `Int8Lite`).
    pub fsr4_gpu_mode: Fsr4GpuMode,
    /// Install and configure Apex Neural Rendering FG (`custom/Apex Neural Rendering FG`).
    pub enable_anr_fg: bool,
    /// Installed ANR FG release tag (e.g. `"FG-V.B20"`), managed by the installer
    /// for independent update checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anr_fg_version: Option<String>,
    /// `nr_fg.ini` `max_generated` override (`0` = package default `5` / up to 6x, or `1..=5`).
    pub anr_fg_max_generated: u8,
    /// `nr_fg.ini` `scene_cut` override (`None` = package default on, `Some(true)` = `1`, `Some(false)` = `0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anr_fg_scene_cut: Option<bool>,
}

/// Normalize the global default shortcut key from [`irori_core::OptiscalerDefaults`],
/// returning `None` when unset or `"auto"` (meaning OptiScaler's default Insert key).
pub fn default_shortcut_from(defaults: &irori_core::OptiscalerDefaults) -> Option<String> {
    let trimmed = defaults.shortcut_key.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(crate::optiscaler_keys::SHORTCUT_AUTO) {
        return None;
    }
    crate::optiscaler_keys::normalize_shortcut_key(trimmed)
}

/// Release API endpoints; use [`OptiscalerEndpoints::official`] outside tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptiscalerEndpoints {
    pub stable: String,
    pub nightly: String,
    pub fakenvapi: String,
    pub optipatcher: String,
    pub anr_fg: String,
    /// Allowed download URL prefixes (ASCII case-insensitive).
    pub allowed_download_prefixes: Vec<String>,
}

impl OptiscalerEndpoints {
    /// Official GitHub API endpoints and GitHub download host allowlist.
    pub fn official() -> Self {
        Self {
            stable: STABLE_RELEASE_URL.into(),
            nightly: NIGHTLY_RELEASES_URL.into(),
            fakenvapi: FAKENVAPI_RELEASE_URL.into(),
            optipatcher: OPTIPATCHER_RELEASE_URL.into(),
            anr_fg: ANR_FG_RELEASES_URL.into(),
            allowed_download_prefixes: vec![
                "https://github.com/".into(),
                "https://objects.githubusercontent.com/".into(),
            ],
        }
    }

    fn url_allowed(&self, url: &str) -> bool {
        let lower = url.to_ascii_lowercase();
        self.allowed_download_prefixes
            .iter()
            .any(|prefix| lower.starts_with(&prefix.to_ascii_lowercase()))
    }
}

/// A verified release asset from one of the official OptiScaler repositories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptiscalerRelease {
    /// Release tag name (for example `v0.7.7`).
    pub version: String,
    /// Asset file name (for example `OptiScaler_0.7.7.7z`).
    pub asset_name: String,
    /// Direct download URL validated against the endpoint allowlist.
    pub download_url: String,
    /// Mandatory lowercase hex SHA-256 digest from GitHub release metadata.
    pub sha256: String,
    /// Asset size in bytes, if reported by GitHub.
    pub size: u64,
    /// Publication or update date (`YYYY-MM-DD`) when reported.
    pub published_at: String,
}

/// Catalog of official OptiScaler releases and companion components.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptiscalerCatalog {
    pub stable: Option<OptiscalerRelease>,
    pub nightly: Option<OptiscalerRelease>,
    pub fakenvapi: Option<OptiscalerRelease>,
    pub optipatcher: Option<OptiscalerRelease>,
    pub anr_fg: Option<OptiscalerRelease>,
}

impl OptiscalerCatalog {
    /// Return the OptiScaler release for `channel`, if available.
    pub fn release_for(&self, channel: OptiscalerChannel) -> Option<&OptiscalerRelease> {
        match channel {
            OptiscalerChannel::Stable => self.stable.as_ref(),
            OptiscalerChannel::Nightly => self.nightly.as_ref(),
        }
    }
}

/// Everything needed to install OptiScaler into a game folder.
#[derive(Debug, Clone)]
pub struct OptiscalerInstallRequest {
    /// Root folder of the installed game.
    pub game_root: PathBuf,
    /// Configured executable from the store or game settings, if known.
    pub configured_exe: Option<PathBuf>,
    /// Explicit executable chosen by the user, overriding detection.
    pub chosen_exe: Option<PathBuf>,
    /// OptiScaler options (channel, GPU driver mode, proxy DLL, OptiPatcher).
    pub config: OptiscalerConfig,
    /// Where this game's OptiScaler manifest is written
    /// ([`GraphicsMod::journal_path`]).
    pub journal: PathBuf,
    /// OptiScaler cache folder ([`GraphicsMod::cache_dir`]).
    pub cache: PathBuf,
    /// Release endpoints ([`OptiscalerEndpoints::official`] outside tests).
    pub endpoints: OptiscalerEndpoints,
    /// Existing complete installation in the same directory when updating.
    /// Allows identical files to be skipped without rewriting and preserves
    /// user-edited INI settings.
    pub previous: Option<Manifest>,
    /// Explicitly confirmed by the user to overwrite an unmanaged file already
    /// occupying the target proxy slot.
    pub overwrite_proxy: bool,
    /// Global default `[Menu] ShortcutKey` used when `config.shortcut_key` is
    /// `None` (inheriting global defaults).
    pub default_shortcut_key: Option<String>,
}

/// Extra options for [`reconfigure_with`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptiscalerReconfigureOptions {
    /// Explicitly confirmed by the user to overwrite an unmanaged file already
    /// occupying the new proxy slot.
    pub overwrite_proxy: bool,
    /// Global default `[Menu] ShortcutKey` applied when `new_config.shortcut_key`
    /// is `None` (inheriting global defaults).
    pub default_shortcut_key: Option<String>,
}

/// Result of a completed OptiScaler installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptiscalerInstallResult {
    pub manifest: Manifest,
    pub release: OptiscalerRelease,
    pub fakenvapi: Option<OptiscalerRelease>,
    pub optipatcher: Option<OptiscalerRelease>,
    pub anr_fg: Option<OptiscalerRelease>,
}

/// Compare an installed ANR FG release tag (e.g. `"FG-V.B20"`) against the latest tag.
pub fn is_newer_anr_fg_release(installed: Option<&str>, latest: &str) -> bool {
    let latest = latest.trim();
    if latest.is_empty() {
        return false;
    }
    match installed.map(str::trim).filter(|s| !s.is_empty()) {
        Some(cur) => !cur.eq_ignore_ascii_case(latest),
        None => true,
    }
}

/// Compare an installed version tag against the latest release tag for `channel`.
pub fn is_newer_release(channel: OptiscalerChannel, installed: &str, latest: &str) -> bool {
    let norm = |s: &str| {
        s.trim()
            .strip_prefix(['v', 'V'])
            .unwrap_or(s.trim())
            .to_string()
    };
    let a = norm(installed);
    let b = norm(latest);
    if a.is_empty() || b.is_empty() || a.eq_ignore_ascii_case(&b) {
        return false;
    }
    match channel {
        OptiscalerChannel::Nightly => true,
        OptiscalerChannel::Stable => match (parse_semver_nums(&a), parse_semver_nums(&b)) {
            (Some((an, apre)), Some((bn, bpre))) => {
                bn > an || (bn == an && apre && (!bpre || b != a))
            }
            _ => true,
        },
    }
}

fn parse_semver_nums(s: &str) -> Option<(Vec<u32>, bool)> {
    let (core, pre) = match s.split_once('-') {
        Some((c, _)) => (c, true),
        None => (s, false),
    };
    let parts: Option<Vec<u32>> = core.split('.').map(|p| p.parse::<u32>().ok()).collect();
    let parts = parts?;
    (!parts.is_empty()).then_some((parts, pre))
}

#[derive(Debug, Clone, Copy)]
enum AssetKind {
    Stable,
    Nightly,
    FakeNvapi,
    OptiPatcher,
    AnrFg,
}

impl AssetKind {
    fn label(self) -> &'static str {
        match self {
            AssetKind::Stable => "OptiScaler (Stable)",
            AssetKind::Nightly => "OptiScaler (Nightly)",
            AssetKind::FakeNvapi => "FakeNVAPI",
            AssetKind::OptiPatcher => "OptiPatcher",
            AssetKind::AnrFg => "ANR FG",
        }
    }

    fn cache_name(self) -> &'static str {
        match self {
            AssetKind::Stable => "stable.json",
            AssetKind::Nightly => "nightly.json",
            AssetKind::FakeNvapi => "fakenvapi.json",
            AssetKind::OptiPatcher => "optipatcher.json",
            AssetKind::AnrFg => "anr_fg.json",
        }
    }

    /// Match priority for an asset file name; higher is preferred, `None` means skip.
    fn priority(self, name: &str) -> Option<u8> {
        // Asset name must be a single plain file name with no separators.
        if name.contains('/') || name.contains('\\') {
            return None;
        }
        if relative_entry_path(Path::new(name)).as_deref() != Some(Path::new(name)) {
            return None;
        }
        let lower = name.to_ascii_lowercase();
        match self {
            AssetKind::Stable => {
                (lower.starts_with("optiscaler_") && lower.ends_with(".7z")).then_some(2)
            }
            AssetKind::Nightly => {
                if !lower.ends_with(".7z") {
                    return None;
                }
                if lower.starts_with("optiscaler") {
                    Some(2)
                } else {
                    Some(1)
                }
            }
            AssetKind::FakeNvapi => {
                if !(lower.ends_with(".7z") || lower.ends_with(".zip")) {
                    return None;
                }
                if lower.contains("fakenvapi") {
                    Some(2)
                } else {
                    Some(1)
                }
            }
            AssetKind::OptiPatcher => {
                if !lower.ends_with(".asi") {
                    return None;
                }
                if lower.contains("optipatcher") {
                    Some(2)
                } else {
                    Some(1)
                }
            }
            AssetKind::AnrFg => {
                (lower.starts_with("anr-fg-") && lower.ends_with("-addon.zip")).then_some(2)
            }
        }
    }
}

fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_sha256_digest(asset: &Value) -> Option<String> {
    str_at(asset, "digest")
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_ascii_lowercase)
        .filter(|d| SHA256_RE.is_match(d))
}

fn parse_single_release(
    release: &Value,
    kind: AssetKind,
    endpoints: &OptiscalerEndpoints,
) -> Option<OptiscalerRelease> {
    if release.get("draft").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let version = str_at(release, "tag_name")
        .or_else(|| str_at(release, "name"))?
        .to_string();
    let release_date = str_at(release, "published_at")
        .or_else(|| str_at(release, "created_at"))
        .and_then(|s| s.get(..10))
        .unwrap_or_default();
    let assets = release.get("assets")?.as_array()?;

    let mut best: Option<(u8, OptiscalerRelease)> = None;
    for asset in assets {
        let Some(name) = str_at(asset, "name") else {
            continue;
        };
        let Some(prio) = kind.priority(name) else {
            continue;
        };
        let Some(url) = str_at(asset, "browser_download_url") else {
            continue;
        };
        if !endpoints.url_allowed(url) {
            continue;
        }
        // Mandatory SHA-256 digest verification: refuse assets without a valid digest.
        let Some(sha256) = parse_sha256_digest(asset) else {
            continue;
        };
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        let published_at = str_at(asset, "updated_at")
            .and_then(|s| s.get(..10))
            .unwrap_or(release_date)
            .to_string();
        let candidate = OptiscalerRelease {
            version: version.clone(),
            asset_name: name.to_string(),
            download_url: url.to_string(),
            sha256,
            size,
            published_at,
        };
        if best.as_ref().is_none_or(|(p, _)| prio > *p) {
            best = Some((prio, candidate));
        }
    }
    best.map(|(_, rel)| rel)
}

/// Parse a GitHub release response (either a single release object from
/// `/releases/latest` or an array from `/releases`).
fn parse_release_response(
    body: &str,
    kind: AssetKind,
    endpoints: &OptiscalerEndpoints,
) -> Result<OptiscalerRelease> {
    let value: Value = irori_core::json_store::from_str(body)
        .with_context(|| format!("{} release response is not valid JSON", kind.label()))?;
    let parsed = match &value {
        Value::Array(items) => items
            .iter()
            .find_map(|item| parse_single_release(item, kind, endpoints)),
        Value::Object(_) => parse_single_release(&value, kind, endpoints),
        _ => None,
    };
    parsed.with_context(|| {
        format!(
            "No verified {} release asset with a SHA-256 digest was found",
            kind.label()
        )
    })
}

/// Parse a GitHub release JSON body for the requested OptiScaler channel.
pub fn parse_channel_release(
    channel: OptiscalerChannel,
    body: &str,
    endpoints: &OptiscalerEndpoints,
) -> Result<OptiscalerRelease> {
    let kind = match channel {
        OptiscalerChannel::Stable => AssetKind::Stable,
        OptiscalerChannel::Nightly => AssetKind::Nightly,
    };
    parse_release_response(body, kind, endpoints)
}

/// Parse a GitHub release JSON body for FakeNVAPI.
pub fn parse_fakenvapi_release(
    body: &str,
    endpoints: &OptiscalerEndpoints,
) -> Result<OptiscalerRelease> {
    parse_release_response(body, AssetKind::FakeNvapi, endpoints)
}

/// Parse a GitHub release JSON body for OptiPatcher.
pub fn parse_optipatcher_release(
    body: &str,
    endpoints: &OptiscalerEndpoints,
) -> Result<OptiscalerRelease> {
    parse_release_response(body, AssetKind::OptiPatcher, endpoints)
}

/// Parse a GitHub release JSON body for Apex Neural Rendering FG (`anr-fg-*-addon.zip`).
pub fn parse_anr_fg_release(
    body: &str,
    endpoints: &OptiscalerEndpoints,
) -> Result<OptiscalerRelease> {
    parse_release_response(body, AssetKind::AnrFg, endpoints)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedResponse {
    fetched_at_unix: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    body: String,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Fetch a GitHub API JSON endpoint with ETag and minimum 15-minute TTL caching.
///
/// - Within `ttl` (unless `force_refresh` is true), returns the cached body
///   with zero network traffic.
/// - When expired or forced, sends `If-None-Match` with the saved ETag; a
///   `304 Not Modified` refreshes the timestamp and reuses the cached body.
/// - On network or HTTP error, falls back to the stale cached body when one
///   is available.
async fn fetch_cached_github_json(
    what: &str,
    url: &str,
    cache_path: PathBuf,
    ttl: Duration,
    force_refresh: bool,
) -> Result<String> {
    let read_path = cache_path.clone();
    let cached: Option<CachedResponse> = irori_core::task::spawn_blocking(move || {
        json_store::read::<CachedResponse>(&read_path)
            .ok()
            .flatten()
    })
    .await
    .unwrap_or(None);

    let now = unix_now();
    if !force_refresh
        && let Some(ref entry) = cached
        && now.saturating_sub(entry.fetched_at_unix) < ttl.as_secs()
    {
        return Ok(entry.body.clone());
    }

    let github = irori_core::github_releases::is_github(url);
    let cache_key = format!("optiscaler:{what}");
    let check = if force_refresh {
        irori_core::github_releases::CheckKind::Manual
    } else {
        irori_core::github_releases::CheckKind::Automatic
    };

    let fetched = async {
        // When a cached body exists on GitHub, pre-check the uncounted Atom
        // feed first so unchanged repositories consume zero API quota.
        let mut feed_fp = None;
        if github
            && cached.is_some()
            && let Some(feed) = irori_core::github_releases::feed_url(url)
            && let Ok(resp) = irori_core::http::client()
                .get(&feed)
                .header("Accept", "application/atom+xml, application/xml, text/xml")
                .send()
                .await
            && resp.status().is_success()
            && let Ok(xml) = resp.text().await
        {
            feed_fp = irori_core::github_releases::feed_fingerprint(&xml);
            if feed_fp.is_some()
                && irori_core::github_releases::read_state()
                    .feeds
                    .get(&cache_key)
                    == feed_fp.as_ref()
                && let Some(mut entry) = cached.clone()
            {
                entry.fetched_at_unix = now;
                return Ok(entry);
            }
        }

        if github {
            irori_core::github_releases::check_budget(check)?;
        }

        let mut req = irori_core::http::client()
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        req = irori_core::github_releases::attach_github_auth(req, url);
        if let Some(etag) = cached.as_ref().and_then(|c| c.etag.as_deref()) {
            req = req.header("If-None-Match", etag);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("Could not reach GitHub for {what}"))?;
        let status = resp.status();
        let refused = if github {
            irori_core::github_releases::record_response(resp.headers(), status.as_u16(), now)
        } else {
            None
        };
        let new_etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        if status == StatusCode::NOT_MODIFIED
            && let Some(mut entry) = cached.clone()
        {
            if github && let Some(fp) = feed_fp {
                irori_core::github_releases::update_state(|s| {
                    s.feeds.insert(cache_key.clone(), fp);
                });
            }
            entry.fetched_at_unix = now;
            if new_etag.is_some() {
                entry.etag = new_etag;
            }
            return Ok(entry);
        }

        if !status.is_success() {
            if github && status == StatusCode::UNAUTHORIZED {
                return Err(anyhow::Error::new(
                    irori_core::github_releases::InvalidToken,
                ));
            }
            if let Some(limited) = refused {
                return Err(anyhow::Error::new(limited))
                    .with_context(|| format!("Could not check {what} releases"));
            }
            bail!("GitHub returned HTTP {} for {what}", status.as_u16());
        }

        let body = resp
            .text()
            .await
            .with_context(|| format!("Could not read GitHub response for {what}"))?;
        // Validate JSON syntax before overwriting cache.
        irori_core::json_store::from_str::<Value>(&body)
            .with_context(|| format!("GitHub returned invalid JSON for {what}"))?;

        if github && let Some(fp) = feed_fp {
            irori_core::github_releases::update_state(|s| {
                s.feeds.insert(cache_key.clone(), fp);
            });
        }

        Ok(CachedResponse {
            fetched_at_unix: now,
            etag: new_etag,
            body,
        })
    }
    .await;

    match fetched {
        Ok(entry) => {
            let body = entry.body.clone();
            let save_path = cache_path;
            let what_owned = what.to_string();
            let _ = irori_core::task::spawn_blocking(move || {
                if let Err(e) = json_store::write(&save_path, &entry) {
                    tracing::warn!("caching {what_owned} metadata: {e:#}");
                }
            })
            .await;
            Ok(body)
        }
        Err(e) => {
            if let Some(entry) = cached {
                tracing::warn!("using cached {what} release metadata: {e:#}");
                Ok(entry.body)
            } else {
                Err(e)
            }
        }
    }
}

async fn fetch_release_with_ttl(
    kind: AssetKind,
    url: &str,
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    ttl: Duration,
    force_refresh: bool,
) -> Result<OptiscalerRelease> {
    let cache_path = cache.join("catalog").join(kind.cache_name());
    let body = fetch_cached_github_json(kind.label(), url, cache_path, ttl, force_refresh).await?;
    parse_release_response(&body, kind, endpoints)
}

/// Fetch the latest OptiScaler release for `channel` (using ETag and 15-minute TTL cache).
pub async fn fetch_channel_release(
    channel: OptiscalerChannel,
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    force_refresh: bool,
) -> Result<OptiscalerRelease> {
    let (kind, url) = match channel {
        OptiscalerChannel::Stable => (AssetKind::Stable, endpoints.stable.as_str()),
        OptiscalerChannel::Nightly => (AssetKind::Nightly, endpoints.nightly.as_str()),
    };
    fetch_release_with_ttl(kind, url, endpoints, cache, CATALOG_TTL, force_refresh).await
}

/// Fetch the latest FakeNVAPI release (using ETag and 15-minute TTL cache).
pub async fn fetch_fakenvapi_release(
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    force_refresh: bool,
) -> Result<OptiscalerRelease> {
    fetch_release_with_ttl(
        AssetKind::FakeNvapi,
        &endpoints.fakenvapi,
        endpoints,
        cache,
        CATALOG_TTL,
        force_refresh,
    )
    .await
}

/// Fetch the latest OptiPatcher release (using ETag and 15-minute TTL cache).
pub async fn fetch_optipatcher_release(
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    force_refresh: bool,
) -> Result<OptiscalerRelease> {
    fetch_release_with_ttl(
        AssetKind::OptiPatcher,
        &endpoints.optipatcher,
        endpoints,
        cache,
        CATALOG_TTL,
        force_refresh,
    )
    .await
}

/// Fetch the latest Apex Neural Rendering FG add-on release (using ETag and
/// 15-minute TTL cache).
pub async fn fetch_anr_fg_release(
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    force_refresh: bool,
) -> Result<OptiscalerRelease> {
    fetch_release_with_ttl(
        AssetKind::AnrFg,
        &endpoints.anr_fg,
        endpoints,
        cache,
        CATALOG_TTL,
        force_refresh,
    )
    .await
}

/// Fetch all official release entries concurrently using the ETag/TTL cache.
/// Individual companion failures are logged and left as `None`; fails only if
/// neither Stable nor Nightly OptiScaler release can be resolved.
pub async fn fetch_catalog(
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    force_refresh: bool,
) -> Result<OptiscalerCatalog> {
    let (stable, nightly, fakenvapi, optipatcher, anr_fg) = tokio::join!(
        fetch_channel_release(OptiscalerChannel::Stable, endpoints, cache, force_refresh),
        fetch_channel_release(OptiscalerChannel::Nightly, endpoints, cache, force_refresh),
        fetch_fakenvapi_release(endpoints, cache, force_refresh),
        fetch_optipatcher_release(endpoints, cache, force_refresh),
        fetch_anr_fg_release(endpoints, cache, force_refresh),
    );
    let stable_err = stable.as_ref().err().map(|e| format!("{e:#}"));
    let stable = stable.ok();
    let nightly = match nightly {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::info!("OptiScaler nightly catalog: {e:#}");
            None
        }
    };
    let fakenvapi = match fakenvapi {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::info!("FakeNVAPI catalog: {e:#}");
            None
        }
    };
    let optipatcher = match optipatcher {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::info!("OptiPatcher catalog: {e:#}");
            None
        }
    };
    let anr_fg = match anr_fg {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::info!("ANR FG catalog: {e:#}");
            None
        }
    };
    if stable.is_none() && nightly.is_none() {
        bail!(
            "Could not load OptiScaler release catalog: {}",
            stable_err.unwrap_or_else(|| "no releases available".into())
        );
    }
    Ok(OptiscalerCatalog {
        stable,
        nightly,
        fakenvapi,
        optipatcher,
        anr_fg,
    })
}

/// Download `release` streaming to disk into `cache`, verifying its SHA-256
/// digest with a 64 KiB buffered reader without allocating the asset in RAM.
pub async fn download_verified_asset(
    release: &OptiscalerRelease,
    cache: &Path,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if !SHA256_RE.is_match(&release.sha256) {
        bail!("Release {} has no valid SHA-256 digest", release.asset_name);
    }
    let safe_name = irori_core::paths::sanitize(&release.asset_name);
    if safe_name.is_empty() {
        bail!("Release names an invalid asset file");
    }
    let assets_dir = cache.join("assets");
    let short_sha = release.sha256.get(..16).unwrap_or(&release.sha256);
    let cached_path = assets_dir.join(format!("{short_sha}-{safe_name}"));

    // Reuse cached file when its SHA-256 still matches.
    let check_path = cached_path.clone();
    let expected = release.sha256.clone();
    let hit = irori_core::task::spawn_blocking(move || {
        check_path.is_file()
            && sha256_file_with_size(&check_path)
                .map(|(h, _)| h == expected)
                .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    if hit {
        return Ok(cached_path);
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp_path = cache
        .join("downloads")
        .join(format!("{}-{n}-{safe_name}", std::process::id()));

    irori_runtime::download::download(&release.download_url, &temp_path, progress, cancel)
        .await
        .with_context(|| format!("Could not download {}", release.asset_name))?;

    let verify_path = temp_path.clone();
    let actual = irori_core::task::spawn_blocking(move || sha256_file_with_size(&verify_path))
        .await
        .context("SHA-256 verification task failed")??
        .0;

    if actual != release.sha256 {
        let _ = tokio::fs::remove_file(&temp_path).await;
        bail!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            release.asset_name,
            release.sha256,
            actual
        );
    }

    tokio::fs::create_dir_all(&assets_dir)
        .await
        .with_context(|| format!("Could not create {}", assets_dir.display()))?;
    if let Err(rename_err) = tokio::fs::rename(&temp_path, &cached_path).await {
        // Fallback if cache/downloads and cache/assets ever span filesystems.
        let src = temp_path.clone();
        let dst = cached_path.clone();
        irori_core::task::spawn_blocking(move || std::fs::copy(&src, &dst))
            .await
            .context("Copying verified asset into cache failed")?
            .with_context(|| format!("Could not save cached asset ({rename_err})"))?;
        let _ = tokio::fs::remove_file(&temp_path).await;
    }

    Ok(cached_path)
}

/// Stream-extract a `.7z` archive into `dest` via [`irori_depot::archive`].
/// Blocking.
pub fn extract_7z(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    extract_bounded(
        archive,
        irori_depot::archive::ArchiveFormat::SevenZip,
        dest,
        cancel,
    )
}

/// Stream-extract a `.zip` archive from disk into `dest` via [`irori_depot::archive`].
/// Blocking.
pub fn extract_zip(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    extract_bounded(
        archive,
        irori_depot::archive::ArchiveFormat::Zip,
        dest,
        cancel,
    )
}

fn extract_bounded(
    archive: &Path,
    format: irori_depot::archive::ArchiveFormat,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    let opts = irori_depot::archive::ExtractOptions {
        normalize_backslashes: true,
        symlinks: irori_depot::archive::SymlinkPolicy::Reject,
        normalize_unix_modes: false,
        limits: irori_depot::archive::ExtractLimits {
            max_entries: Some(MAX_ARCHIVE_FILES),
            max_bytes: Some(MAX_ARCHIVE_BYTES),
            ..Default::default()
        },
        ..Default::default()
    };
    match irori_depot::archive::extract(archive, Some(format), dest, opts, cancel)? {
        irori_depot::archive::ExtractOutcome::Done => Ok(()),
        irori_depot::archive::ExtractOutcome::Cancelled => bail!(irori_runtime::Cancelled),
    }
}

fn extract_archive(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let ext = archive
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("7z") => extract_7z(archive, dest, cancel),
        Some("zip") => extract_zip(archive, dest, cancel),
        _ => bail!("Unsupported archive format: {}", archive.display()),
    }
}

mod ini;
pub use ini::{
    Fsr4GpuMode, LowLatencyOutput, patch_anr_fg_ini, patch_fakenvapi_ini,
    patch_fakenvapi_ini_for_config, patch_flat_ini, patch_ini, patch_optiscaler_ini,
};
use ini::{PatchOptions, has_asi_plugins, patch_optiscaler_ini_with_options, read_ini_value};

/// Resolve OptiScaler's relative `custom` providers folder matching upstream
/// `OptiScaler/dllmain.cpp`:
/// 1. `[Libraries] OptiDllPath` in `ini_text` when non-empty, not `auto`, and
///    a safe relative path inside `game_dir`.
/// 2. `OptiScaler/custom` when `OptiScaler/` is already present or staged.
/// 3. `custom` beside OptiScaler's proxy DLL otherwise (never creating a brand
///    new `OptiScaler/` folder that would shift `MainDllPath` away from
///    `game_dir`).
pub fn resolve_custom_providers_rel(
    game_dir: &Path,
    ini_text: &str,
    staged_has_optiscaler_dir: bool,
) -> PathBuf {
    if let Some(raw) = read_ini_value(ini_text, "Libraries", "OptiDllPath")
        && !raw.eq_ignore_ascii_case("auto")
    {
        let normalized = raw.replace('\\', "/");
        if let Some(safe) = relative_entry_path(Path::new(&normalized)) {
            return safe.join("custom");
        }
    }
    if staged_has_optiscaler_dir || game_dir.join("OptiScaler").is_dir() {
        PathBuf::from("OptiScaler").join("custom")
    } else {
        PathBuf::from("custom")
    }
}

/// Relative path of ANR FG's `nr_fg.ini` inside `manifest.dir`, if ANR FG is
/// installed for this manifest.
pub fn anr_fg_ini_rel_path(manifest: &Manifest) -> Option<PathBuf> {
    if let Some(rec) = manifest.files.iter().find(|r| {
        r.path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("nr_fg.ini"))
            && r.path
                .components()
                .any(|c| c.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME))
    }) {
        return Some(rec.path.clone());
    }
    if !manifest
        .optiscaler
        .as_ref()
        .is_some_and(|cfg| cfg.enable_anr_fg)
    {
        return None;
    }
    let ini_text = read_small_text(&manifest.dir.join("OptiScaler.ini")).unwrap_or_default();
    let candidate = resolve_custom_providers_rel(&manifest.dir, &ini_text, false)
        .join(ANR_FG_PROVIDER_NAME)
        .join(ANR_FG_INI_REL);
    manifest.dir.join(&candidate).is_file().then_some(candidate)
}

struct ExtractedAnrFg {
    /// `(relative_path_inside_provider_dir, full_staged_path, is_nr_fg_ini)`
    files: Vec<(PathBuf, PathBuf, bool)>,
}

fn extract_anr_fg_addon(
    archive: &Path,
    stage_dir: &Path,
    cancel: &CancellationToken,
) -> Result<ExtractedAnrFg> {
    extract_archive(archive, stage_dir, cancel)?;
    let all_files = collect_files(stage_dir)?;
    let mut files = Vec::new();
    let mut dll_path: Option<PathBuf> = None;

    for (rel, full) in all_files {
        let mut comps = rel.components();
        let Some(first) = comps.next() else {
            continue;
        };
        if !first.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME) {
            continue;
        }
        let inner: PathBuf = comps.collect();
        if inner.as_os_str().is_empty() || is_setup_script(&inner) {
            continue;
        }
        let inner_norm = inner.to_string_lossy().replace('\\', "/");
        if inner_norm.eq_ignore_ascii_case(ANR_FG_DLL_REL) {
            dll_path = Some(full.clone());
        }
        let is_ini = inner_norm.eq_ignore_ascii_case(ANR_FG_INI_REL);
        files.push((inner, full, is_ini));
    }

    let dll_src = dll_path.context(
        "The ANR FG archive does not contain Apex Neural Rendering FG/dlssg/nvngx_dlssg.dll",
    )?;
    verify_x64_pe(&dll_src, "ANR FG nvngx_dlssg.dll")?;

    Ok(ExtractedAnrFg { files })
}

fn is_anr_fg_provider_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME))
}

/// Detect the 64-bit game executable and install folder for OptiScaler.
/// Blocking.
pub fn detect_target(
    root: &Path,
    configured: Option<&Path>,
    chosen: Option<&Path>,
) -> Result<Detection> {
    let found = detect::detect(root, configured, chosen, &CompatList::default())?;
    if found.machine != Machine::X64 {
        bail!(ReshadeError::UnsupportedArch);
    }
    Ok(found)
}

/// RAII temporary directory inside the cache that removes itself on drop.
struct StagingDir(PathBuf);

impl StagingDir {
    fn new(cache: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = cache
            .join("staging")
            .join(format!("optiscaler-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path)
            .with_context(|| format!("Could not create {}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = irori_core::fs_guard::remove_dir_all(&self.0);
    }
}

/// If `dir` contains only a single subdirectory (common GitHub release archive
/// wrapper), return that subdirectory; otherwise return `dir`.
fn unwrap_single_root(dir: &Path) -> PathBuf {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let items: Vec<_> = entries.flatten().collect();
    if items.len() == 1 && items[0].file_type().is_ok_and(|t| t.is_dir()) {
        items[0].path()
    } else {
        dir.to_path_buf()
    }
}

/// Walk `root` and collect `(relative_path, full_path)` for every regular file,
/// sorted deterministically by relative path.
fn collect_files(root: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)
            .with_context(|| format!("Could not read {}", dir.display()))?
            .flatten()
        {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push((rel.to_path_buf(), path));
            }
        }
    }
    irori_core::util::sort_by(&mut out, |a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn is_setup_script(path: &Path) -> bool {
    let is_script_ext = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("bat")
            || e.eq_ignore_ascii_case("sh")
            || e.eq_ignore_ascii_case("cmd")
            || e.eq_ignore_ascii_case("ps1")
    });
    let is_extract_marker = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("!!"));
    is_script_ext || is_extract_marker
}

fn read_small_text(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_INI_BYTES {
        bail!("{} is too large to be an INI file", path.display());
    }
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn verify_x64_pe(path: &Path, label: &str) -> Result<()> {
    let info =
        pe::read_file(path).with_context(|| format!("{label} is not a valid Windows binary"))?;
    if info.machine != Machine::X64 {
        bail!("{label} is not built for 64-bit Windows");
    }
    Ok(())
}

/// Install OptiScaler (and optionally FakeNVAPI and OptiPatcher) into the game
/// folder through [`GraphicsMod::Optiscaler`]'s journal.
pub async fn install(
    req: OptiscalerInstallRequest,
    step: Arc<dyn Fn(Step) + Send + Sync>,
    progress: ProgressSink,
    cancel: CancellationToken,
) -> Result<OptiscalerInstallResult> {
    step(Step::Checking);
    let found = {
        let root = req.game_root.clone();
        let configured = req.configured_exe.clone();
        let chosen = req.chosen_exe.clone();
        irori_core::task::spawn_blocking(move || {
            detect_target(&root, configured.as_deref(), chosen.as_deref())
        })
        .await??
    };

    if !found.dir.is_dir() {
        bail!(
            "The folder OptiScaler goes to, {}, does not exist",
            found.dir.display()
        );
    }

    let previous_in_dir = req
        .previous
        .filter(|prev| prev.complete && prev.dir == found.dir);

    // Fail fast before downloading if the target proxy file is already taken
    // by an untracked mod (updating our own existing proxy file or overwriting
    // after user confirmation is allowed).
    let proxy_name = req.config.proxy_dll.file_name();
    let replaces_own_proxy = previous_in_dir
        .as_ref()
        .is_some_and(|prev| prev.dll.eq_ignore_ascii_case(proxy_name));
    if !replaces_own_proxy && !req.overwrite_proxy {
        let proxy_path = found.dir.join(proxy_name);
        let proxy_disabled = found
            .dir
            .join(format!("{proxy_name}{}", journal::DISABLED_SUFFIX));
        if tokio::fs::symlink_metadata(&proxy_path).await.is_ok()
            || tokio::fs::symlink_metadata(&proxy_disabled).await.is_ok()
        {
            bail!(ReshadeError::DllTaken {
                name: proxy_name.to_string(),
            });
        }
    }

    if cancel.is_cancelled() {
        bail!(irori_runtime::Cancelled);
    }

    step(Step::DownloadingOptiscaler);
    let release =
        fetch_channel_release(req.config.channel, &req.endpoints, &req.cache, false).await?;
    let optiscaler_archive =
        download_verified_asset(&release, &req.cache, &progress, &cancel).await?;

    let DownloadedCompanions {
        fakenvapi_rel,
        fakenvapi_archive,
        optipatcher_rel,
        optipatcher_file,
        anr_fg_rel,
        anr_fg_archive,
    } = download_install_companions(
        &req.config,
        &req.endpoints,
        &req.cache,
        &step,
        &progress,
        &cancel,
    )
    .await?;

    if cancel.is_cancelled() {
        bail!(irori_runtime::Cancelled);
    }

    step(Step::Writing);
    let version = release.version.clone();
    let mut config = req.config.clone();
    config.anr_fg_version = anr_fg_rel.as_ref().map(|r| r.version.clone());
    let overwrite_proxy = req.overwrite_proxy;
    let default_shortcut_key = req.default_shortcut_key.clone();
    let journal_path = req.journal.clone();
    let cache = req.cache.clone();
    let cancel_bg = cancel.clone();
    let keep_assets: Vec<PathBuf> = [
        Some(&optiscaler_archive),
        fakenvapi_archive.as_ref(),
        optipatcher_file.as_ref(),
        anr_fg_archive.as_ref(),
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect();

    let pruned_fakenvapi = fakenvapi_rel.is_some();
    let pruned_optipatcher = optipatcher_rel.is_some();
    let pruned_anr_fg = anr_fg_rel.is_some();
    let manifest = irori_core::task::spawn_blocking(move || -> Result<Manifest> {
        let staging = StagingDir::new(&cache)?;
        let opti_stage = staging.path().join("optiscaler");
        extract_7z(&optiscaler_archive, &opti_stage, &cancel_bg)?;
        let opti_root = unwrap_single_root(&opti_stage);
        let opti_files = collect_files(&opti_root)?;

        let mut optiscaler_dll: Option<PathBuf> = None;
        let mut optiscaler_ini: Option<PathBuf> = None;
        let mut bundled_fakenvapi_dll: Option<(String, PathBuf)> = None;
        let mut bundled_fakenvapi_ini: Option<PathBuf> = None;
        let mut extra_files: Vec<(PathBuf, PathBuf)> = Vec::new();

        for (rel, full) in opti_files {
            let file_name = rel.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if rel.components().count() == 1 && file_name.eq_ignore_ascii_case("optiscaler.dll") {
                optiscaler_dll = Some(full);
            } else if rel.components().count() == 1
                && file_name.eq_ignore_ascii_case("optiscaler.ini")
            {
                optiscaler_ini = Some(full);
            } else if rel.components().count() == 1
                && (file_name.eq_ignore_ascii_case("nvapi64.dll")
                    || file_name.eq_ignore_ascii_case("fakenvapi.dll"))
            {
                bundled_fakenvapi_dll = Some((file_name.to_ascii_lowercase(), full));
            } else if rel.components().count() == 1
                && file_name.eq_ignore_ascii_case("fakenvapi.ini")
            {
                bundled_fakenvapi_ini = Some(full);
            } else if is_setup_script(&rel) {
                continue;
            } else {
                extra_files.push((rel, full));
            }
        }

        let dll_src =
            optiscaler_dll.context("The OptiScaler archive does not contain OptiScaler.dll")?;
        verify_x64_pe(&dll_src, "OptiScaler.dll")?;

        // Stage the archive's OptiScaler.ini template so unmodified installs
        // receive the new template on update, while user-modified or
        // pre-existing OptiScaler.ini files on disk are kept untouched by
        // update_staged / apply_staged and only surgically patched for
        // Irori-managed keys ([Plugins] and [fakenvapi]).
        let existing_ini_path = found.dir.join("OptiScaler.ini");
        let existing_ini_was_modified_or_untracked = existing_ini_path.is_file()
            && !is_tracked_unmodified_file(
                &existing_ini_path,
                Path::new("OptiScaler.ini"),
                previous_in_dir.as_ref(),
            );
        let template_ini = match optiscaler_ini {
            Some(path) => read_small_text(&path)?,
            None => String::new(),
        };
        let patched_template_ini = patch_optiscaler_ini_with_options(
            &template_ini,
            &config,
            PatchOptions {
                previous: None,
                default_shortcut_key: default_shortcut_key.as_deref(),
                keep_asi_plugins: true,
            },
        );

        let proxy_existing = if overwrite_proxy {
            Existing::Overwrite
        } else {
            Existing::Refuse
        };
        let mut staged = vec![
            StagedFile::from_file(config.proxy_dll.file_name(), dll_src, proxy_existing),
            StagedFile::from_bytes(
                "OptiScaler.ini",
                patched_template_ini.into_bytes(),
                Existing::Keep,
            ),
        ];

        let staged_has_optiscaler_dir = extra_files.iter().any(|(rel, _)| {
            rel.components()
                .next()
                .is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("OptiScaler"))
        });
        for (rel, full) in extra_files {
            staged.push(StagedFile::from_file(rel, full, Existing::Keep));
        }

        let installed_nvapi64 = if let Some(fake_archive) = fakenvapi_archive {
            stage_fakenvapi_for_install(
                &fake_archive,
                staging.path(),
                bundled_fakenvapi_dll,
                bundled_fakenvapi_ini.as_deref(),
                &config,
                &cancel_bg,
                &mut staged,
            )?
        } else {
            false
        };

        if let Some(asi_src) = optipatcher_file {
            verify_x64_pe(&asi_src, "OptiPatcher.asi")?;
            staged.push(StagedFile::from_file(
                OPTIPATCHER_REL_PATH,
                asi_src,
                Existing::Keep,
            ));
        }

        let anr_ini_state = if let Some(anr_archive) = anr_fg_archive {
            stage_anr_fg_for_install(
                &anr_archive,
                AnrFgStageCtx {
                    game_dir: &found.dir,
                    existing_ini_path: &existing_ini_path,
                    template_ini: &template_ini,
                    staged_has_optiscaler_dir,
                    previous_in_dir: previous_in_dir.as_ref(),
                    config: &config,
                    staging_root: staging.path(),
                    cancel: &cancel_bg,
                },
                &mut staged,
            )?
        } else {
            None
        };

        let mut overrides = Vec::new();
        if let Some(stem) = config.proxy_dll.override_stem() {
            overrides.push(stem.to_string());
        }
        if installed_nvapi64 {
            overrides.push("nvapi64".to_string());
        }

        let patch_config = config.clone();
        let base = Manifest {
            kind: GraphicsMod::Optiscaler,
            version,
            exe: found.exe,
            machine: found.machine,
            api: found.api.unwrap_or(Api::Dxgi),
            dll: config.proxy_dll.file_name().to_string(),
            dir: found.dir.clone(),
            enabled: true,
            complete: false,
            overrides,
            files: Vec::new(),
            created_dirs: Vec::new(),
            addon: false,
            source: Some(ModSource {
                id: config.channel.id().to_string(),
                title: format!("OptiScaler ({})", config.channel.label()),
            }),
            optiscaler: Some(config),
        };

        let result_manifest = if let Some(prev) = &previous_in_dir {
            journal::update_staged(&journal_path, prev, base, staged, &|| {
                cancel_bg.is_cancelled()
            })?
        } else {
            journal::apply_staged(&journal_path, base, staged, &|| cancel_bg.is_cancelled())?
        };

        // If OptiScaler.ini was user-modified or pre-existing (kept untouched
        // by update_staged / apply_staged) and Irori-managed keys changed,
        // write only the surgically patched text atomically without claiming
        // ownership in manifest.files.
        if existing_ini_was_modified_or_untracked && existing_ini_path.is_file() {
            let current_text = read_small_text(&existing_ini_path)?;
            let prev_cfg = previous_in_dir.as_ref().and_then(|p| p.optiscaler.as_ref());
            let keep_asi_plugins = has_asi_plugins(&found.dir, &current_text);
            let surgically_patched = patch_optiscaler_ini_with_options(
                &current_text,
                &patch_config,
                PatchOptions {
                    previous: prev_cfg,
                    default_shortcut_key: default_shortcut_key.as_deref(),
                    keep_asi_plugins,
                },
            );
            if surgically_patched != current_text {
                json_store::write_bytes(&existing_ini_path, surgically_patched.as_bytes())
                    .with_context(|| format!("Could not save {}", existing_ini_path.display()))?;
            }
        }

        if let Some((ini_rel, true)) = anr_ini_state {
            patch_kept_anr_fg_ini(
                &found.dir.join(ini_rel),
                previous_in_dir.as_ref().and_then(|p| p.optiscaler.as_ref()),
                &patch_config,
            )?;
        }

        prune_cache_assets(
            &cache,
            &journal_path,
            &keep_assets,
            pruned_fakenvapi,
            pruned_optipatcher,
            pruned_anr_fg,
        );
        Ok(result_manifest)
    })
    .await
    .context("The OptiScaler install stopped")??;

    Ok(OptiscalerInstallResult {
        manifest,
        release,
        fakenvapi: fakenvapi_rel,
        optipatcher: optipatcher_rel,
        anr_fg: anr_fg_rel,
    })
}

/// Reconfigure an existing OptiScaler installation in-place without updating
/// the OptiScaler binary version or re-extracting untouched archives.
///
/// - Changing `proxy_dll` performs a single atomic rename with zero disk copy
///   and zero hashing.
/// - Toggling `gpu_driver` or `enable_optipatcher` fetches/adds or removes only
///   the affected companion files and surgically patches `OptiScaler.ini`.
/// - Changing `shortcut_key` patches `[Menu] ShortcutKey` in `OptiScaler.ini`
///   in-place with zero network requests.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub async fn reconfigure(
    journal_path: PathBuf,
    manifest: Manifest,
    new_config: OptiscalerConfig,
    cache: PathBuf,
    endpoints: OptiscalerEndpoints,
    step: Arc<dyn Fn(Step) + Send + Sync>,
    progress: ProgressSink,
    cancel: CancellationToken,
) -> Result<Manifest> {
    reconfigure_with(
        journal_path,
        manifest,
        new_config,
        OptiscalerReconfigureOptions::default(),
        cache,
        endpoints,
        step,
        progress,
        cancel,
    )
    .await
}

/// Like [`reconfigure`], with explicit overwrite confirmation and global
/// shortcut-key fallback options.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub async fn reconfigure_with(
    journal_path: PathBuf,
    mut manifest: Manifest,
    mut new_config: OptiscalerConfig,
    options: OptiscalerReconfigureOptions,
    cache: PathBuf,
    endpoints: OptiscalerEndpoints,
    step: Arc<dyn Fn(Step) + Send + Sync>,
    progress: ProgressSink,
    cancel: CancellationToken,
) -> Result<Manifest> {
    manifest.checked()?;
    let old_config = manifest.optiscaler.clone().unwrap_or_default();

    let need_fakenvapi = old_config.gpu_driver != GpuDriverMode::MesaAuto
        && new_config.gpu_driver == GpuDriverMode::MesaAuto;
    let need_optipatcher = !old_config.enable_optipatcher && new_config.enable_optipatcher;
    let need_anr_fg = !old_config.enable_anr_fg && new_config.enable_anr_fg;

    let fakenvapi_archive = if need_fakenvapi {
        if cancel.is_cancelled() {
            bail!(irori_runtime::Cancelled);
        }
        step(Step::DownloadingFakenvapi);
        let rel = fetch_fakenvapi_release(&endpoints, &cache, false).await?;
        Some(download_verified_asset(&rel, &cache, &progress, &cancel).await?)
    } else {
        None
    };

    let optipatcher_file = if need_optipatcher {
        if cancel.is_cancelled() {
            bail!(irori_runtime::Cancelled);
        }
        step(Step::DownloadingOptipatcher);
        let rel = fetch_optipatcher_release(&endpoints, &cache, false).await?;
        Some(download_verified_asset(&rel, &cache, &progress, &cancel).await?)
    } else {
        None
    };

    let anr_fg_archive = if need_anr_fg {
        if cancel.is_cancelled() {
            bail!(irori_runtime::Cancelled);
        }
        step(Step::DownloadingAnrFg);
        let rel = fetch_anr_fg_release(&endpoints, &cache, false).await?;
        new_config.anr_fg_version = Some(rel.version.clone());
        Some(download_verified_asset(&rel, &cache, &progress, &cancel).await?)
    } else if new_config.enable_anr_fg {
        new_config.anr_fg_version = old_config.anr_fg_version.clone();
        None
    } else {
        new_config.anr_fg_version = None;
        None
    };

    if cancel.is_cancelled() {
        bail!(irori_runtime::Cancelled);
    }

    step(Step::Writing);
    let cancel_bg = cancel.clone();
    irori_core::task::spawn_blocking(move || -> Result<Manifest> {
        let dir = manifest.dir.clone();
        if !dir.is_dir() {
            bail!("The game folder {} does not exist", dir.display());
        }

        // 1. Atomic proxy rename when ProxyDll changes (zero copy, zero re-hash).
        let new_dll = new_config.proxy_dll.file_name();
        let renamed_proxy: Option<(PathBuf, PathBuf, String)> =
            if !manifest.dll.eq_ignore_ascii_case(new_dll) {
                let from = manifest.dll_path();
                let mut next = manifest.clone();
                next.dll = new_dll.to_string();
                let to = next.dll_path();

                let new_active = dir.join(new_dll);
                let new_disabled = dir.join(format!("{new_dll}{}", journal::DISABLED_SUFFIX));
                let active_exists = std::fs::symlink_metadata(&new_active).is_ok();
                let disabled_exists = std::fs::symlink_metadata(&new_disabled).is_ok();
                if !options.overwrite_proxy && (active_exists || disabled_exists) {
                    bail!(ReshadeError::DllTaken {
                        name: new_dll.to_string(),
                    });
                }
                if std::fs::symlink_metadata(&from).is_err() {
                    bail!(
                        "OptiScaler's {} is no longer in the game folder",
                        manifest.dll
                    );
                }
                if options.overwrite_proxy {
                    // Remove any existing destination before renaming so the
                    // replacement succeeds on Windows as well as Unix.
                    if std::fs::symlink_metadata(&to).is_ok() {
                        std::fs::remove_file(&to)
                            .with_context(|| format!("Could not replace {}", to.display()))?;
                    }
                    let stale = if to == new_active {
                        &new_disabled
                    } else {
                        &new_active
                    };
                    if std::fs::symlink_metadata(stale).is_ok() {
                        let _ = std::fs::remove_file(stale);
                    }
                }
                std::fs::rename(&from, &to)
                    .with_context(|| format!("Could not rename {}", from.display()))?;
                Some((from, to, manifest.dll.clone()))
            } else {
                None
            };

        if let Some((ref from, ref to, ref old_dll)) = renamed_proxy {
            let old_rel = PathBuf::from(old_dll);
            for rec in &mut manifest.files {
                if rec.path == old_rel {
                    rec.path = PathBuf::from(new_dll);
                }
            }
            manifest.dll = new_dll.to_string();

            let mut updated_overrides = Vec::new();
            if let Some(stem) = new_config.proxy_dll.override_stem() {
                updated_overrides.push(stem.to_string());
            }
            let old_stem = ProxyDll::from_file_name(old_dll).and_then(|p| p.override_stem());
            for ov in &manifest.overrides {
                if Some(ov.as_str()) != old_stem
                    && !ov.eq_ignore_ascii_case("OptiScaler.asi")
                    && !updated_overrides.iter().any(|x| x.eq_ignore_ascii_case(ov))
                {
                    updated_overrides.push(ov.clone());
                }
            }
            manifest.overrides = updated_overrides;

            // Roll back the rename if subsequent companion work fails before save.
            if let Err(err) = apply_reconfigure_companions(
                &dir,
                &cache,
                &mut manifest,
                &old_config,
                &new_config,
                options.default_shortcut_key.as_deref(),
                fakenvapi_archive.as_deref(),
                optipatcher_file.as_deref(),
                anr_fg_archive.as_deref(),
                &cancel_bg,
            )
            .and_then(|()| {
                manifest.optiscaler = Some(new_config.clone());
                journal::save_manifest(&journal_path, &manifest)
            }) {
                let _ = std::fs::rename(to, from);
                return Err(err);
            }
        } else {
            apply_reconfigure_companions(
                &dir,
                &cache,
                &mut manifest,
                &old_config,
                &new_config,
                options.default_shortcut_key.as_deref(),
                fakenvapi_archive.as_deref(),
                optipatcher_file.as_deref(),
                anr_fg_archive.as_deref(),
                &cancel_bg,
            )?;
            manifest.optiscaler = Some(new_config);
            journal::save_manifest(&journal_path, &manifest)?;
        }

        Ok(manifest)
    })
    .await
    .context("The OptiScaler reconfiguration stopped")?
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
fn apply_reconfigure_companions(
    dir: &Path,
    cache: &Path,
    manifest: &mut Manifest,
    old_config: &OptiscalerConfig,
    new_config: &OptiscalerConfig,
    default_shortcut_key: Option<&str>,
    fakenvapi_archive: Option<&Path>,
    optipatcher_file: Option<&Path>,
    anr_fg_archive: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<()> {
    // 2. FakeNVAPI companion updates.
    if old_config.gpu_driver != new_config.gpu_driver {
        match new_config.gpu_driver {
            GpuDriverMode::Nvidia => {
                for rel_str in ["fakenvapi.dll", "nvapi64.dll", "fakenvapi.ini"] {
                    remove_unmodified_tracked(dir, manifest, Path::new(rel_str));
                }
                manifest
                    .overrides
                    .retain(|o| !o.eq_ignore_ascii_case("nvapi64"));
            }
            GpuDriverMode::MesaAuto => {
                if let Some(fake_archive) = fakenvapi_archive {
                    let staging = StagingDir::new(cache)?;
                    let fake_stage = staging.path().join("fakenvapi");
                    extract_archive(fake_archive, &fake_stage, cancel)?;
                    let fake_files = collect_files(&fake_stage)?;

                    let picked = fake_files
                        .iter()
                        .find_map(|(rel, full)| {
                            let name = rel.file_name()?.to_str()?;
                            if name.eq_ignore_ascii_case("fakenvapi.dll")
                                || name.eq_ignore_ascii_case("nvapi64.dll")
                            {
                                Some((name.to_ascii_lowercase(), full.clone()))
                            } else {
                                None
                            }
                        })
                        .context(
                            "The FakeNVAPI archive does not contain fakenvapi.dll or nvapi64.dll",
                        )?;
                    let (fake_name, fake_src) = picked;
                    verify_x64_pe(&fake_src, &fake_name)?;
                    let fake_rel = PathBuf::from(&fake_name);
                    let fake_target = dir.join(&fake_rel);
                    if std::fs::symlink_metadata(&fake_target).is_err() {
                        ensure_no_symlinks(dir, &fake_rel)?;
                        let (sha256, size) = journal::sha256_file_with_size(&fake_src)?;
                        journal::copy_file_atomic_pub(&fake_src, &fake_target)?;
                        manifest.files.push(journal::FileRecord {
                            path: fake_rel,
                            sha256,
                            size,
                        });
                        if fake_name.eq_ignore_ascii_case("nvapi64.dll")
                            && !manifest
                                .overrides
                                .iter()
                                .any(|o| o.eq_ignore_ascii_case("nvapi64"))
                        {
                            manifest.overrides.push("nvapi64".to_string());
                        }
                    }

                    let ini_rel = PathBuf::from("fakenvapi.ini");
                    let ini_target = dir.join(&ini_rel);
                    if std::fs::symlink_metadata(&ini_target).is_err() {
                        let fake_ini_raw = fake_files
                            .iter()
                            .find(|(rel, _)| {
                                rel.file_name()
                                    .and_then(|n| n.to_str())
                                    .is_some_and(|n| n.eq_ignore_ascii_case("fakenvapi.ini"))
                            })
                            .map(|(_, full)| read_small_text(full))
                            .transpose()?
                            .unwrap_or_else(|| "[fakenvapi]\r\n".to_string());
                        let patched_fake_ini =
                            patch_fakenvapi_ini_for_config(&fake_ini_raw, None, new_config);
                        let bytes = patched_fake_ini.into_bytes();
                        let sha256 = journal::sha256_bytes(&bytes);
                        let size = bytes.len() as u64;
                        json_store::write_bytes(&ini_target, &bytes)?;
                        manifest.files.push(journal::FileRecord {
                            path: ini_rel,
                            sha256,
                            size,
                        });
                    }
                }
            }
        }
    }

    // 3. OptiPatcher toggle.
    if old_config.enable_optipatcher != new_config.enable_optipatcher {
        let rel = PathBuf::from(OPTIPATCHER_REL_PATH);
        if new_config.enable_optipatcher {
            if let Some(asi_src) = optipatcher_file {
                verify_x64_pe(asi_src, "OptiPatcher.asi")?;
                let target = dir.join(&rel);
                if std::fs::symlink_metadata(&target).is_err() {
                    ensure_no_symlinks(dir, &rel)?;
                    if let Some(parent) = rel.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        let parent_full = dir.join(parent);
                        if std::fs::symlink_metadata(&parent_full).is_err() {
                            std::fs::create_dir_all(&parent_full)?;
                            if !manifest.created_dirs.contains(&parent.to_path_buf()) {
                                manifest.created_dirs.push(parent.to_path_buf());
                            }
                        }
                    }
                    let (sha256, size) = journal::sha256_file_with_size(asi_src)?;
                    journal::copy_file_atomic_pub(asi_src, &target)?;
                    manifest.files.push(journal::FileRecord {
                        path: rel,
                        sha256,
                        size,
                    });
                }
            }
        } else {
            remove_unmodified_tracked(dir, manifest, &rel);
            manifest.created_dirs.retain(|d| {
                let still_used = manifest.files.iter().any(|r| r.path.starts_with(d));
                if !still_used {
                    let _ = std::fs::remove_dir(dir.join(d));
                }
                still_used
            });
        }
    }

    // 3b. ANR FG companion toggle.
    if old_config.enable_anr_fg != new_config.enable_anr_fg {
        reconfigure_anr_fg_companion(dir, cache, manifest, new_config, anr_fg_archive, cancel)?;
    }

    // 4. Surgical OptiScaler.ini, fakenvapi.ini, & nr_fg.ini patches when INI options changed.
    if old_config.ini_differs_from(new_config) {
        let _ = patch_tracked_ini_in_place(dir, manifest, Path::new("OptiScaler.ini"), |raw| {
            patch_optiscaler_ini_with_options(
                raw,
                new_config,
                PatchOptions {
                    previous: Some(old_config),
                    default_shortcut_key,
                    keep_asi_plugins: has_asi_plugins(dir, raw),
                },
            )
        })?;
    }
    if new_config.gpu_driver == GpuDriverMode::MesaAuto
        && old_config.fakenvapi_ini_differs_from(new_config)
    {
        let _ = patch_tracked_ini_in_place(dir, manifest, Path::new("fakenvapi.ini"), |raw| {
            patch_fakenvapi_ini_for_config(raw, Some(old_config), new_config)
        })?;
    }
    if old_config.enable_anr_fg
        && new_config.enable_anr_fg
        && old_config.anr_fg_ini_differs_from(new_config)
        && let Some(ini_rel) = anr_fg_ini_rel_path(manifest)
    {
        patch_tracked_ini_in_place(dir, manifest, &ini_rel, |raw| {
            patch_anr_fg_ini(raw, Some(old_config), new_config)
        })?;
    }

    Ok(())
}

struct DownloadedCompanions {
    fakenvapi_rel: Option<OptiscalerRelease>,
    fakenvapi_archive: Option<PathBuf>,
    optipatcher_rel: Option<OptiscalerRelease>,
    optipatcher_file: Option<PathBuf>,
    anr_fg_rel: Option<OptiscalerRelease>,
    anr_fg_archive: Option<PathBuf>,
}

async fn download_install_companions(
    config: &OptiscalerConfig,
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    step: &Arc<dyn Fn(Step) + Send + Sync>,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<DownloadedCompanions> {
    let (fakenvapi_rel, fakenvapi_archive) = match config.gpu_driver {
        GpuDriverMode::MesaAuto => {
            step(Step::DownloadingFakenvapi);
            let rel = fetch_fakenvapi_release(endpoints, cache, false).await?;
            let archive = download_verified_asset(&rel, cache, progress, cancel).await?;
            (Some(rel), Some(archive))
        }
        GpuDriverMode::Nvidia => (None, None),
    };

    let (optipatcher_rel, optipatcher_file) = if config.enable_optipatcher {
        step(Step::DownloadingOptipatcher);
        let rel = fetch_optipatcher_release(endpoints, cache, false).await?;
        let file = download_verified_asset(&rel, cache, progress, cancel).await?;
        (Some(rel), Some(file))
    } else {
        (None, None)
    };

    let (anr_fg_rel, anr_fg_archive) = if config.enable_anr_fg {
        step(Step::DownloadingAnrFg);
        let rel = fetch_anr_fg_release(endpoints, cache, false).await?;
        let archive = download_verified_asset(&rel, cache, progress, cancel).await?;
        (Some(rel), Some(archive))
    } else {
        (None, None)
    };

    Ok(DownloadedCompanions {
        fakenvapi_rel,
        fakenvapi_archive,
        optipatcher_rel,
        optipatcher_file,
        anr_fg_rel,
        anr_fg_archive,
    })
}

fn stage_fakenvapi_for_install(
    fake_archive: &Path,
    staging_root: &Path,
    bundled_dll: Option<(String, PathBuf)>,
    bundled_ini: Option<&Path>,
    config: &OptiscalerConfig,
    cancel: &CancellationToken,
    staged: &mut Vec<StagedFile>,
) -> Result<bool> {
    let fake_stage = staging_root.join("fakenvapi");
    extract_archive(fake_archive, &fake_stage, cancel)?;
    let fake_files = collect_files(&fake_stage)?;

    let picked = fake_files
        .iter()
        .find_map(|(rel, full)| {
            let name = rel.file_name()?.to_str()?;
            if name.eq_ignore_ascii_case("fakenvapi.dll")
                || name.eq_ignore_ascii_case("nvapi64.dll")
            {
                Some((name.to_ascii_lowercase(), full.clone()))
            } else {
                None
            }
        })
        .or(bundled_dll);
    let (fake_name, fake_src) =
        picked.context("The FakeNVAPI archive does not contain fakenvapi.dll or nvapi64.dll")?;
    verify_x64_pe(&fake_src, &fake_name)?;
    let installed_nvapi64 = fake_name.eq_ignore_ascii_case("nvapi64.dll");
    staged.push(StagedFile::from_file(fake_name, fake_src, Existing::Keep));

    let fake_ini_raw = fake_files
        .iter()
        .find(|(rel, _)| {
            rel.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("fakenvapi.ini"))
        })
        .map(|(_, full)| read_small_text(full))
        .or_else(|| bundled_ini.map(read_small_text))
        .transpose()?
        .unwrap_or_else(|| "[fakenvapi]\r\n".to_string());
    let patched_fake_ini = patch_fakenvapi_ini_for_config(&fake_ini_raw, None, config);
    staged.push(StagedFile::from_bytes(
        "fakenvapi.ini",
        patched_fake_ini.into_bytes(),
        Existing::Keep,
    ));
    Ok(installed_nvapi64)
}

struct AnrFgStageCtx<'a> {
    game_dir: &'a Path,
    existing_ini_path: &'a Path,
    template_ini: &'a str,
    staged_has_optiscaler_dir: bool,
    previous_in_dir: Option<&'a Manifest>,
    config: &'a OptiscalerConfig,
    staging_root: &'a Path,
    cancel: &'a CancellationToken,
}

fn stage_anr_fg_for_install(
    anr_archive: &Path,
    ctx: AnrFgStageCtx<'_>,
    staged: &mut Vec<StagedFile>,
) -> Result<Option<(PathBuf, bool)>> {
    let ini_for_path = if ctx.existing_ini_path.is_file() {
        read_small_text(ctx.existing_ini_path).unwrap_or_else(|_| ctx.template_ini.to_string())
    } else {
        ctx.template_ini.to_string()
    };
    let provider_rel =
        resolve_custom_providers_rel(ctx.game_dir, &ini_for_path, ctx.staged_has_optiscaler_dir)
            .join(ANR_FG_PROVIDER_NAME);
    let anr_stage = ctx.staging_root.join("anr_fg");
    let extracted = extract_anr_fg_addon(anr_archive, &anr_stage, ctx.cancel)?;

    let mut ini_state: Option<(PathBuf, bool)> = None;
    for (inner_rel, full_src, is_ini) in extracted.files {
        let target_rel = provider_rel.join(inner_rel);
        if is_ini {
            let target_path = ctx.game_dir.join(&target_rel);
            let modified_or_untracked = target_path.is_file()
                && !is_tracked_unmodified_file(&target_path, &target_rel, ctx.previous_in_dir);
            let raw = read_small_text(&full_src)?;
            let patched = patch_anr_fg_ini(&raw, None, ctx.config);
            ini_state = Some((target_rel.clone(), modified_or_untracked));
            staged.push(StagedFile::from_bytes(
                target_rel,
                patched.into_bytes(),
                Existing::Keep,
            ));
        } else {
            staged.push(StagedFile::from_file(
                target_rel,
                full_src,
                Existing::Overwrite,
            ));
        }
    }
    Ok(ini_state)
}

fn is_tracked_unmodified_file(
    target_path: &Path,
    target_rel: &Path,
    previous: Option<&Manifest>,
) -> bool {
    let Some(rec) = previous.and_then(|p| p.files.iter().find(|r| r.path == target_rel)) else {
        return false;
    };
    std::fs::symlink_metadata(target_path)
        .ok()
        .is_some_and(|m| m.is_file() && m.len() == rec.size)
        && journal::sha256_file_with_size(target_path).is_ok_and(|(h, _)| h == rec.sha256)
}

fn patch_kept_anr_fg_ini(
    anr_ini_path: &Path,
    prev_cfg: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> Result<()> {
    if !anr_ini_path.is_file() {
        return Ok(());
    }
    let current_text = read_small_text(anr_ini_path)?;
    let patched = patch_anr_fg_ini(&current_text, prev_cfg, config);
    if patched != current_text {
        json_store::write_bytes(anr_ini_path, patched.as_bytes())
            .with_context(|| format!("Could not save {}", anr_ini_path.display()))?;
    }
    Ok(())
}

fn reconfigure_anr_fg_companion(
    dir: &Path,
    cache: &Path,
    manifest: &mut Manifest,
    new_config: &OptiscalerConfig,
    anr_fg_archive: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<()> {
    if !new_config.enable_anr_fg {
        let anr_paths: Vec<PathBuf> = manifest
            .files
            .iter()
            .filter(|r| is_anr_fg_provider_path(&r.path))
            .map(|r| r.path.clone())
            .collect();
        for rel in anr_paths {
            remove_unmodified_tracked(dir, manifest, &rel);
        }
        let mut kept_dirs = Vec::new();
        for d in manifest.created_dirs.iter().rev() {
            let still_used = manifest.files.iter().any(|r| r.path.starts_with(d));
            if still_used {
                kept_dirs.push(d.clone());
            } else if let Err(err) = std::fs::remove_dir(dir.join(d)) {
                tracing::debug!("keeping non-empty directory {}: {err}", d.display());
            }
        }
        kept_dirs.reverse();
        manifest.created_dirs = kept_dirs;
        return Ok(());
    }

    let Some(anr_archive) = anr_fg_archive else {
        return Ok(());
    };
    let ini_text = read_small_text(&dir.join("OptiScaler.ini")).unwrap_or_default();
    let provider_rel =
        resolve_custom_providers_rel(dir, &ini_text, false).join(ANR_FG_PROVIDER_NAME);
    let staging = StagingDir::new(cache)?;
    let anr_stage = staging.path().join("anr_fg");
    let extracted = extract_anr_fg_addon(anr_archive, &anr_stage, cancel)?;

    for (inner_rel, src_path, is_ini) in extracted.files {
        let rel = provider_rel.join(inner_rel);
        ensure_no_symlinks(dir, &rel)?;
        let target = dir.join(&rel);
        if let Some(parent) = rel.parent() {
            let mut acc = PathBuf::new();
            for part in parent.components() {
                acc.push(part);
                let full = dir.join(&acc);
                if std::fs::symlink_metadata(&full).is_err() {
                    std::fs::create_dir(&full)?;
                    if !manifest.created_dirs.contains(&acc) {
                        manifest.created_dirs.push(acc.clone());
                    }
                }
            }
        }

        if is_ini {
            if std::fs::symlink_metadata(&target).is_err() {
                let raw = read_small_text(&src_path)?;
                let patched = patch_anr_fg_ini(&raw, None, new_config);
                let bytes = patched.into_bytes();
                let sha256 = journal::sha256_bytes(&bytes);
                let size = bytes.len() as u64;
                json_store::write_bytes(&target, &bytes)?;
                manifest.files.retain(|r| r.path != rel);
                manifest.files.push(journal::FileRecord {
                    path: rel,
                    sha256,
                    size,
                });
            } else {
                patch_kept_anr_fg_ini(&target, None, new_config)?;
            }
        } else {
            let (sha256, size) = journal::sha256_file_with_size(&src_path)?;
            journal::copy_file_atomic_pub(&src_path, &target)?;
            manifest.files.retain(|r| r.path != rel);
            manifest.files.push(journal::FileRecord {
                path: rel,
                sha256,
                size,
            });
        }
    }
    Ok(())
}

/// Surgically synchronize `[Menu] ShortcutKey` in `OptiScaler.ini` for an
/// installed game whose manifest inherits the global shortcut key
/// (`manifest.optiscaler.shortcut_key.is_none()`).
///
/// Returns `Ok(true)` when `OptiScaler.ini` was updated on disk, `Ok(false)`
/// when the game overrides the shortcut per game, is incomplete, lacks
/// `OptiScaler.ini`, or already matches. Blocking.
pub fn sync_global_shortcut_in_manifest(
    journal_path: &Path,
    manifest: &mut Manifest,
    global_shortcut: Option<&str>,
) -> Result<bool> {
    manifest.checked()?;
    if !manifest.complete {
        return Ok(false);
    }
    if manifest
        .optiscaler
        .as_ref()
        .and_then(|c| c.shortcut_key.as_deref())
        .is_some()
    {
        return Ok(false);
    }
    let target_key = global_shortcut
        .and_then(crate::optiscaler_keys::normalize_shortcut_key)
        .unwrap_or_else(|| crate::optiscaler_keys::SHORTCUT_AUTO.to_string());
    let dir = manifest.dir.clone();
    let changed = patch_tracked_ini_in_place(&dir, manifest, Path::new("OptiScaler.ini"), |raw| {
        patch_ini(raw, &[("Menu", "ShortcutKey", target_key.as_str())])
    })?;
    if changed {
        journal::save_manifest(journal_path, manifest)?;
    }
    Ok(changed)
}

fn patch_tracked_ini_in_place(
    dir: &Path,
    manifest: &mut Manifest,
    ini_rel: &Path,
    patch_fn: impl FnOnce(&str) -> String,
) -> Result<bool> {
    let ini_path = dir.join(ini_rel);
    if !ini_path.is_file() {
        return Ok(false);
    }
    let raw = read_small_text(&ini_path)?;
    let patched = patch_fn(&raw);
    if patched == raw {
        return Ok(false);
    }
    let tracked_unmodified = manifest
        .files
        .iter()
        .position(|r| r.path == ini_rel)
        .filter(|&idx| {
            let rec = &manifest.files[idx];
            std::fs::symlink_metadata(&ini_path)
                .ok()
                .is_some_and(|m| m.is_file() && m.len() == rec.size)
                && journal::sha256_file_with_size(&ini_path).is_ok_and(|(h, _)| h == rec.sha256)
        });
    let bytes = patched.into_bytes();
    json_store::write_bytes(&ini_path, &bytes)
        .with_context(|| format!("Could not save {}", ini_path.display()))?;
    if let Some(idx) = tracked_unmodified {
        manifest.files[idx].sha256 = journal::sha256_bytes(&bytes);
        manifest.files[idx].size = bytes.len() as u64;
    }
    Ok(true)
}

fn remove_unmodified_tracked(dir: &Path, manifest: &mut Manifest, rel: &Path) {
    let Some(idx) = manifest.files.iter().position(|r| r.path == rel) else {
        return;
    };
    let rec = manifest.files[idx].clone();
    let target = dir.join(rel);
    if let Ok(meta) = std::fs::symlink_metadata(&target)
        && meta.is_file()
        && meta.len() == rec.size
        && journal::sha256_file_with_size(&target).is_ok_and(|(h, _)| h == rec.sha256)
        && std::fs::remove_file(&target).is_ok()
    {
        manifest.files.remove(idx);
    }
}

/// Remove older cached archives under `<cache>/assets/` for updated component
/// buckets once no installed OptiScaler manifest still references them.
pub fn prune_cache_assets(
    cache: &Path,
    journal_path: &Path,
    keep_paths: &[PathBuf],
    pruned_fakenvapi: bool,
    pruned_optipatcher: bool,
    pruned_anr_fg: bool,
) {
    let assets_dir = cache.join("assets");
    let Ok(entries) = std::fs::read_dir(&assets_dir) else {
        return;
    };
    let in_use_versions = collect_installed_versions(journal_path);

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || keep_paths.iter().any(|k| k == &path) {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_optiscaler = lower.contains("optiscaler");
        let is_fakenvapi = lower.contains("fakenvapi");
        let is_optipatcher = lower.contains("optipatcher");
        let is_anr_fg = lower.contains("anr-fg-");

        let should_prune = (is_optiscaler && !version_in_use(&lower, &in_use_versions))
            || (pruned_fakenvapi && is_fakenvapi)
            || (pruned_optipatcher && is_optipatcher)
            || (pruned_anr_fg && is_anr_fg);

        if should_prune {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn collect_installed_versions(journal_path: &Path) -> Vec<String> {
    let mut versions = Vec::new();
    let Some(runner_dir) = journal_path.parent() else {
        return versions;
    };
    let Some(root) = runner_dir.parent() else {
        return versions;
    };
    // Only inspect runner subdirectories when journal lives in `<data>/reshade/optiscaler/<runner>/<app>.json`.
    let Ok(runners) = std::fs::read_dir(root) else {
        return versions;
    };
    for r in runners.flatten() {
        if !r.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(files) = std::fs::read_dir(r.path()) else {
            continue;
        };
        for f in files.flatten() {
            if f.path().extension().and_then(|e| e.to_str()) == Some("json")
                && let Ok(Some(m)) = journal::load(&f.path())
                && m.kind == GraphicsMod::Optiscaler
            {
                versions.push(m.version);
            }
        }
    }
    versions
}

fn version_in_use(lower_asset_name: &str, versions: &[String]) -> bool {
    versions.iter().any(|v| {
        let trimmed = v.trim();
        let core = trimmed
            .strip_prefix(['v', 'V'])
            .or_else(|| trimmed.strip_prefix("nightly-"))
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        let compact = core.replace('-', "");
        (!core.is_empty() && lower_asset_name.contains(&core))
            || (!compact.is_empty() && lower_asset_name.contains(&compact))
    })
}

/// Surgically add or remove `"<dll>"="native,builtin"` entries in the
/// `[Software\\Wine\\DllOverrides]` section of a Wine/Proton prefix `user.reg`.
///
/// Returns `Ok(true)` if the file was modified, `Ok(false)` if `user_reg` does
/// not exist yet or already matched the requested state.
pub fn sync_wine_user_reg_overrides(
    user_reg: &Path,
    add: &[&str],
    remove: &[&str],
) -> Result<bool> {
    if !user_reg.is_file() || (add.is_empty() && remove.is_empty()) {
        return Ok(false);
    }
    let raw_bytes = std::fs::read(user_reg)
        .with_context(|| format!("Could not read {}", user_reg.display()))?;
    let raw = String::from_utf8_lossy(&raw_bytes);
    let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };

    let add_clean: Vec<String> = add
        .iter()
        .map(|s| {
            s.trim()
                .strip_suffix(".dll")
                .or_else(|| s.trim().strip_suffix(".DLL"))
                .unwrap_or(s.trim())
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty() && !s.ends_with(".asi"))
        .collect();
    let remove_clean: Vec<String> = remove
        .iter()
        .map(|s| {
            s.trim()
                .strip_suffix(".dll")
                .or_else(|| s.trim().strip_suffix(".DLL"))
                .unwrap_or(s.trim())
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty() && !add_clean.iter().any(|a| a == s))
        .collect();

    if add_clean.is_empty() && remove_clean.is_empty() {
        return Ok(false);
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut in_overrides = false;
    let mut found_section = false;
    let mut applied_add = vec![false; add_clean.len()];

    let flush_adds = |out: &mut Vec<String>, applied: &mut [bool]| {
        let mut trailing_blanks = 0usize;
        while out
            .len()
            .checked_sub(trailing_blanks + 1)
            .and_then(|idx| out.get(idx))
            .is_some_and(|l| l.trim().is_empty())
        {
            trailing_blanks += 1;
        }
        let insert_at = out.len() - trailing_blanks;
        let mut to_insert = Vec::new();
        for (idx, name) in add_clean.iter().enumerate() {
            if !applied[idx] {
                to_insert.push(format!("\"{name}\"=\"native,builtin\"{eol}"));
                applied[idx] = true;
            }
        }
        if !to_insert.is_empty() {
            if insert_at > 0 && !out[insert_at - 1].ends_with('\n') {
                out[insert_at - 1].push_str(eol);
            }
            out.splice(insert_at..insert_at, to_insert);
        }
    };

    for raw_line in raw.split_inclusive('\n') {
        let (line_no_eol, line_eol) = if let Some(s) = raw_line.strip_suffix("\r\n") {
            (s, "\r\n")
        } else if let Some(s) = raw_line.strip_suffix('\n') {
            (s, "\n")
        } else {
            (raw_line, "")
        };
        let trimmed = line_no_eol.trim_start();
        if let Some((sec, _)) = trimmed.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if in_overrides {
                flush_adds(&mut out_lines, &mut applied_add);
                in_overrides = false;
            }
            if sec.eq_ignore_ascii_case(r"Software\\Wine\\DllOverrides") {
                in_overrides = true;
                found_section = true;
            }
            out_lines.push(raw_line.to_string());
            continue;
        }

        if in_overrides
            && let Some((key, _)) = trimmed.strip_prefix('"').and_then(|s| s.split_once('"'))
        {
            if remove_clean.iter().any(|r| r.eq_ignore_ascii_case(key)) {
                continue;
            }
            if let Some(idx) = add_clean.iter().position(|a| a.eq_ignore_ascii_case(key)) {
                applied_add[idx] = true;
                out_lines.push(format!(
                    "\"{}\"=\"native,builtin\"{line_eol}",
                    add_clean[idx]
                ));
                continue;
            }
        }
        out_lines.push(raw_line.to_string());
    }

    if in_overrides {
        flush_adds(&mut out_lines, &mut applied_add);
    }

    if !found_section && applied_add.iter().any(|a| !*a) {
        if let Some(last) = out_lines.last_mut()
            && !last.ends_with('\n')
        {
            last.push_str(eol);
        }
        if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
            out_lines.push(eol.to_string());
        }
        out_lines.push(format!("[Software\\\\Wine\\\\DllOverrides]{eol}"));
        for (idx, name) in add_clean.iter().enumerate() {
            if !applied_add[idx] {
                out_lines.push(format!("\"{name}\"=\"native,builtin\"{eol}"));
                applied_add[idx] = true;
            }
        }
    }

    let mut result = String::with_capacity(raw.len() + 64);
    for line in out_lines {
        result.push_str(&line);
    }
    if result.as_bytes() == raw_bytes {
        return Ok(false);
    }
    json_store::write_bytes(user_reg, result.as_bytes())
        .with_context(|| format!("Could not save {}", user_reg.display()))?;
    Ok(true)
}

#[cfg(test)]
#[path = "optiscaler_tests.rs"]
mod tests;
