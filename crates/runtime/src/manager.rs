//! The Wine manager: downloadable Wine/Proton builds from their projects'
//! release pages (GE-Proton, Proton-CachyOS, Proton-Wineland, DW-Proton,
//! UMU-Proton, Proton-EM, Proton-GE RTSP, Proton-Sarek, Wine-GE and Kron4ek's
//! Wine builds on GitHub; DW-Proton on its own Forgejo, dawn.wine), a cached
//! release list with install state, and install/remove with progress,
//! cancellation and SHA-512 or SHA-256 verification.
//!
//! The cache file uses Heroic's `wine-downloader-info.json` shape
//! (`{"wine-releases": [...]}`) so entries are interchangeable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use irori_core::WineInstallation;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::discovery;
mod catalog;
mod install;

pub use catalog::{
    WineUpdate, available_releases, cached_releases, check_updates, fetch_releases,
    newest_numbered, newest_release, pending_updates, update_releases,
};
#[cfg(test)]
use catalog::{fetch_releases_at, merge};
use install::file_name_of;
pub use install::{download_default_wine, install, install_base, remove, rollback, rollbacks};
#[cfg(test)]
use install::{should_rewrite_compat_tool_vdf, swap_in_previous};

/// A release source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReleaseKind {
    GeProton,
    ProtonCachyOs,
    WineGe,
    WineKron4ek,
    WineCrossover,
    WineStagingMac,
    GamePortingToolkit,
    /// Sikarugir `WS12` macOS Wine engines (`Sikarugir-App/Engines`).
    Sikarugir,
    /// Proton-Wineland (formerly Proton-CachyOS-Wineland): Proton with Wine's
    /// Wayland driver work and NTSync on by default.
    ProtonWineland,
    /// The open-source Proton build with `xgameruntime.dll` that Microsoft
    /// Store (GDK) games need; the Xbox store asks for it.
    NexusRuntime,
    /// Dawn Winery's Proton (fixes for gacha and anime games), released on
    /// its own Forgejo at dawn.wine; the GitHub copy is only a mirror.
    DwProton,
    /// The Proton umu itself downloads (Open Wine Components).
    UmuProton,
    /// Proton-EM, a development-oriented Proton (HDR and Wayland work).
    ProtonEm,
    /// Proton-GE with RTSP codec patches (commonly used for VRChat).
    ProtonGeRtsp,
    /// Proton-Sarek, Proton for older GPUs (DXVK for Vulkan 1.1 hardware).
    ProtonSarek,
}

impl ReleaseKind {
    pub const ALL: [ReleaseKind; 15] = [
        ReleaseKind::GeProton,
        ReleaseKind::ProtonCachyOs,
        ReleaseKind::ProtonWineland,
        ReleaseKind::DwProton,
        ReleaseKind::UmuProton,
        ReleaseKind::ProtonEm,
        ReleaseKind::ProtonGeRtsp,
        ReleaseKind::ProtonSarek,
        ReleaseKind::NexusRuntime,
        ReleaseKind::WineGe,
        ReleaseKind::WineKron4ek,
        ReleaseKind::GamePortingToolkit,
        ReleaseKind::Sikarugir,
        ReleaseKind::WineCrossover,
        ReleaseKind::WineStagingMac,
    ];

    /// Sources refreshed by default (Heroic's Linux defaults).
    pub const DEFAULT: [ReleaseKind; 2] = [ReleaseKind::GeProton, ReleaseKind::ProtonCachyOs];

    /// Sources offered on a host, in display order.
    pub fn for_host(host: irori_core::HostPlatform) -> &'static [Self] {
        match host {
            irori_core::HostPlatform::Linux => &[
                Self::GeProton,
                Self::ProtonCachyOs,
                Self::ProtonWineland,
                Self::DwProton,
                Self::UmuProton,
                Self::ProtonEm,
                Self::ProtonGeRtsp,
                Self::ProtonSarek,
                Self::NexusRuntime,
                Self::WineGe,
                Self::WineKron4ek,
            ],
            irori_core::HostPlatform::Mac => &[
                Self::GamePortingToolkit,
                Self::Sikarugir,
                Self::WineCrossover,
                Self::WineStagingMac,
            ],
            irori_core::HostPlatform::Windows => &[],
        }
    }
    pub fn available() -> &'static [Self] {
        Self::for_host(irori_core::HostPlatform::current())
    }

    /// The `type` string stored in release entries.
    pub fn type_str(self) -> &'static str {
        match self {
            ReleaseKind::GeProton => "GE-Proton",
            ReleaseKind::ProtonCachyOs => "Proton-CachyOS",
            ReleaseKind::ProtonWineland => "Proton-Wineland",
            ReleaseKind::WineGe => "Wine-GE",
            ReleaseKind::WineKron4ek => "Wine-Kron4ek",
            Self::WineCrossover => "Wine-Crossover",
            Self::WineStagingMac => "Wine-Staging-macOS",
            Self::GamePortingToolkit => "Game-Porting-Toolkit",
            Self::Sikarugir => "Sikarugir",
            Self::NexusRuntime => "Nexus-Runtime",
            Self::DwProton => "DW-Proton",
            Self::UmuProton => "UMU-Proton",
            Self::ProtonEm => "Proton-EM",
            Self::ProtonGeRtsp => "Proton-GE-RTSP",
            Self::ProtonSarek => "Proton-Sarek",
        }
    }

    pub fn from_type(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.type_str() == s)
    }

    /// The releases API endpoint: GitHub's, or for DW-Proton its Forgejo's,
    /// which answers in the same shape.
    pub fn url(self) -> &'static str {
        match self {
            ReleaseKind::GeProton => {
                "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases"
            }
            ReleaseKind::ProtonCachyOs => {
                "https://api.github.com/repos/CachyOS/proton-cachyos/releases"
            }
            ReleaseKind::ProtonWineland => {
                "https://api.github.com/repos/nanomatters/proton-salkim/releases"
            }
            ReleaseKind::WineGe => {
                "https://api.github.com/repos/GloriousEggroll/wine-ge-custom/releases"
            }
            ReleaseKind::WineKron4ek => "https://api.github.com/repos/Kron4ek/Wine-Builds/releases",
            Self::WineCrossover => {
                "https://api.github.com/repos/Heroic-Games-Launcher/wine-crossover/releases"
            }
            Self::WineStagingMac => "https://api.github.com/repos/Gcenx/macOS_Wine_builds/releases",
            Self::GamePortingToolkit => {
                "https://api.github.com/repos/Gcenx/game-porting-toolkit/releases"
            }
            Self::Sikarugir => crate::sikarugir::RELEASE_URL,
            Self::NexusRuntime => "https://api.github.com/repos/domsvoboda/nexus-runtime/releases",
            Self::DwProton => "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases",
            Self::UmuProton => {
                "https://api.github.com/repos/Open-Wine-Components/umu-proton/releases"
            }
            Self::ProtonEm => "https://api.github.com/repos/BananaWorks07/Proton/releases",
            Self::ProtonGeRtsp => {
                "https://api.github.com/repos/SpookySkeletons/proton-ge-rtsp/releases"
            }
            Self::ProtonSarek => "https://api.github.com/repos/pythonlover02/Proton-Sarek/releases",
        }
    }

    /// The list address asking for `count` releases: GitHub pages with
    /// `per_page`, Forgejo with `limit`.
    pub fn list_url(self, count: u32) -> String {
        let url = self.url();
        if url.contains("/releases/tags/") {
            url.to_string()
        } else if url.starts_with("https://api.github.com/") {
            format!("{url}?per_page={count}")
        } else {
            format!("{url}?limit={count}")
        }
    }

    /// Whether builds of this source are Proton (installed into the Proton
    /// directory) rather than Wine.
    pub fn is_proton(self) -> bool {
        matches!(
            self,
            ReleaseKind::GeProton
                | ReleaseKind::ProtonCachyOs
                | ReleaseKind::ProtonWineland
                | ReleaseKind::NexusRuntime
                | ReleaseKind::DwProton
                | ReleaseKind::UmuProton
                | ReleaseKind::ProtonEm
                | ReleaseKind::ProtonGeRtsp
                | ReleaseKind::ProtonSarek
        )
    }
}

/// One downloadable build (Heroic's `WineVersionInfo`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    /// Install folder name and display name (`GE-Proton10-20`,
    /// `GE-Proton-latest`, …).
    pub version: String,
    /// Source type string (see [`ReleaseKind::type_str`]).
    #[serde(rename = "type")]
    pub kind: String,
    /// Publication date, `YYYY-MM-DD`.
    pub date: String,
    pub download: String,
    /// Download size in bytes.
    pub downsize: u64,
    /// Size on disk after install, in bytes (0 when unknown).
    pub disksize: u64,
    /// URL of the `.sha512sum` (or `.sha256sum`) file, empty when the source
    /// publishes none.
    pub checksum: String,
    pub release_notes_link: String,
    #[serde(rename = "installDir", skip_serializing_if = "Option::is_none")]
    pub install_dir: Option<String>,
    #[serde(rename = "isInstalled", skip_serializing_if = "Option::is_none")]
    pub is_installed: Option<bool>,
    #[serde(rename = "hasUpdate", skip_serializing_if = "Option::is_none")]
    pub has_update: Option<bool>,
    /// The build this one replaced in place, kept so it can come back.
    #[serde(rename = "previousDir", skip_serializing_if = "Option::is_none")]
    pub previous_dir: Option<String>,
    /// The build for x86-64-v3 processors (AVX2 and the rest of that level),
    /// where the source publishes one beside `download` (Proton-CachyOS,
    /// Proton-Wineland). Irori-only.
    #[serde(rename = "iroriDownloadV3", skip_serializing_if = "Option::is_none")]
    pub download_v3: Option<String>,
    /// The checksum file of `download_v3`.
    #[serde(rename = "iroriChecksumV3", skip_serializing_if = "Option::is_none")]
    pub checksum_v3: Option<String>,
    /// Whether the upstream release was published as a prerelease. Irori-only.
    #[serde(rename = "iroriPrerelease", default, skip_serializing_if = "is_false")]
    pub prerelease: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl Release {
    /// Whether this entry is the synthetic `<type>-latest` channel.
    pub fn is_latest(&self) -> bool {
        self.version.ends_with("-latest")
    }
    /// The archive and checksum to install: the x86-64-v3 build when one is
    /// published and `v3` asks for it, else the baseline build.
    pub fn asset(&self, v3: bool) -> (&str, &str) {
        match (&self.download_v3, v3) {
            (Some(download), true) if !download.is_empty() => (
                download.as_str(),
                self.checksum_v3.as_deref().unwrap_or_default(),
            ),
            _ => (self.download.as_str(), self.checksum.as_str()),
        }
    }

    pub fn release_kind(&self) -> Option<ReleaseKind> {
        ReleaseKind::from_type(&self.kind)
    }

    /// Installed and present on disk.
    pub fn installed(&self) -> bool {
        self.is_installed == Some(true)
            && self
                .install_dir
                .as_deref()
                .is_some_and(|d| !d.is_empty() && Path::new(d).is_dir())
    }

    /// The Wine/Proton installation of an installed release.
    pub fn installation(&self) -> Option<WineInstallation> {
        let dir = PathBuf::from(self.install_dir.as_deref()?);
        if !dir.is_dir() {
            return None;
        }
        if self.release_kind() == Some(ReleaseKind::GamePortingToolkit) {
            let mut wine = discovery::wine_build(&dir, &self.version);
            wine.kind = irori_core::WineKind::Toolkit;
            return Some(wine);
        }
        let is_wine = self
            .release_kind()
            .map_or_else(|| self.kind.contains("Wine"), |k| !k.is_proton());
        Some(if is_wine {
            discovery::wine_build(&dir, &self.version)
        } else {
            discovery::proton_build(&dir, &self.version)
        })
    }

    fn same_as(&self, other: &Release) -> bool {
        self.kind == other.kind
            && (self.version == other.version
                || self.version == format!("Proton-{}", other.version)
                || (other.version == "GE-Proton-latest" && self.version == "Proton-GE-latest"))
    }
}

/// Parser revision for cached release lists. Bump when release-selection or
/// asset-filtering rules change so each source refreshes once even when its
/// upstream Atom feed has not changed.
const CACHE_SCHEMA_VERSION: u32 = 3;

/// The cache file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseStore {
    #[serde(rename = "wine-releases")]
    pub releases: Vec<Release>,
    /// Unix time of the last successful fetch, per type.
    #[serde(rename = "fetchedAt")]
    pub fetched_at: BTreeMap<String, u64>,
    /// Parser revision last used to populate each source in `releases`.
    #[serde(
        rename = "iroriSourceSchema",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub source_schema: BTreeMap<String, u32>,
}

impl ReleaseStore {
    fn source_schema_current(&self, kind: ReleaseKind) -> bool {
        self.source_schema.get(kind.type_str()) == Some(&CACHE_SCHEMA_VERSION)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GhAsset {
    pub(crate) name: String,
    pub(crate) browser_download_url: String,
    #[serde(default)]
    pub(crate) size: u64,
    #[serde(default)]
    pub(crate) updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GhRelease {
    pub(crate) tag_name: String,
    #[serde(default)]
    pub(crate) published_at: Option<String>,
    #[serde(default)]
    pub(crate) html_url: String,
    #[serde(default)]
    pub(crate) draft: bool,
    #[serde(default)]
    pub(crate) prerelease: bool,
    #[serde(default)]
    pub(crate) assets: Vec<GhAsset>,
}

#[expect(clippy::expect_used, reason = "valid regex")]
static ARM_ASSET: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"-(aarch64|arm64)\.tar\.(gz|xz|zst|bz2)$").expect("valid regex"));
/// Proton-Wineland's baseline x86-64 build (`proton-wineland-<version>-x86_64.tar.xz`).
/// Its `_v3` build needs a newer CPU and its `_wow64` build drops 32-bit
/// libraries, so neither is a safe default.
#[expect(clippy::expect_used, reason = "valid regex")]
static WINELAND_ASSET: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^proton-wineland-[0-9A-Za-z.+_-]+?-(x86_64|arm64|aarch64)\.tar\.xz$")
        .expect("valid regex")
});

/// Whether a release version names a regular build rather than a prerelease,
/// nightly, test, or single-game specialty build (`-rc`, `-beta`, `-alpha`,
/// `-nightly`, `-HDRTEST`, `-LoL`).
pub(crate) fn is_regular_version(version: &str) -> bool {
    !version.split(['-', '_', '.']).any(|token| {
        let lower = token.to_ascii_lowercase();
        let stem = lower.trim_end_matches(|c: char| c.is_ascii_digit());
        matches!(
            stem,
            "alpha" | "beta" | "rc" | "nightly" | "canary" | "preview" | "lol" | "test"
        ) || (stem != "latest" && stem.ends_with("test"))
    })
}

/// CPU architecture name as used by release assets.
pub fn host_arch() -> &'static str {
    std::env::consts::ARCH
}

/// Heroic's `isCompatibleDownload`: whether `url` is a build for `arch`.
pub fn is_compatible_download(kind: &str, url: &str, arch: &str) -> bool {
    let arm = arch == "aarch64" || arch == "arm64";
    match ReleaseKind::from_type(kind) {
        Some(ReleaseKind::ProtonCachyOs) => {
            let suffix = if arm {
                "-arm64.tar.xz"
            } else {
                "-x86_64.tar.xz"
            };
            url.ends_with(suffix)
        }
        Some(ReleaseKind::GeProton) => {
            (url.ends_with(".tar.gz") || url.ends_with(".tar.xz")) && ARM_ASSET.is_match(url) == arm
        }
        Some(ReleaseKind::ProtonWineland) => WINELAND_ASSET
            .captures(&file_name_of(url))
            .is_some_and(|c| (&c[1] != "x86_64") == arm),
        Some(ReleaseKind::WineKron4ek) => !arm,
        Some(ReleaseKind::NexusRuntime) => {
            let name = file_name_of(url);
            let suffix = if arm {
                "-aarch64.tar.xz"
            } else {
                "-x86_64.tar.xz"
            };
            name.starts_with("nexus-runtime-") && name.ends_with(suffix)
        }
        Some(ReleaseKind::GamePortingToolkit) => arm,
        Some(ReleaseKind::DwProton) => {
            let name = file_name_of(url);
            let suffix = if arm {
                "-aarch64.tar.xz"
            } else {
                "-x86_64.tar.xz"
            };
            name.starts_with("dwproton-") && name.ends_with(suffix)
        }
        // Older UMU-Proton builds omit the architecture (x86-64 only);
        // newer ones publish separate `-x86_64` and `-aarch64` tarballs.
        Some(ReleaseKind::UmuProton) => {
            let name = file_name_of(url);
            name.starts_with("UMU-Proton-") && is_tarball(&name) && ARM_ASSET.is_match(&name) == arm
        }
        // These publish x86-64 builds only, without an architecture in the
        // name. Reject `-aarch64`/`-arm64` archives if a project ever adds them.
        Some(ReleaseKind::ProtonEm) => {
            let name = file_name_of(url);
            !arm && name.starts_with("proton-EM-")
                && is_tarball(&name)
                && !ARM_ASSET.is_match(&name)
        }
        Some(ReleaseKind::ProtonGeRtsp) => {
            let name = file_name_of(url);
            !arm && (name.starts_with("proton-rtsp-") || name.starts_with("GE-Proton"))
                && is_tarball(&name)
                && !ARM_ASSET.is_match(&name)
        }
        // `-async` builds turn on DXVK's asynchronous shader compiling,
        // which some online games' anticheat takes for cheating.
        Some(ReleaseKind::ProtonSarek) => {
            let name = file_name_of(url);
            !arm && name.starts_with("Proton-Sarek")
                && is_tarball(&name)
                && !name.contains("-async")
                && !ARM_ASSET.is_match(&name)
        }
        _ => true,
    }
}

/// The x86-64-v3 build published beside `baseline` (`…-x86_64.tar.xz` and
/// `…-x86_64_v3.tar.xz`), for the sources that publish one.
fn v3_asset<'a>(kind: ReleaseKind, baseline: &str, assets: &'a [GhAsset]) -> Option<&'a GhAsset> {
    if !matches!(
        kind,
        ReleaseKind::ProtonCachyOs | ReleaseKind::ProtonWineland
    ) {
        return None;
    }
    let wanted = format!(
        "{}-x86_64_v3.tar.xz",
        baseline.strip_suffix("-x86_64.tar.xz")?
    );
    assets.iter().find(|a| a.name == wanted)
}

/// Whether this processor runs x86-64-v3 code: AVX, AVX2, BMI1, BMI2, F16C,
/// FMA, LZCNT, MOVBE and XSAVE, with the system saving AVX state.
pub fn cpu_supports_x86_64_v3() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx")
            && std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("bmi1")
            && std::arch::is_x86_feature_detected!("bmi2")
            && std::arch::is_x86_feature_detected!("f16c")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("lzcnt")
            && std::arch::is_x86_feature_detected!("movbe")
            && std::arch::is_x86_feature_detected!("xsave")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether to install x86-64-v3 builds: as the setting says, or, left on
/// automatic, when this processor runs them.
pub fn wants_x86_64_v3(level: irori_core::ProtonCpuLevel) -> bool {
    match level {
        irori_core::ProtonCpuLevel::Auto => cpu_supports_x86_64_v3(),
        irori_core::ProtonCpuLevel::Baseline => false,
        irori_core::ProtonCpuLevel::V3 => true,
    }
}

pub(crate) fn is_tarball(name: &str) -> bool {
    name.ends_with(".tar.gz")
        || name.ends_with(".tar.xz")
        || name.ends_with(".tar.zst")
        || name.ends_with(".tar.bz2")
}

/// The checksum files a source may publish beside `asset`, strongest first:
/// most publish SHA-512, Proton-EM SHA-256.
fn checksum_names(asset: &str) -> [String; 2] {
    let stem = asset
        .strip_suffix(".tar.gz")
        .or_else(|| asset.strip_suffix(".tar.xz"))
        .or_else(|| asset.strip_suffix(".tar.zst"))
        .unwrap_or(asset);
    [format!("{stem}.sha512sum"), format!("{stem}.sha256sum")]
}

/// Pick the strongest checksum asset published beside `asset`, accepting both
/// `<stem>.<sum>` and `<asset>.<sum>` (used by Proton-GE RTSP).
pub(crate) fn select_checksum(asset: &str, assets: &[GhAsset]) -> String {
    let [stem_512, stem_256] = checksum_names(asset);
    let candidates = [
        stem_512,
        format!("{asset}.sha512sum"),
        stem_256,
        format!("{asset}.sha256sum"),
    ];
    candidates
        .iter()
        .find_map(|wanted| assets.iter().find(|a| &a.name == wanted))
        .map(|a| a.browser_download_url.clone())
        .unwrap_or_default()
}

fn select_asset<'a>(kind: ReleaseKind, assets: &'a [GhAsset], arch: &str) -> Option<&'a GhAsset> {
    let ty = kind.type_str();
    match kind {
        ReleaseKind::GeProton
        | ReleaseKind::ProtonCachyOs
        | ReleaseKind::ProtonWineland
        | ReleaseKind::NexusRuntime
        | ReleaseKind::DwProton
        | ReleaseKind::UmuProton
        | ReleaseKind::ProtonEm
        | ReleaseKind::ProtonGeRtsp
        | ReleaseKind::ProtonSarek => assets
            .iter()
            .find(|a| is_compatible_download(ty, &a.browser_download_url, arch)),
        ReleaseKind::WineCrossover => assets
            .iter()
            .find(|a| a.name.starts_with("Wine-Crossover") && is_tarball(&a.name)),
        ReleaseKind::WineStagingMac => assets.iter().find(|a| {
            a.name.starts_with("wine-staging-")
                && (a.name.contains("macos-x64") || a.name.contains("osx64"))
                && is_tarball(&a.name)
        }),
        ReleaseKind::Sikarugir => None,
        ReleaseKind::GamePortingToolkit => assets.iter().find(|a| {
            is_compatible_download(ty, &a.browser_download_url, arch) && is_tarball(&a.name)
        }),
        ReleaseKind::WineGe => assets
            .iter()
            .filter(|a| is_tarball(&a.name))
            .find(|a| !a.name.contains("LoL"))
            .or_else(|| assets.iter().find(|a| is_tarball(&a.name))),
        ReleaseKind::WineKron4ek => {
            if !is_compatible_download(ty, "", arch) {
                return None;
            }
            assets
                .iter()
                .find(|a| a.name.ends_with("-staging-amd64.tar.xz"))
                .or_else(|| {
                    assets
                        .iter()
                        .find(|a| a.name.ends_with("-amd64.tar.xz") && !a.name.contains("tkg"))
                })
        }
    }
}

fn version_of(kind: ReleaseKind, tag: &str) -> String {
    match kind {
        ReleaseKind::WineKron4ek => format!("Wine-Kron4ek-{tag}-staging"),
        ReleaseKind::WineCrossover => format!("Wine-Crossover-{tag}"),
        ReleaseKind::WineStagingMac => format!("Wine-Staging-macOS-{tag}"),
        // Tags are `wineland-<version>`; the folder names the build in full.
        ReleaseKind::ProtonWineland => format!(
            "Proton-Wineland-{}",
            tag.strip_prefix("wineland-").unwrap_or(tag)
        ),
        ReleaseKind::NexusRuntime => {
            format!(
                "Nexus-Runtime-{}",
                tag.strip_prefix("runtime-").unwrap_or(tag)
            )
        }
        // Tags are `dwproton-11.0-17` and `EM-10.0-37`: the folder says
        // which Proton it is.
        ReleaseKind::DwProton => {
            format!("DW-Proton-{}", tag.strip_prefix("dwproton-").unwrap_or(tag))
        }
        ReleaseKind::ProtonEm => format!("Proton-EM-{}", tag.strip_prefix("EM-").unwrap_or(tag)),
        ReleaseKind::ProtonGeRtsp => {
            if tag.starts_with("GE-Proton") {
                tag.to_string()
            } else {
                format!(
                    "Proton-GE-RTSP-{}",
                    tag.strip_prefix("proton-rtsp-").unwrap_or(tag)
                )
            }
        }
        k if k.type_str().contains("Wine") => format!("Wine-{tag}"),
        _ => tag.to_string(),
    }
}

/// Turn a GitHub releases response into release entries, newest first, with
/// a synthetic `<type>-latest` entry at index 0 copied from the newest
/// non-prerelease regular build (falling back to the newest non-prerelease,
/// then the newest release overall).
pub(crate) fn releases_from_github(
    kind: ReleaseKind,
    gh: Vec<GhRelease>,
    arch: &str,
) -> Vec<Release> {
    let mut out: Vec<Release> = gh
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let asset = select_asset(kind, &r.assets, arch)?;
            let checksum_of = |name: &str| select_checksum(name, &r.assets);
            let checksum = checksum_of(&asset.name);
            let v3 = v3_asset(kind, &asset.name, &r.assets);
            Some(Release {
                download_v3: v3.map(|a| a.browser_download_url.clone()),
                checksum_v3: v3.map(|a| checksum_of(&a.name)),
                prerelease: r.prerelease,
                version: version_of(kind, &r.tag_name),
                kind: kind.type_str().into(),
                date: r
                    .published_at
                    .as_deref()
                    .and_then(|d| d.split('T').next())
                    .unwrap_or_default()
                    .to_string(),
                download: asset.browser_download_url.clone(),
                downsize: asset.size,
                disksize: 0,
                checksum,
                release_notes_link: r.html_url,
                ..Default::default()
            })
        })
        .collect();
    if let Some(base) = out
        .iter()
        .find(|r| !r.prerelease && is_regular_version(&r.version))
        .or_else(|| out.iter().find(|r| !r.prerelease))
        .or(out.first())
        .cloned()
    {
        out.insert(
            0,
            Release {
                version: format!("{}-latest", kind.type_str()),
                prerelease: false,
                ..base
            },
        );
    }
    out
}

#[cfg(test)]
mod tests;
