//! Pure download queue DTOs shared between backend services and UI models.

use irori_core::{GameId, InstallProgress, InstallRequest, UpdateRequest};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DownloadKind {
    Install(InstallRequest),
    Update(UpdateRequest),
}

impl DownloadKind {
    pub fn label(&self) -> &'static str {
        match self {
            DownloadKind::Install(_) => "Install",
            DownloadKind::Update(_) => "Update",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadItem {
    pub id: GameId,
    pub title: String,
    pub kind: DownloadKind,
    pub state: DownloadState,
    /// Unix seconds.
    pub added_at: u64,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    /// Expected download size in bytes (0 = unknown).
    pub download_size: u64,
    pub error: Option<String>,
    #[serde(skip)]
    pub progress: Option<InstallProgress>,
}
