//! Bring-your-own local DLSS / NGX DLL management: strict PE validation,
//! content-addressed local library, bounded installed-game scanner, and
//! journaled swap / backup / toggle / atomic restore.
//!
//! Irori never downloads or redistributes proprietary NVIDIA binaries. Users
//! import their own local `nvngx_*.dll` files once or reuse DLLs already
//! installed in games on their machine, then swap, toggle, or restore per game
//! with automatic original-file backups.

pub mod library;
pub mod scan;
pub mod swap;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard::relative_entry_path;
use serde::{Deserialize, Serialize};

use crate::ReshadeError;
use crate::journal;
use crate::pe::{self, Machine};

/// Maximum accepted size for a single local DLSS / NGX DLL (256 MiB).
/// DLSS 4/5 transformer and neural rendering models can exceed 100 MiB, so
/// DLLs are always hashed and copied streaming without loading into RAM.
pub const MAX_DLSS_DLL_BYTES: u64 = 256 << 20;

/// Record of an original game file backed up into `<data>/reshade/dlss/backups`
/// before Irori swapped a user-imported DLL into its place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    /// Path relative to [`crate::journal::Manifest::dir`].
    pub path: PathBuf,
    /// Lowercase hex SHA-256 of the original game file.
    pub orig_sha256: String,
    /// Byte size of the original game file.
    pub orig_size: u64,
    /// Optional PE `VS_FIXEDFILEINFO` version of the original game file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orig_version: Option<String>,
}

/// Recognized NVIDIA NGX DLL families plus forward-compatible `Custom` modules.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NgxDllKind {
    /// `nvngx_dlss.dll` (Super Resolution: DLSS 2, 3, 4, 5+).
    Dlss,
    /// `nvngx_dlssg.dll` (Frame Generation).
    DlssG,
    /// `nvngx_dlssd.dll` (Ray Reconstruction).
    DlssD,
    /// `nvngx_dlssnr.dll` (DLSS 5 Neural Rendering).
    DlssNr,
    /// Any other `nvngx_*.dll` filename for future NGX modules.
    Custom(String),
}

impl NgxDllKind {
    /// Canonical lowercase file name for this NGX DLL kind.
    pub fn file_name(&self) -> &str {
        match self {
            NgxDllKind::Dlss => "nvngx_dlss.dll",
            NgxDllKind::DlssG => "nvngx_dlssg.dll",
            NgxDllKind::DlssD => "nvngx_dlssd.dll",
            NgxDllKind::DlssNr => "nvngx_dlssnr.dll",
            NgxDllKind::Custom(name) => name.as_str(),
        }
    }

    /// Concise brand/technical label (never translated).
    pub fn short_label(&self) -> &str {
        match self {
            NgxDllKind::Dlss => "DLSS",
            NgxDllKind::DlssG => "DLSS-G",
            NgxDllKind::DlssD => "DLSS-D",
            NgxDllKind::DlssNr => "DLSS 5 NR",
            NgxDllKind::Custom(name) => name.as_str(),
        }
    }

    /// Sort priority so primary DLSS modules list in a predictable order.
    pub fn sort_rank(&self) -> u8 {
        match self {
            NgxDllKind::Dlss => 0,
            NgxDllKind::DlssG => 1,
            NgxDllKind::DlssD => 2,
            NgxDllKind::DlssNr => 3,
            NgxDllKind::Custom(_) => 4,
        }
    }
}

/// Validated metadata of a single local `nvngx_*.dll` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InspectedNgxDll {
    pub kind: NgxDllKind,
    pub file_name: String,
    pub version: Option<String>,
    pub sha256: String,
    pub size: u64,
}

/// One entry stored in Irori's content-addressed local DLSS / NGX library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlssLibraryEntry {
    /// Lowercase hex SHA-256 digest (also used as the blob file stem).
    pub id: String,
    pub kind: NgxDllKind,
    pub file_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub size: u64,
    pub imported_at_unix: u64,
    /// Human-readable origin (for example `"Local file"` or a scanned game title).
    #[serde(default)]
    pub source_label: String,
}

/// Persisted index at `<data>/reshade/dlss/library.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlssLibraryIndex {
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<DlssLibraryEntry>,
}

impl Default for DlssLibraryIndex {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

/// One `nvngx_*.dll` discovered inside an installed game folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredNgxFile {
    pub path: PathBuf,
    pub rel_path: PathBuf,
    pub kind: NgxDllKind,
    pub file_name: String,
    pub version: Option<String>,
    pub sha256: String,
    pub size: u64,
}

/// Per-game NGX slot detected on disk or tracked in the game's DLSS manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameNgxSlot {
    /// Relative path inside the game's root folder (e.g. `bin/x64/nvngx_dlss.dll`).
    pub rel_path: PathBuf,
    pub kind: NgxDllKind,
    pub file_name: String,
    /// Version of the game's original DLL (from disk or backup record).
    pub original_version: Option<String>,
    /// SHA-256 of the game's original DLL (if the game ships it).
    pub original_sha256: Option<String>,
    /// Library SHA-256 currently assigned by Irori's manifest, if swapped/added.
    pub active_library_id: Option<String>,
    /// True when Irori added this DLL without replacing an original game file.
    pub added_only: bool,
    /// True when the manifest has this slot enabled.
    pub enabled: bool,
}

/// Target slot + chosen library entry SHA-256 for [`swap::swap_in_game`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlssSlotSelection {
    /// Relative path inside the game's install root.
    pub rel_path: PathBuf,
    /// SHA-256 ID of the imported entry in [`DlssLibraryIndex`].
    pub library_id: String,
}

/// Validate a plain filename as an NVIDIA NGX DLL (`nvngx_*.dll`) and classify
/// its [`NgxDllKind`]. Rejects path separators, traversal segments, and
/// unexpected characters.
pub fn classify_ngx_dll_name(name: &str) -> Option<(NgxDllKind, String)> {
    if name.contains('/') || name.contains('\\') {
        return None;
    }
    if relative_entry_path(Path::new(name)).as_deref() != Some(Path::new(name)) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_prefix("nvngx_")?.strip_suffix(".dll")?;
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let kind = match lower.as_str() {
        "nvngx_dlss.dll" => NgxDllKind::Dlss,
        "nvngx_dlssg.dll" => NgxDllKind::DlssG,
        "nvngx_dlssd.dll" => NgxDllKind::DlssD,
        "nvngx_dlssnr.dll" => NgxDllKind::DlssNr,
        _ => NgxDllKind::Custom(lower.clone()),
    };
    Some((kind, lower))
}

/// Strictly validate `path` as a 64-bit Windows PE DLL matching `nvngx_*.dll`,
/// reading its PE `VS_FIXEDFILEINFO` version and streaming SHA-256 without
/// loading the DLL into RAM. Blocking.
pub(crate) fn inspect_ngx_dll(path: &Path) -> Result<InspectedNgxDll> {
    let raw_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(ReshadeError::NotNgxDll)?;
    let (kind, file_name) = classify_ngx_dll_name(raw_name).ok_or(ReshadeError::NotNgxDll)?;
    let meta =
        std::fs::metadata(path).with_context(|| format!("Could not open {}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_DLSS_DLL_BYTES {
        bail!(ReshadeError::NotNgxDll);
    }
    let info = pe::read_file(path).map_err(|_| ReshadeError::NotNgxDll)?;
    if !info.is_dll {
        bail!(ReshadeError::NotNgxDll);
    }
    if info.machine != Machine::X64 {
        bail!(ReshadeError::NgxArch);
    }
    let version = pe::read_file_version(path).map(|v| v.to_string());
    let (sha256, size) = journal::sha256_file_with_size(path)?;
    Ok(InspectedNgxDll {
        kind,
        file_name,
        version,
        sha256,
        size,
    })
}

#[cfg(test)]
#[path = "dlss_tests.rs"]
mod tests;
