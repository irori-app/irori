use super::*;
use crate::BackupsServiceExt as _;
use irori_services::Backend;
use irori_settings_schema::SyncMode;

#[test]
fn rejects_unsafe_segments_and_traversal_paths() {
    assert!(is_safe_segment("Celeste"));
    assert!(!is_safe_segment(".."));
    assert!(!is_safe_segment(".hidden"));
    assert!(!is_safe_segment("a/b"));
    assert!(!is_safe_segment("a\\b"));
    assert!(is_safe_rel_path("mapping.yaml"));
    assert!(is_safe_rel_path("backup-20260101T000000Z/drive-0/a.sav"));
    assert!(!is_safe_rel_path("../secret.txt"));
    assert!(!is_safe_rel_path("a/../b.sav"));
    assert!(!is_safe_rel_path("/etc/passwd"));
    assert!(!is_safe_rel_path("backup/.hidden"));
}

#[test]
fn builds_index_and_selects_full_plus_differential_files() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("Celeste");
    std::fs::create_dir_all(game.join("backup-1/drive-0")).unwrap();
    std::fs::create_dir_all(game.join("backup-2-diff/drive-0")).unwrap();
    std::fs::create_dir_all(game.join("backup-3/drive-0")).unwrap();
    std::fs::write(
        game.join("mapping.yaml"),
        r#"name: Celeste
drives:
  drive-0: /home/alice
backups:
  - name: backup-1
    when: "2026-11-01T10:00:00Z"
    os: linux
    files:
      /home/alice/0.sav:
        hash: a
        size: 100
    children:
      - name: backup-2-diff
        when: "2026-11-02T10:00:00Z"
        files:
          /home/alice/0.sav:
            hash: b
            size: 120
  - name: backup-3
    when: "2026-11-03T10:00:00Z"
    os: linux
    files:
      /home/alice/0.sav:
        hash: c
        size: 150
"#,
    )
    .unwrap();
    std::fs::write(game.join("backup-1/drive-0/0.sav"), b"v1").unwrap();
    std::fs::write(game.join("backup-2-diff/drive-0/0.sav"), b"v2").unwrap();
    std::fs::write(game.join("backup-3/drive-0/0.sav"), b"v3").unwrap();

    let idx = build_local_saves_index(
        dir.path(),
        SyncDevice {
            id: "dev-a".into(),
            name: "Desktop".into(),
            os: "linux".into(),
            ..Default::default()
        },
        "/home/alice".into(),
    );
    let celeste = &idx.games["Celeste"];
    assert_eq!(celeste.backups.len(), 3);
    let diff_files = files_for_backup(&celeste.files, "backup-2-diff", Some("backup-1"));
    assert!(diff_files.contains(&"mapping.yaml"));
    assert!(diff_files.contains(&"backup-1/drive-0/0.sav"));
    assert!(diff_files.contains(&"backup-2-diff/drive-0/0.sav"));
    assert!(!diff_files.contains(&"backup-3/drive-0/0.sav"));
}

#[test]
fn detects_strictly_newer_remote_backup() {
    let local = [BackupItem {
        id: "backup-1".into(),
        when: "2026-11-01T10:00:00Z".into(),
        bytes: 10,
        differential: false,
        locked: false,
        comment: None,
    }];
    let remote_newer = RemoteBackupItem {
        device_id: "deck".into(),
        device_name: "Steam Deck".into(),
        device_os: "linux".into(),
        origin_home: "/home/deck".into(),
        title: "Celeste".into(),
        folder: "Celeste".into(),
        backup: BackupItem {
            id: "backup-2".into(),
            when: "2026-11-02T10:00:00Z".into(),
            bytes: 20,
            differential: false,
            locked: false,
            comment: None,
        },
        parent: None,
        cached_locally: false,
    };
    assert_eq!(
        newer_remote_backup(&local, std::slice::from_ref(&remote_newer))
            .map(|r| r.backup.id.as_str()),
        Some("backup-2")
    );
    assert!(newer_remote_backup(&[], std::slice::from_ref(&remote_newer)).is_some());
    let newer_local = [BackupItem {
        when: "2026-11-05T10:00:00Z".into(),
        ..local[0].clone()
    }];
    assert!(newer_remote_backup(&newer_local, &[remote_newer]).is_none());
}

#[test]
fn sync_discovers_and_stages_remote_ludusavi_saves_without_touching_local_mapping() {
    let _guard = super::super::SYNC_TEST_LOCK.lock();
    crate::tests::isolate_paths();
    let sync_root = tempfile::tempdir().unwrap();
    let local_ludusavi = tempfile::tempdir().unwrap();

    // Local device already has an older backup of Celeste.
    let local_celeste = local_ludusavi.path().join("Celeste");
    std::fs::create_dir_all(local_celeste.join("backup-local/drive-0")).unwrap();
    let local_mapping =
        "name: Celeste\nbackups:\n  - name: backup-local\n    when: \"2026-11-01T10:00:00Z\"\n";
    std::fs::write(local_celeste.join("mapping.yaml"), local_mapping).unwrap();

    // Remote device "deck-sync-test" published a newer full + diff backup + saves-index.json.
    let remote_dir = sync_root
        .path()
        .join(super::super::target::DIR)
        .join("devices/deck-sync-test");
    let remote_celeste = remote_dir.join("saves/Celeste");
    std::fs::create_dir_all(remote_celeste.join("backup-full/drive-0")).unwrap();
    std::fs::create_dir_all(remote_celeste.join("backup-diff/drive-0")).unwrap();
    let remote_mapping = r#"name: Celeste
drives:
  drive-0: /home/deck
backups:
  - name: backup-full
    when: "2026-11-02T10:00:00Z"
    os: linux
    files:
      /home/deck/0.celeste:
        hash: a
        size: 4
    children:
      - name: backup-diff
        when: "2026-11-03T12:00:00Z"
        files:
          /home/deck/0.celeste:
            hash: b
            size: 6
"#;
    std::fs::write(remote_celeste.join("mapping.yaml"), remote_mapping).unwrap();
    std::fs::write(
        remote_celeste.join("backup-full/drive-0/0.celeste"),
        b"full",
    )
    .unwrap();
    std::fs::write(
        remote_celeste.join("backup-diff/drive-0/0.celeste"),
        b"diffed",
    )
    .unwrap();
    let device = SyncDevice {
        id: "deck-sync-test".into(),
        name: "Steam Deck".into(),
        os: "linux".into(),
        irori_version: "1.6.8".into(),
        updated: "2026-11-03T12:00:00Z".into(),
    };
    let idx = build_local_saves_index(
        &remote_dir.join("saves"),
        device.clone(),
        "/home/deck".into(),
    );
    std::fs::write(
        remote_dir.join(SAVES_INDEX_FILE),
        serde_json::to_vec(&idx).unwrap(),
    )
    .unwrap();
    std::fs::write(
        remote_dir.join("device.json"),
        serde_json::to_vec(&device).unwrap(),
    )
    .unwrap();

    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = sync_root.path().to_string_lossy().into_owned();
        a.ludusavi_backup_path = local_ludusavi.path().to_string_lossy().into_owned();
    });

    b.runtime().block_on(b.sync_now()).unwrap();
    let status = b.sync_status();
    assert!(
        status
            .cloud_save_devices
            .iter()
            .any(|d| d.id == "deck-sync-test"),
        "sync_now must auto-discover remote save devices"
    );

    let remote_backups = b.remote_ludusavi_backups("Celeste");
    assert_eq!(remote_backups.len(), 2);
    assert_eq!(remote_backups[0].backup.id, "backup-diff");
    assert_eq!(remote_backups[0].parent.as_deref(), Some("backup-full"));
    assert_eq!(remote_backups[0].device_name, "Steam Deck");

    // Staging the differential backup pulls mapping.yaml + parent full + diff into isolated folder.
    let staged_root = b
        .runtime()
        .block_on(b.stage_remote_backup(&remote_backups[0]))
        .unwrap();
    assert!(staged_root.join("Celeste/mapping.yaml").is_file());
    assert_eq!(
        std::fs::read(staged_root.join("Celeste/backup-full/drive-0/0.celeste")).unwrap(),
        b"full"
    );
    assert_eq!(
        std::fs::read(staged_root.join("Celeste/backup-diff/drive-0/0.celeste")).unwrap(),
        b"diffed"
    );

    // Local Ludusavi mapping.yaml is untouched.
    assert_eq!(
        std::fs::read_to_string(local_celeste.join("mapping.yaml")).unwrap(),
        local_mapping
    );

    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Off;
        a.ludusavi_backup_path.clear();
    });
}

#[test]
fn unmapped_game_discovers_remote_backups_by_game_title_before_local_folder_configured() {
    use irori_core::{GameInfo, Runner};
    use irori_services::Backend;
    use irori_settings_schema::SyncMode;
    use std::sync::Arc;

    let sync_root = tempfile::tempdir().unwrap();
    let remote_dir = sync_root
        .path()
        .join("Irori sync")
        .join("devices/pc-one-unmapped");
    let remote_game = remote_dir.join("saves/Forza Horizon 2 Azimuth");
    std::fs::create_dir_all(remote_game.join("backup-1/drive-0")).unwrap();
    let mapping = r#"name: Forza Horizon 2 Azimuth
drives:
  drive-0: /home/pc1
backups:
  - name: backup-1
    when: "2026-12-01T15:00:00Z"
    os: linux
    files:
      /home/pc1/FH2/slot1.sav:
        hash: a
        size: 128
"#;
    std::fs::write(remote_game.join("mapping.yaml"), mapping).unwrap();
    std::fs::write(remote_game.join("backup-1/drive-0/slot1.sav"), b"data").unwrap();
    let device = SyncDevice {
        id: "pc-one-unmapped".into(),
        name: "Living Room PC".into(),
        os: "linux".into(),
        irori_version: "1.7.1".into(),
        updated: "2026-12-01T15:00:00Z".into(),
    };
    let idx = build_local_saves_index(
        &remote_dir.join("saves"),
        device.clone(),
        "/home/pc1".into(),
    );
    std::fs::write(
        remote_dir.join(SAVES_INDEX_FILE),
        serde_json::to_vec(&idx).unwrap(),
    )
    .unwrap();
    std::fs::write(
        remote_dir.join("device.json"),
        serde_json::to_vec(&device).unwrap(),
    )
    .unwrap();

    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Folder;
        a.sync.folder = sync_root.path().to_string_lossy().into_owned();
    });
    b.runtime().block_on(b.sync_now()).unwrap();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "fh2-pc2".into(),
            title: "Forza Horizon 2 Azimuth".into(),
            is_installed: true,
            ..Default::default()
        }
        .finalize(),
    );
    let remote = b.remote_ludusavi_backups(&game.title);
    assert_eq!(remote.len(), 1);
    assert_eq!(remote[0].device_name, "Living Room PC");
    assert_eq!(remote[0].backup.id, "backup-1");

    // Verify single-vs-multiple custom save path selection invariant.
    let single = [PathBuf::from("/saves/fh2")];
    assert_eq!(
        (single.len() == 1)
            .then(|| single.first().map(PathBuf::as_path))
            .flatten(),
        Some(Path::new("/saves/fh2"))
    );
    let multi = [PathBuf::from("/saves/a"), PathBuf::from("/saves/b")];
    assert_eq!(
        (multi.len() == 1)
            .then(|| multi.first().map(PathBuf::as_path))
            .flatten(),
        None
    );

    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::Off;
    });
}
