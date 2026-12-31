//! What the download queue still has to write on each disk, against the space
//! free there, so the downloads page can say a disk won't hold the queue
//! before the download that fills it starts.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[cfg(test)]
use irori_core::{GameId, InstallProgress};
pub use irori_services_userdata::service_types::downloads::QueueDisk;
#[cfg(test)]
use irori_services_userdata::service_types::downloads::reserved_bytes_on_disk;
pub(crate) use irori_services_userdata::service_types::downloads::{
    SpaceShortfall, check_start_space, per_disk, queue_needs, remaining_bytes,
};

use crate::Backend;
#[cfg(test)]
use crate::downloads::{DownloadItem, DownloadKind, DownloadState};
use crate::drives::{
    DetectedDrive, extra_drives_for_snapshot, resolve_disk_label, snapshot_system_disks,
};
use crate::web_downloads::{WebDownload, WebDownloadState};

/// Remaining bytes of active running web/BitTorrent downloads for start-time admission.
pub(crate) fn web_running_needs(active: &[WebDownload]) -> Vec<(PathBuf, u64)> {
    active
        .iter()
        .filter_map(|item| {
            if item.destination.as_os_str().is_empty()
                || item.bytes_total == 0
                || !item.state.is_network_active()
            {
                return None;
            }
            let left = item.remaining_bytes();
            (left > 0).then(|| (item.destination.clone(), left))
        })
        .collect()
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

/// The disk holding `path` (its nearest existing folder) and its `(free, total)` bytes.
pub(crate) fn this_disk(path: &Path) -> Option<(String, Option<u64>, Option<u64>)> {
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
        let active = self.downloads().active.clone();
        let mut needs = queue_needs(
            &active,
            |id| self.statuses.get(id).and_then(|s| s.progress),
            |id| self.game(id).and_then(|g| g.install_path()),
        );
        needs.extend(web_queue_needs(&self.web.web_downloads().active));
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
mod tests {
    use super::*;
    use irori_core::{InstallRequest, Runner, UpdateRequest};

    fn install(app: &str, path: &str, size: u64, state: DownloadState) -> DownloadItem {
        DownloadItem {
            id: GameId::new(Runner::Gog, app),
            title: app.into(),
            kind: DownloadKind::Install(InstallRequest {
                path: PathBuf::from(path),
                ..Default::default()
            }),
            state,
            user_paused: false,
            added_at: 0,
            started_at: None,
            finished_at: None,
            download_size: size,
            error: None,
            progress: None,
        }
    }

    #[test]
    fn needs_count_what_is_left_of_known_installs() {
        let mut update = install("u", "/games", 0, DownloadState::Queued);
        update.kind = DownloadKind::Update(UpdateRequest::default());
        let mut offline = install("o", "/games", 500, DownloadState::Queued);
        if let DownloadKind::Install(req) = &mut offline.kind {
            req.installer = Some(PathBuf::from("/setup.exe"));
        }
        let active = vec![
            install("a", "/games", 1000, DownloadState::Running),
            install("b", "/other", 300, DownloadState::Queued),
            install("c", "/games", 0, DownloadState::Queued),
            update,
            offline,
        ];
        let needs = queue_needs(
            &active,
            |id| {
                (id.app_name.as_ref() == "a").then_some(InstallProgress {
                    percent: Some(25.0),
                    ..Default::default()
                })
            },
            |_| None,
        );
        assert_eq!(
            needs,
            vec![
                (PathBuf::from("/games"), 750),
                (PathBuf::from("/other"), 300),
            ]
        );
    }

    #[test]
    fn adds_up_per_disk_and_flags_short_ones() {
        let needs = vec![
            (PathBuf::from("/mnt/big/a"), 100),
            (PathBuf::from("/home/me/games"), 50),
            (PathBuf::from("/mnt/big/b"), 200),
            (PathBuf::from("/unknown"), 10),
        ];
        let disks = per_disk(needs, |p| {
            if p.starts_with("/mnt/big") {
                Some(("big".into(), Some(250), Some(1_000)))
            } else if p.starts_with("/home") {
                Some(("home".into(), Some(1_000), Some(2_000)))
            } else {
                None
            }
        });
        assert_eq!(disks.len(), 3);
        assert_eq!(disks[0].folder, PathBuf::from("/mnt/big/a"));
        assert_eq!(disks[0].needed, 300);
        assert_eq!(disks[0].total, Some(1_000));
        assert!(disks[0].is_short(), "300 needed, 250 free");
        assert!(!disks[1].is_short());
        assert_eq!(disks[2].free, None);
        assert_eq!(disks[2].total, None);
        assert!(!disks[2].is_short(), "unknown free space is never short");
    }

    #[test]
    fn reads_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (key, free, total) = this_disk(&dir.path().join("not/yet/made")).unwrap();
        assert!(!key.is_empty());
        assert!(free.is_some());
        assert!(total.is_some());
    }

    #[cfg(not(unix))]
    #[test]
    fn disk_key_deduplicates_verbatim_and_plain_drive_paths() {
        assert_eq!(
            disk_key(Path::new(r"c:\Games")),
            disk_key(Path::new(r"\\?\C:\Library"))
        );
        assert_ne!(
            disk_key(Path::new(r"C:\Games")),
            disk_key(Path::new(r"D:\Games"))
        );
    }

    #[test]
    fn merges_configured_and_extra_drives_without_duplicate_keys() {
        let configured = vec![QueueDisk {
            folder: PathBuf::from("/home/edward/Games/Heroic"),
            label: Some("/ · Reletech P400 EVO 2TB".into()),
            needed: 0,
            free: Some(1_300),
            total: Some(1_900),
        }];
        let extras = vec![
            DetectedDrive {
                label: "/mnt/alias".into(),
                disk_label: "/mnt/alias".into(),
                suggested_base: "/mnt/alias/Games/Irori".into(),
                total: 1_900,
                free: 1_300,
                mount: PathBuf::from("/mnt/alias"),
            },
            DetectedDrive {
                label: "/mnt/Asgard".into(),
                disk_label: "/mnt/Asgard".into(),
                suggested_base: "/mnt/Asgard/Games/Irori".into(),
                total: 938,
                free: 177,
                mount: PathBuf::from("/mnt/Asgard"),
            },
        ];
        let merged = merge_install_disks(configured, extras, |p| {
            if p.starts_with("/home") || p.starts_with("/mnt/alias") {
                Some("dev0".into())
            } else {
                Some("dev1".into())
            }
        });
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].display_label(), "/ · Reletech P400 EVO 2TB");
        assert_eq!(merged[1].display_label(), "/mnt/Asgard");
        assert_eq!(merged[1].folder, PathBuf::from("/mnt/Asgard"));
        assert_eq!(merged[1].free, Some(177));
        assert_eq!(merged[1].total, Some(938));
    }

    #[test]
    fn display_label_falls_back_to_folder_when_label_missing() {
        let disk = QueueDisk {
            folder: PathBuf::from("/games"),
            label: None,
            needed: 0,
            free: Some(10),
            total: Some(20),
        };
        assert_eq!(disk.display_label(), "/games");
    }

    #[test]
    fn concurrent_running_needs_and_start_space_reservation() {
        let gib = 1024u64 * 1024 * 1024;
        let active = vec![
            install("a", "/mnt/vol1/a", 80 * gib, DownloadState::Running),
            install("b", "/mnt/vol1/b", 40 * gib, DownloadState::Running),
            install("c", "/mnt/vol1/c", 20 * gib, DownloadState::Queued),
        ];
        let needs = queue_needs(
            &active,
            |id| match id.app_name.as_ref() {
                "a" => Some(InstallProgress {
                    bytes_done: Some(10 * gib),
                    bytes_total: Some(80 * gib),
                    ..Default::default()
                }),
                "b" => Some(InstallProgress {
                    percent: Some(50.0),
                    ..Default::default()
                }),
                _ => None,
            },
            |_| None,
        );
        assert_eq!(
            needs,
            vec![
                (PathBuf::from("/mnt/vol1/a"), 70 * gib),
                (PathBuf::from("/mnt/vol1/b"), 20 * gib),
                (PathBuf::from("/mnt/vol1/c"), 20 * gib),
            ]
        );

        let disk_of = |p: &Path| {
            if p.starts_with("/mnt/vol1") {
                Some(("dev0".to_string(), Some(100 * gib), Some(500 * gib)))
            } else if p.starts_with("/mnt/vol2") {
                Some(("dev1".to_string(), Some(100 * gib), Some(500 * gib)))
            } else {
                None
            }
        };
        let admitted = vec![(PathBuf::from("/mnt/vol1/a"), 70 * gib)];
        assert_eq!(
            reserved_bytes_on_disk(Path::new("/mnt/vol1/b"), &admitted, &[], |p| {
                disk_of(p).map(|(k, _, _)| k)
            }),
            70 * gib
        );
        // Same mount: 70 GiB reserved + 50 GiB needed > 100 GiB free -> Err.
        let err = check_start_space(Path::new("/mnt/vol1/b"), 50 * gib, &admitted, &[], disk_of)
            .unwrap_err();
        assert_eq!(err.needed, 120 * gib);
        assert_eq!(err.free, 100 * gib);
        // Different mount: 0 reserved + 50 GiB <= 100 GiB free -> Ok.
        assert!(
            check_start_space(Path::new("/mnt/vol2/c"), 50 * gib, &admitted, &[], disk_of,).is_ok()
        );
    }
}
