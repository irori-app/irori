use super::*;
use crate::BackupsServiceExt as _;
use irori_services::Backend;

#[cfg(not(windows))]
#[test]
fn take_list_prune_and_restore_prefix_snapshots_round_trip() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");

    let prefix = tmp.path().join("prefixes/TestPrefix");
    fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    fs::create_dir_all(prefix.join("drive_c/users/tester/AppData")).unwrap();
    fs::write(
        prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v1").unwrap();

    backend.runtime().block_on(async {
        // Take 3 snapshots with keep = 2 -> oldest is pruned cleanly.
        let s1 = backend
            .take_prefix_snapshot(&prefix, "winetricks", 2)
            .await
            .expect("snap 1")
            .expect("created snap 1");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v2").unwrap();
        let s2 = backend
            .take_prefix_snapshot(&prefix, "wine_change", 2)
            .await
            .expect("snap 2")
            .expect("created snap 2");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v3").unwrap();
        let s3 = backend
            .take_prefix_snapshot(&prefix, "manual", 2)
            .await
            .expect("snap 3")
            .expect("created snap 3");

        let listed = backend.list_prefix_snapshots(&prefix).await;
        assert_eq!(listed.len(), 2, "retention limit keeps newest 2 snapshots");
        assert_eq!(listed[0].id, s3.id);
        assert_eq!(listed[1].id, s2.id);
        assert!(!s1.archive_path.exists(), "pruned snapshot archive removed");

        // Mutate prefix to v4, then restore s2 ("v2") -> creates a before_restore safety snapshot!
        fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v4").unwrap();
        backend
            .settings
            .update_app(|a| a.backups.prefix_snapshots_keep = 5);
        let _task = backend
            .restore_prefix_snapshot(&prefix, &s2.id)
            .await
            .expect("start restore");

        for _ in 0..100 {
            if !backend.local_tasks().has_active() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        assert_eq!(
            fs::read_to_string(prefix.join("drive_c/users/tester/AppData/state.txt")).unwrap(),
            "v2"
        );
        let after = backend.list_prefix_snapshots(&prefix).await;
        assert!(
            after.iter().any(|s| s.reason == "before_restore"),
            "restoring a snapshot should capture a before_restore safety snapshot"
        );

        // Deleting a snapshot removes its files.
        backend
            .delete_prefix_snapshot(&prefix, &s3.id)
            .await
            .expect("delete snapshot");
        assert!(!s3.archive_path.exists());

        // Uninitialized folder returns Ok(None) without erroring or emitting a phantom Done task.
        let finished_before = backend.local_tasks().finished.len();
        let empty_dir = tmp.path().join("prefixes/Uninitialized");
        fs::create_dir_all(&empty_dir).unwrap();
        assert!(
            backend
                .take_prefix_snapshot(&empty_dir, "winetricks", 3)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            backend.local_tasks().finished.len(),
            finished_before,
            "skipped snapshot must not record a Done task"
        );
    });
}

#[cfg(not(windows))]
#[test]
fn restore_oldest_snapshot_survives_before_restore_pruning_with_keep_one() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");

    let prefix = tmp.path().join("prefixes/KeepOne");
    fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    fs::create_dir_all(prefix.join("drive_c/users/tester/AppData")).unwrap();
    fs::write(
        prefix.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v1").unwrap();

    backend.runtime().block_on(async {
        let s1 = backend
            .take_prefix_snapshot(&prefix, "manual", 1)
            .await
            .expect("snap 1")
            .expect("created snap 1");
        fs::write(prefix.join("drive_c/users/tester/AppData/state.txt"), "v2").unwrap();

        // Even with keep == 1, capturing `before_restore` must not prune target `s1`.
        backend
            .settings
            .update_app(|a| a.backups.prefix_snapshots_keep = 1);
        let _task = backend
            .restore_prefix_snapshot(&prefix, &s1.id)
            .await
            .expect("restore should keep target alive across before_restore");

        for _ in 0..100 {
            if !backend.local_tasks().has_active() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        assert_eq!(
            fs::read_to_string(prefix.join("drive_c/users/tester/AppData/state.txt")).unwrap(),
            "v1"
        );
    });
}

#[test]
fn snapshot_id_traversal_is_rejected_on_delete_and_restore() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    let prefix = tmp.path().join("prefixes/Traversal");
    fs::create_dir_all(&prefix).unwrap();

    backend.runtime().block_on(async {
        for bad in ["", "../escape", "a/b", "a\\b", ".."] {
            assert!(
                backend.delete_prefix_snapshot(&prefix, bad).await.is_err(),
                "delete should reject {bad:?}"
            );
            assert!(
                backend.restore_prefix_snapshot(&prefix, bad).await.is_err(),
                "restore should reject {bad:?}"
            );
        }
    });
}

#[cfg(not(windows))]
#[test]
fn snapshot_before_component_batch_distinguishes_disabled_skipped_and_created() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let path = tmp.path().join("prefixes/Test");
    fs::create_dir_all(path.join("drive_c")).unwrap();
    let service = crate::Svc(backend.clone());
    backend.runtime().block_on(async {
        let _guard = backend.prefix_lock(&path).lock_owned().await;
        backend
            .settings
            .update_app(|s| s.backups.prefix_snapshots_before_tools = false);
        service
            .maybe_auto_snapshot_before_tools(&path, "winetricks")
            .await
            .unwrap();
        backend
            .settings
            .update_app(|s| s.backups.prefix_snapshots_before_tools = true);
        assert!(
            service
                .maybe_auto_snapshot_before_tools(&path, "winetricks")
                .await
                .is_err()
        );
        fs::write(
            path.join("system.reg"),
            "WINE REGISTRY Version 2\n#arch=win64\n",
        )
        .unwrap();
        service
            .maybe_auto_snapshot_before_tools(&path, "winetricks")
            .await
            .unwrap();
        let list = backend.list_prefix_snapshots(&path).await;
        assert_eq!(list.len(), 1);
        assert!(
            backend
                .delete_prefix_snapshot(&path, &list[0].id)
                .await
                .is_err()
        );
    });
}
