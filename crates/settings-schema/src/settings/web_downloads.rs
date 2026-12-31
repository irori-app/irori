//! Direct-link, BitTorrent, and optional cloud debrid preference schema
//! (`iroriWebDownloads`). Secrets (cloud debrid API keys) are never stored here;
//! they live exclusively in `irori-secrets` (`<config>/debrid.json`).

use serde::{Deserialize, Serialize};

/// Fixed concurrency cap for direct-link and BitTorrent downloads
/// (`iroriWebDownloads.maxConcurrent`).
pub const DEFAULT_WEB_DOWNLOAD_CONCURRENT: u32 = 5;

/// Default concurrent store installs/updates (`iroriMaxConcurrentDownloads`).
pub const DEFAULT_MAX_CONCURRENT_DOWNLOADS: u32 = 2;
/// Minimum configurable concurrent store installs/updates.
pub const MIN_CONCURRENT_DOWNLOADS: u32 = 1;
/// Maximum configurable concurrent store installs/updates.
pub const MAX_CONCURRENT_DOWNLOADS: u32 = 3;

pub(super) const fn default_max_concurrent_downloads() -> u32 {
    DEFAULT_MAX_CONCURRENT_DOWNLOADS
}

impl super::AppSettings {
    /// Effective concurrent store download slot limit (`1..=3`, treating `0` as default `2`).
    pub fn clamped_max_concurrent_downloads(&self) -> usize {
        if self.max_concurrent_downloads == 0 {
            DEFAULT_MAX_CONCURRENT_DOWNLOADS as usize
        } else {
            self.max_concurrent_downloads
                .clamp(MIN_CONCURRENT_DOWNLOADS, MAX_CONCURRENT_DOWNLOADS) as usize
        }
    }
}

/// Optional cloud debrid provider for resolving `.torrent` files and `magnet:`
/// links over direct HTTPS (`iroriWebDownloads.debridProvider`). Unknown values
/// written by newer versions deserialize as [`DebridProvider::Off`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DebridProvider {
    #[default]
    Off,
    RealDebrid,
    #[serde(rename = "torbox")]
    TorBox,
    #[serde(rename = "alldebrid")]
    AllDebrid,
}

impl DebridProvider {
    /// All selectable options in UI order (`Off` first).
    pub const ALL: [Self; 4] = [Self::Off, Self::RealDebrid, Self::TorBox, Self::AllDebrid];

    /// All active (non-`Off`) providers in UI order.
    pub const PROVIDERS: [Self; 3] = [Self::RealDebrid, Self::TorBox, Self::AllDebrid];

    /// Stable snake_case identifier used in config JSON and secret map keys.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::RealDebrid => "real_debrid",
            Self::TorBox => "torbox",
            Self::AllDebrid => "alldebrid",
        }
    }

    /// Brand display name (not translated).
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::RealDebrid => "Real-Debrid",
            Self::TorBox => "TorBox",
            Self::AllDebrid => "AllDebrid",
        }
    }

    /// Parse a stored provider id, defaulting to [`Self::Off`].
    pub fn from_id(raw: &str) -> Self {
        match raw.trim() {
            "real_debrid" | "realdebrid" => Self::RealDebrid,
            "torbox" | "tor_box" => Self::TorBox,
            "alldebrid" | "all_debrid" => Self::AllDebrid,
            _ => Self::Off,
        }
    }

    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }
}

impl<'de> Deserialize<'de> for DebridProvider {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_id(&raw))
    }
}

/// Settings for direct HTTP/HTTPS link and opt-in BitTorrent downloads
/// (`iroriWebDownloads`). Irori-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WebDownloadPrefs {
    /// Where downloaded files are saved (`""` resolves to portable `Downloads`,
    /// the OS Downloads folder's `Irori` subfolder, `~/Downloads/Irori`, or
    /// `defaultInstallPath`).
    pub default_folder: String,
    /// Active concurrent web downloads (`1..=5`, default `3`).
    pub max_concurrent: u32,
    /// Extract downloaded archives automatically on completion.
    pub auto_extract: bool,
    /// Move the original archive to Trash after a verified extraction.
    pub delete_archive_after_extract: bool,
    /// Register detected portable games in the library automatically.
    pub auto_add_to_library: bool,
    /// Opt-in BitTorrent support (`.torrent` files and `magnet:` links via local `aria2c`).
    pub bittorrent: bool,
    /// Custom path to the `aria2c` executable (`""` = automatic discovery).
    pub aria2_path: String,
    /// Optional cloud debrid provider for `.torrent` and `magnet:` downloads.
    /// API keys live strictly in `irori-secrets` (`<config>/debrid.json`), never here.
    pub debrid_provider: DebridProvider,
    /// Remove the remote torrent slot on the debrid provider after Irori finishes
    /// downloading the resolved file(s) locally.
    pub debrid_clean_remote: bool,
}

impl Default for WebDownloadPrefs {
    fn default() -> Self {
        Self {
            default_folder: String::new(),
            max_concurrent: DEFAULT_WEB_DOWNLOAD_CONCURRENT,
            auto_extract: true,
            delete_archive_after_extract: false,
            auto_add_to_library: true,
            bittorrent: false,
            aria2_path: String::new(),
            debrid_provider: DebridProvider::Off,
            debrid_clean_remote: true,
        }
    }
}

impl WebDownloadPrefs {
    /// Effective active concurrent web downloads (fixed at 5).
    pub fn clamped_max_concurrent(&self) -> usize {
        DEFAULT_WEB_DOWNLOAD_CONCURRENT as usize
    }

    /// Resolve the effective download folder from this setting and platform defaults.
    pub fn resolved_default_folder(&self, default_install_path: &str) -> std::path::PathBuf {
        resolve_web_download_folder_with(
            &self.default_folder,
            irori_core::paths::portable_root(),
            dirs::download_dir(),
            dirs::home_dir(),
            default_install_path,
        )
    }
}

/// Pure folder resolution helper for [`WebDownloadPrefs::resolved_default_folder`].
pub(crate) fn resolve_web_download_folder_with(
    configured: &str,
    portable_root: Option<std::path::PathBuf>,
    os_downloads: Option<std::path::PathBuf>,
    home_dir: Option<std::path::PathBuf>,
    default_install_path: &str,
) -> std::path::PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return irori_core::paths::expand_home(trimmed);
    }
    if let Some(root) = portable_root {
        return root.join("Downloads");
    }
    if let Some(downloads) = os_downloads {
        return downloads.join("Irori");
    }
    if let Some(home) = home_dir {
        return home.join("Downloads").join("Irori");
    }
    let install = default_install_path.trim();
    if !install.is_empty() {
        return irori_core::paths::expand_home(install);
    }
    irori_core::paths::Paths::get().data.join("downloads")
}
