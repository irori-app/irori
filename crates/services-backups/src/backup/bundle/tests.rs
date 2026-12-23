use super::*;
use crate::BackupsServiceExt as _;
use irori_core::{GameId, Runner};
use irori_services::Backend;

#[test]
fn library_backup_bundle_round_trip_writes_reads_and_restores_prefixes() {
    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().expect("tempdir");
    let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend");

    // Set up a synthetic initialized prefix inside defaultWinePrefix dir so wine_prefixes() discovers it.
    // Canonicalize the temp root so macOS `/var/folders` -> `/private/var/folders` symlinks match
    // the canonicalized paths recorded by `wine_prefixes()`.
    let root = fs::canonicalize(tmp.path()).unwrap_or_else(|_| tmp.path().to_path_buf());
    let prefixes_root = root.join("Prefixes");
    let pfx = prefixes_root.join("HadesPfx");
    fs::create_dir_all(pfx.join("dosdevices")).unwrap();
    fs::create_dir_all(pfx.join("drive_c/users/tester/AppData")).unwrap();
    fs::write(
        pfx.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    fs::write(pfx.join("drive_c/users/tester/AppData/save.dat"), "hello").unwrap();

    backend.settings.update_app(|a| {
        a.default_wine_prefix_dir = prefixes_root.display().to_string();
    });
    let id = GameId::new(Runner::Gog, "hades_bundle_test");
    backend.userdata.set_favourite(&id, true);

    let bundle_path = root.join("library-with-prefixes.tar.zst");

    backend.runtime().block_on(async {
        let est = backend.estimate_library_prefixes().await;
        assert_eq!(est.count, 1);
        assert!(est.total_bytes > 0);

        let _task = backend
            .start_write_backup_bundle(bundle_path.clone(), BackupParts::ALL)
            .await
            .expect("start bundle");
        for _ in 0..150 {
            if !backend.local_tasks().has_active() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(bundle_path.is_file(), "bundle written to disk");
        assert!(is_zstd_archive(&bundle_path));

        // Backend::read_backup reads backup.json straight out of the .tar.zst bundle!
        let parsed = Backend::read_backup(&bundle_path).expect("read_backup bundle");
        assert!(parsed.has_wine_prefixes());
        assert_eq!(parsed.wine_prefixes.len(), 1);
        assert_eq!(parsed.wine_prefixes[0].name, "HadesPfx");
        assert!(
            parsed
                .library
                .as_ref()
                .is_some_and(|l| l.favourites.contains(&id.key()))
        );

        // Restore into a remapped destination directory to verify path remapping + unpack!
        let restored_root = root.join("RestoredPrefixes");
        let remaps = vec![Remap::new(
            prefixes_root.display().to_string(),
            restored_root.display().to_string(),
        )];
        let restored_count = backend
            .restore_bundle_prefixes(&bundle_path, &parsed, &remaps)
            .await
            .expect("restore prefixes");
        assert_eq!(restored_count, 1);
        let restored_pfx = restored_root.join("HadesPfx");
        assert!(restored_pfx.join("system.reg").is_file());

        // Restoring into a protected directory (e.g. the configured library root) must fail cleanly.
        let protected_root = root.join("ProtectedRoot");
        let protected_pfx = protected_root.join("HadesPfx");
        fs::create_dir_all(&protected_pfx).unwrap();
        let sentinel = protected_pfx.join("keep.txt");
        fs::write(&sentinel, b"precious").unwrap();
        backend
            .settings
            .update_app(|a| a.default_install_path = protected_pfx.display().to_string());
        let bad_remaps = vec![Remap::new(
            prefixes_root.display().to_string(),
            protected_root.display().to_string(),
        )];
        let err = backend
            .restore_bundle_prefixes(&bundle_path, &parsed, &bad_remaps)
            .await
            .unwrap_err();
        assert!(
            sentinel.is_file(),
            "protected prefix target must remain untouched (err: {err:#})"
        );
    });
}
