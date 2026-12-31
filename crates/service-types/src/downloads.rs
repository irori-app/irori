//! Pure download queue DTOs and pure disk-space reservation math shared
//! between backend services and UI models.

use std::path::{Path, PathBuf};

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
    /// Individually paused by the user (other concurrent slots keep running).
    #[serde(default)]
    pub user_paused: bool,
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

/// Pure read-only view of the store download queue items shared between
/// backend services and UI models.
#[derive(Debug, Clone, Default)]
pub struct DownloadQueueView {
    /// Active queue items in order (running, paused, or queued).
    pub active: Vec<DownloadItem>,
    /// Most recent finished items first.
    pub finished: Vec<DownloadItem>,
    /// Whether the whole store download queue is paused.
    pub paused: bool,
}

impl DownloadQueueView {
    /// Primary active download: the first running item, else the first paused item.
    pub fn current(&self) -> Option<&DownloadItem> {
        self.active
            .iter()
            .find(|i| i.state == DownloadState::Running)
            .or_else(|| {
                self.active
                    .iter()
                    .find(|i| i.state == DownloadState::Paused)
            })
    }

    /// Every currently running store download in queue order.
    pub fn running(&self) -> impl Iterator<Item = &DownloadItem> {
        self.active
            .iter()
            .filter(|i| i.state == DownloadState::Running)
    }

    /// Number of currently running store downloads.
    pub fn running_count(&self) -> usize {
        self.running().count()
    }

    /// True when the queue has active items and every one of them is paused
    /// (either via global pause or individual user pause).
    pub fn is_all_paused(&self) -> bool {
        !self.active.is_empty()
            && (self.paused || self.active.iter().all(|i| i.state == DownloadState::Paused))
    }

    /// Where a waiting item stands in line, from 1: its place among non-running
    /// items. Running downloads and games not in the queue have none.
    pub fn queue_place(&self, id: &GameId) -> Option<usize> {
        let mut place = 0usize;
        for item in &self.active {
            if item.state == DownloadState::Running {
                continue;
            }
            place += 1;
            if &item.id == id {
                return Some(place);
            }
        }
        None
    }
}

/// One disk the download queue writes to, or an install drive shown when idle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueDisk {
    /// The first folder on this disk (or mount root for an auto-detected drive).
    pub folder: PathBuf,
    /// Formatted disk label when resolved.
    pub label: Option<String>,
    /// Bytes the queue still downloads there.
    pub needed: u64,
    /// Bytes free there, when they could be read.
    pub free: Option<u64>,
    /// Total disk capacity in bytes, when it could be read.
    pub total: Option<u64>,
}

impl QueueDisk {
    /// The disk holds less than the queue still downloads to it.
    pub fn is_short(&self) -> bool {
        self.free.is_some_and(|free| free < self.needed)
    }

    /// Concise display label for the UI: resolved disk name when known, else folder path.
    pub fn display_label(&self) -> String {
        self.label
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.folder.display().to_string())
    }
}

/// Low-space error reported during concurrent start-time admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceShortfall {
    pub disk_label: String,
    pub needed: u64,
    pub free: u64,
}

fn remaining_from_percent(total: u64, percent: Option<f32>) -> u64 {
    match percent {
        Some(p) if p > 0.0 => {
            let left = f64::from(100.0 - p.clamp(0.0, 100.0)) / 100.0;
            (total as f64 * left).round() as u64
        }
        _ => total,
    }
}

/// Remaining bytes to write for a store download item given its latest progress.
pub fn remaining_bytes(item: &DownloadItem, progress: Option<InstallProgress>) -> u64 {
    match item.state {
        DownloadState::Running | DownloadState::Paused => {
            if let Some(p) = progress {
                if let Some(total) = p.bytes_total.filter(|&t| t > 0) {
                    return total.saturating_sub(p.bytes_done.unwrap_or(0));
                }
                if let Some(done) = p.bytes_done.filter(|&d| d > 0)
                    && item.download_size > 0
                {
                    return item.download_size.saturating_sub(done);
                }
                return remaining_from_percent(item.download_size, p.percent);
            }
            item.download_size
        }
        _ => item.download_size,
    }
}

/// Sum remaining bytes of all already-admitted running downloads targeting the
/// same physical disk/mount as `target_path`.
pub fn reserved_bytes_on_disk(
    target_path: &Path,
    admitted_store: &[(PathBuf, u64)],
    web_needs: &[(PathBuf, u64)],
    key_of: impl Fn(&Path) -> Option<String>,
) -> u64 {
    let Some(target_key) = key_of(target_path) else {
        return 0;
    };
    admitted_store
        .iter()
        .chain(web_needs)
        .filter(|(p, _)| key_of(p).as_deref() == Some(target_key.as_str()))
        .fold(0u64, |acc, (_, b)| acc.saturating_add(*b))
}

/// Check whether `target_path` has enough free space for `item_needed` after
/// subtracting remaining bytes reserved by already-admitted running downloads
/// on the same physical disk.
pub fn check_start_space(
    target_path: &Path,
    item_needed: u64,
    admitted_store: &[(PathBuf, u64)],
    web_needs: &[(PathBuf, u64)],
    disk_of: impl Fn(&Path) -> Option<(String, Option<u64>, Option<u64>)>,
) -> Result<(), SpaceShortfall> {
    if item_needed == 0 || target_path.as_os_str().is_empty() {
        return Ok(());
    }
    let Some((target_key, Some(free), _)) = disk_of(target_path) else {
        return Ok(());
    };
    let reserved = admitted_store
        .iter()
        .chain(web_needs)
        .filter(|(p, _)| disk_of(p).map(|(k, _, _)| k).as_deref() == Some(target_key.as_str()))
        .fold(0u64, |acc, (_, b)| acc.saturating_add(*b));
    if free.saturating_sub(reserved) < item_needed {
        return Err(SpaceShortfall {
            disk_label: target_path.display().to_string(),
            needed: item_needed.saturating_add(reserved),
            free,
        });
    }
    Ok(())
}

/// Folder and remaining bytes for each active store download with a known size.
pub fn queue_needs(
    active: &[DownloadItem],
    progress_of: impl Fn(&GameId) -> Option<InstallProgress>,
    update_path_of: impl Fn(&GameId) -> Option<PathBuf>,
) -> Vec<(PathBuf, u64)> {
    active
        .iter()
        .filter_map(|item| {
            let progress = progress_of(&item.id).or(item.progress);
            match &item.kind {
                DownloadKind::Install(req) => {
                    if item.download_size == 0
                        || req.installer.is_some()
                        || req.path.as_os_str().is_empty()
                    {
                        return None;
                    }
                    Some((req.path.clone(), remaining_bytes(item, progress)))
                }
                DownloadKind::Update(_) => {
                    let left = progress
                        .and_then(|p| {
                            p.bytes_total
                                .filter(|&t| t > 0)
                                .map(|t| t.saturating_sub(p.bytes_done.unwrap_or(0)))
                        })
                        .filter(|&b| b > 0)?;
                    Some((update_path_of(&item.id)?, left))
                }
            }
        })
        .collect()
}

/// Sum download byte needs per physical disk, preserving queue encounter order.
pub fn per_disk(
    needs: Vec<(PathBuf, u64)>,
    disk_of: impl Fn(&Path) -> Option<(String, Option<u64>, Option<u64>)>,
) -> Vec<QueueDisk> {
    let mut disks: Vec<(String, QueueDisk)> = Vec::new();
    for (folder, bytes) in needs {
        let (key, free, total) =
            disk_of(&folder).unwrap_or_else(|| (folder.display().to_string(), None, None));
        match disks.iter_mut().find(|(k, _)| *k == key) {
            Some((_, disk)) => disk.needed = disk.needed.saturating_add(bytes),
            None => disks.push((
                key,
                QueueDisk {
                    folder,
                    label: None,
                    needed: bytes,
                    free,
                    total,
                },
            )),
        }
    }
    disks.into_iter().map(|(_, disk)| disk).collect()
}

/// Snapshot of progress retained while a download is paused (totals only).
pub fn paused_snapshot(progress: InstallProgress) -> InstallProgress {
    InstallProgress {
        percent: progress.percent,
        bytes_done: progress.bytes_done,
        bytes_total: progress.bytes_total,
        ..Default::default()
    }
}

/// Split a total download speed cap (`0` = unlimited) across the native `depot`
/// engine and `aria2c` so their combined throughput stays within `1x` cap.
pub fn split_bandwidth_budget(
    total_cap: u64,
    depot_active: bool,
    aria2_active: bool,
) -> (u64, u64) {
    if total_cap == 0 {
        return (0, 0);
    }
    if depot_active && aria2_active {
        let depot = (total_cap / 2).max(1);
        let aria2 = total_cap.saturating_sub(depot).max(1);
        (depot, aria2)
    } else {
        (total_cap, total_cap)
    }
}

/// Whether a failed download-queue operation had already moved past
/// downloading into installing/extracting/running an installer.
pub fn is_install_phase_failure(kind: &DownloadKind, last_step: Option<&str>) -> bool {
    if !matches!(kind, DownloadKind::Install(_)) {
        return false;
    }
    let Some(step) = last_step.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = step.to_ascii_lowercase();
    !lower.starts_with("download")
        && !lower.starts_with("fetch")
        && !lower.starts_with("checking")
        && !lower.starts_with("verif")
        && !lower.starts_with("prepar")
}
