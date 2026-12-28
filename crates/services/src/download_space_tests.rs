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
    let needs = queue_needs(&active, |id| (id.app_name.as_ref() == "a").then_some(25.0));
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
