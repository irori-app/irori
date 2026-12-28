//! What the download queue still has to write on each disk, against the space
//! free there, so the downloads page can say a disk won't hold the queue
//! before the download that fills it starts.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_core::GameId;

use crate::Backend;
use crate::downloads::{DownloadItem, DownloadKind, DownloadState};
use crate::drives::{
    DetectedDrive, extra_drives_for_snapshot, resolve_disk_label, snapshot_system_disks,
};
use crate::web_downloads::{WebDownload, WebDownloadState};

/// One disk the queue downloads to, or an install drive shown when idle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueDisk {
    /// The first folder on this disk (or mount root for an auto-detected drive).
    pub folder: PathBuf,
    /// Formatted disk label (for example `C: System`, `D: Asgard`,
    /// `/ · Reletech P400 EVO 2TB`, `/mnt/Asgard`), when resolved.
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

    /// Concise display label for the UI: the resolved disk name when known,
    /// otherwise the folder path.
    pub fn display_label(&self) -> String {
        self.label
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.folder.display().to_string())
    }
}

/// The folder and the bytes each waiting or running install still downloads.
/// Updates (whose size stores tell only while they run), offline installers
/// and installs of unknown size need nothing that can be told. The running
/// item counts only what is left of it, from `percent_done`.
pub(crate) fn queue_needs(
    active: &[DownloadItem],
    percent_done: impl Fn(&GameId) -> Option<f32>,
) -> Vec<(PathBuf, u64)> {
    active
        .iter()
        .filter_map(|item| {
            let DownloadKind::Install(req) = &item.kind else {
                return None;
            };
            if item.download_size == 0 || req.installer.is_some() || req.path.as_os_str().is_empty()
            {
                return None;
            }
            let left = match item.state {
                DownloadState::Running | DownloadState::Paused => {
                    remaining(item.download_size, percent_done(&item.id))
                }
                _ => item.download_size,
            };
            Some((req.path.clone(), left))
        })
        .collect()
}

/// Bytes still to download of `total`, `percent` of it done.
fn remaining(total: u64, percent: Option<f32>) -> u64 {
    match percent {
        Some(p) if p > 0.0 => {
            let left = f64::from(100.0 - p.clamp(0.0, 100.0)) / 100.0;
            (total as f64 * left).round() as u64
        }
        _ => total,
    }
}

/// Remaining bytes of active web and BitTorrent downloads with a known size.
pub(crate) fn web_queue_needs(active: &[WebDownload]) -> Vec<(PathBuf, u64)> {
    active
        .iter()
        .filter_map(|item| {
            if item.destination.as_os_str().is_empty() || item.bytes_total == 0 {
                return None;
            }
            if !matches!(
                item.state,
                WebDownloadState::Queued
                    | WebDownloadState::FetchingMetadata
                    | WebDownloadState::CloudResolving
                    | WebDownloadState::CloudCaching
                    | WebDownloadState::Running
                    | WebDownloadState::Paused
            ) {
                return None;
            }
            let left = item.remaining_bytes();
            (left > 0).then(|| (item.destination.clone(), left))
        })
        .collect()
}

/// Add the needs up per disk, in the order the queue reaches each disk.
/// `disk_of` names the disk a folder is on (two folders on one disk share a
/// name) and its `(free, total)` bytes; a folder whose disk can't be told is a
/// disk of its own with its space unknown.
pub(crate) fn per_disk(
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

/// The disk holding `path` (its nearest existing folder) and its `(free, total)` bytes.
fn this_disk(path: &Path) -> Option<(String, Option<u64>, Option<u64>)> {
    let existing = path.ancestors().find(|p| p.is_dir())?;
    let free = fs4::available_space(existing).ok();
    let total = fs4::total_space(existing).ok();
    Some((disk_key(existing)?, free, total))
}

/// What tells disks apart: the device on Unix, the drive or share elsewhere.
#[cfg(unix)]
fn disk_key(existing: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(existing)
        .ok()
        .map(|m| m.dev().to_string())
}

#[cfg(not(unix))]
fn disk_key(existing: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    match existing.components().next()? {
        Component::Prefix(prefix) => Some(match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                format!("{}:", (drive as char).to_ascii_uppercase())
            }
            _ => prefix.as_os_str().to_string_lossy().to_ascii_uppercase(),
        }),
        _ => Some(existing.display().to_string()),
    }
}

/// Combine configured install disks with auto-detected extra writable drives,
/// preserving configured disks first and skipping any extra drive whose
/// underlying disk key is already present.
pub(crate) fn merge_install_disks(
    mut configured: Vec<QueueDisk>,
    extras: Vec<DetectedDrive>,
    key_of: impl Fn(&Path) -> Option<String>,
) -> Vec<QueueDisk> {
    let mut seen_keys: HashSet<String> = configured
        .iter()
        .filter_map(|d| key_of(&d.folder))
        .collect();
    for drive in extras {
        if let Some(key) = key_of(&drive.mount)
            && !seen_keys.insert(key)
        {
            continue;
        }
        configured.push(QueueDisk {
            folder: drive.mount,
            label: Some(drive.disk_label),
            needed: 0,
            free: Some(drive.free),
            total: Some(drive.total),
        });
    }
    configured
}

impl Backend {
    /// Available and total bytes on the disk holding `path` (or its nearest
    /// existing ancestor). Reads the disk, so call it off the UI thread.
    pub fn space_at(&self, path: &Path) -> Option<(u64, u64)> {
        let existing = path.ancestors().find(|p| p.is_dir())?;
        let free = fs4::available_space(existing).ok()?;
        let total = fs4::total_space(existing).ok().unwrap_or(0);
        Some((free, total))
    }

    /// What the queue still downloads to each disk, against the space free
    /// there. Reads the disks, so call it off the UI thread, and only when
    /// the queue changes.
    pub fn download_disks(&self) -> Vec<QueueDisk> {
        let active = self.downloads().active;
        let mut needs = queue_needs(&active, |id| {
            self.statuses
                .get(id)
                .and_then(|s| s.progress)
                .or_else(|| active.iter().find(|i| &i.id == id).and_then(|i| i.progress))
                .and_then(|p| p.percent)
        });
        needs.extend(web_queue_needs(&self.web_downloads().active));
        if needs.is_empty() {
            return Vec::new();
        }
        let system_disks = snapshot_system_disks();
        let mut disks = per_disk(needs, this_disk);
        for disk in &mut disks {
            disk.label = resolve_disk_label(&disk.folder, &system_disks);
        }
        disks
    }

    /// Free and total space for configured game install folders plus
    /// auto-detected main writable drives, grouped per physical disk. Reads the
    /// disks, so call it off the UI thread.
    pub fn install_disks(&self) -> Vec<QueueDisk> {
        let configured_paths: Vec<PathBuf> = self
            .settings
            .app()
            .library_folders()
            .into_iter()
            .filter(|f| !f.path.trim().is_empty())
            .map(|f| irori_core::paths::expand_home(&f.path))
            .collect();
        let system_disks = snapshot_system_disks();
        let folders: Vec<(PathBuf, u64)> =
            configured_paths.iter().cloned().map(|p| (p, 0)).collect();
        let mut configured: Vec<QueueDisk> = per_disk(folders, this_disk)
            .into_iter()
            .filter(|d| d.free.is_some())
            .collect();
        for disk in &mut configured {
            disk.label = resolve_disk_label(&disk.folder, &system_disks);
        }
        let extras = extra_drives_for_snapshot(&system_disks, &configured_paths);
        merge_install_disks(configured, extras, |path| {
            path.ancestors().find(|p| p.is_dir()).and_then(disk_key)
        })
    }
}

#[cfg(test)]
#[path = "download_space_tests.rs"]
mod tests;
