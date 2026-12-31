//! Self-hosted RomM library source integrated into [`crate::EmulationStore`].
//!
//! RomM entries are opt-in (`iroriRomm`), zero-startup-network, and never
//! polled in the background: `EmulationStore::init()` only loads cached state
//! and sealed credentials from disk, and `EmulationStore::refresh()` only
//! rescans local ROM folders. Catalog refreshes happen exclusively via
//! [`crate::EmulationStore::sync_romm`].

pub(crate) mod fs;
pub mod install;
pub mod mapping;
pub mod save_io;
pub mod save_state;
pub mod save_sync;
pub mod state;
pub mod sync;

#[cfg(test)]
mod excluded_tests;
#[cfg(test)]
mod folder_rom_tests;
#[cfg(test)]
mod platform_options_tests;
#[cfg(test)]
mod save_sync_edge_tests;
#[cfg(test)]
mod save_sync_tests;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use irori_core::ExtraInfo;
use serde::{Deserialize, Serialize};

pub use mapping::map_platform;
pub use state::{
    RommConnectInput, RommExcludedGame, RommPlatformConfig, RommState, RommStatusSnapshot,
    RommSyncReport,
};

/// Prefix of `GameInfo::app_name` for every RomM catalog entry.
pub const ROMM_APP_PREFIX: &str = "romm:";

/// Build the canonical `app_name` for a RomM entry (`romm:{rom_id}`).
pub fn app_name_for(rom_id: u64) -> String {
    format!("{ROMM_APP_PREFIX}{rom_id}")
}

/// Whether `app_name` identifies a RomM catalog entry.
pub fn is_romm_app_name(app_name: &str) -> bool {
    app_name.starts_with(ROMM_APP_PREFIX)
}

/// RomM-specific metadata persisted alongside a [`crate::RomEntry`] in
/// `<config_dir>/romm.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RommMeta {
    pub rom_id: u64,
    pub platform_id: u64,
    #[serde(default)]
    pub platform_slug: String,
    #[serde(default)]
    pub platform_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_file_id: Option<u64>,
    #[serde(default)]
    pub fs_name: String,
    #[serde(default)]
    pub fs_extension: String,
    #[serde(default)]
    pub remote_size_bytes: u64,
    #[serde(default)]
    pub multi: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_cover: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default)]
    pub installed: bool,
    /// Exact files created by Irori during `Install`.
    #[serde(default)]
    pub installed_files: Vec<PathBuf>,
    /// Dedicated folder owned exclusively by a multi-file ROM, if created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_dir: Option<PathBuf>,
    /// RetroAchievements game ID advertised by RomM (`Rom::ra_id`), usable even
    /// before the ROM is downloaded locally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ra_id: Option<u64>,
    /// MD5 hash advertised by RomM (`Rom::md5_hash`), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5_hash: Option<String>,
}

/// Store-page metadata for a RomM catalog entry.
pub(crate) fn extra_info(romm: &RommMeta) -> ExtraInfo {
    ExtraInfo {
        description: romm.summary.clone(),
        release_date: romm.release_date.clone(),
        genres: romm.genres.clone(),
        developers: romm.developer.clone().into_iter().collect(),
        details_from: Some("RomM".to_string()),
        ..Default::default()
    }
}

/// Format a local filesystem path as a `file://` URL for `irori-ui::art`.
pub(crate) fn local_cover_url(romm: &RommMeta) -> Option<String> {
    romm.local_cover
        .as_deref()
        .map(crate::exo::media::path_to_file_url)
}

/// In-memory index of files and folders currently owned by installed RomM
/// entries, used in `publish()` to suppress duplicate local scanner cards
/// without performing filesystem I/O.
#[derive(Default)]
pub(crate) struct OwnedPathIndex {
    files: HashSet<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl OwnedPathIndex {
    pub(crate) fn from_entries(romm_entries: &[crate::RomEntry]) -> Self {
        let mut idx = Self::default();
        for entry in romm_entries {
            let Some(meta) = entry.romm.as_ref() else {
                continue;
            };
            if !meta.installed {
                continue;
            }
            if !entry.path.as_os_str().is_empty() {
                idx.files.insert(normalize_path_lexical(&entry.path));
            }
            for disc in &entry.discs {
                if !disc.as_os_str().is_empty() {
                    idx.files.insert(normalize_path_lexical(disc));
                }
            }
            for file in &meta.installed_files {
                if !file.as_os_str().is_empty() {
                    idx.files.insert(normalize_path_lexical(file));
                }
            }
            if let Some(dir) = meta.owned_dir.as_deref()
                && !dir.as_os_str().is_empty()
            {
                idx.dirs.push(normalize_path_lexical(dir));
            }
        }
        idx
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.dirs.is_empty()
    }

    /// Whether `local` refers to a file or disc already managed by an installed
    /// RomM entry.
    pub(crate) fn shadows_local(&self, local: &crate::RomEntry) -> bool {
        if self.is_empty() {
            return false;
        }
        if self.matches_path(&local.path) {
            return true;
        }
        local.discs.iter().any(|disc| self.matches_path(disc))
    }

    fn matches_path(&self, path: &Path) -> bool {
        if path.as_os_str().is_empty() {
            return false;
        }
        let norm = normalize_path_lexical(path);
        if self.files.contains(&norm) {
            return true;
        }
        self.dirs.iter().any(|dir| path_starts_with(&norm, dir))
    }
}

/// Lexical path normalization without filesystem syscalls: drops `.` segments
/// and normalizes case on Windows so path matching stays pure in memory.
pub(crate) fn normalize_path_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if cfg!(windows) {
        let lower = out
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_lowercase();
        PathBuf::from(lower)
    } else {
        out
    }
}

fn path_starts_with(path: &Path, dir: &Path) -> bool {
    path == dir || path.starts_with(dir)
}
