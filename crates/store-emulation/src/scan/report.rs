//! Per-folder scan diagnostics: resolved system, override state, and counts of
//! unrecognized game-like files grouped by reason.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Why a game-like file could not be assigned to any console during a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnrecognizedReason {
    /// Neither the folder nor any parent folder matched a console name, and
    /// the file's extension/contents did not uniquely identify one.
    NoFolderSystem,
    /// The file uses a shared or opaque format whose contents could not be
    /// matched to a specific console (or was rejected by the folder's console).
    AmbiguousSystem,
}

/// Summary of what the scanner resolved for one folder (either a configured
/// ROM root or a subfolder that has unrecognized files or an active override).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderScanSummary {
    pub path: PathBuf,
    /// The configured ROM root this folder belongs to.
    pub root: PathBuf,
    /// Effective system id resolved for this folder (from override or folder name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_system: Option<String>,
    /// Whether `resolved_system` came from a user override (`iroriRomFolderSystems`).
    #[serde(default)]
    pub overridden: bool,
    /// Recognized games discovered directly in this folder (or across the
    /// entire root when `path == root`).
    #[serde(default)]
    pub games: usize,
    #[serde(default)]
    pub unrecognized_no_folder_system: usize,
    #[serde(default)]
    pub unrecognized_ambiguous: usize,
}

impl FolderScanSummary {
    /// Total unrecognized game-like files in this folder.
    pub fn unrecognized(&self) -> usize {
        self.unrecognized_no_folder_system + self.unrecognized_ambiguous
    }

    pub(super) fn record_unrecognized(&mut self, reason: UnrecognizedReason) {
        match reason {
            UnrecognizedReason::NoFolderSystem => self.unrecognized_no_folder_system += 1,
            UnrecognizedReason::AmbiguousSystem => self.unrecognized_ambiguous += 1,
        }
    }
}
