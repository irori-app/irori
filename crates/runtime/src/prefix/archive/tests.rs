use super::*;
use crate::prefix::HostUserDirs;

fn create_sample_prefix(root: &Path, username: &str, home: &Path) {
    fs::create_dir_all(root.join("dosdevices")).unwrap();
    fs::create_dir_all(root.join("drive_c/windows/temp")).unwrap();
    fs::create_dir_all(root.join(format!("drive_c/users/{username}/Temp"))).unwrap();
    fs::create_dir_all(root.join(format!("drive_c/users/{username}/AppData/Roaming/Game")))
        .unwrap();
    fs::create_dir_all(root.join("drive_c/Games/MyGame")).unwrap();
    fs::create_dir_all(home.join("Documents")).unwrap();
    fs::create_dir_all(home.join("Desktop")).unwrap();

    fs::write(
        root.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .unwrap();
    fs::write(root.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
    fs::write(root.join("userdef.reg"), "WINE REGISTRY Version 2\n").unwrap();
    fs::write(
        root.join(format!(
            "drive_c/users/{username}/AppData/Roaming/Game/save.bin"
        )),
        b"save-data",
    )
    .unwrap();
    fs::write(root.join("drive_c/windows/temp/junk.tmp"), vec![b'x'; 2048]).unwrap();
    fs::write(
        root.join(format!("drive_c/users/{username}/Temp/cache.tmp")),
        vec![b'y'; 1024],
    )
    .unwrap();
    fs::write(root.join("game.dxvk-cache"), vec![b'z'; 512]).unwrap();
    fs::write(root.join("drive_c/Games/MyGame/big.pak"), vec![b'g'; 8192]).unwrap();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../drive_c", root.join("dosdevices/c:")).unwrap();
        std::os::unix::fs::symlink("/", root.join("dosdevices/z:")).unwrap();
        std::os::unix::fs::symlink(
            home.join("Documents"),
            root.join(format!("drive_c/users/{username}/Documents")),
        )
        .unwrap();
    }
}

#[test]
fn estimate_and_pack_skip_install_dirs_and_caches_and_repair_on_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let old_home = tmp.path().join("home-ana");
    let new_home = tmp.path().join("home-bo");
    fs::create_dir_all(new_home.join("Documents")).unwrap();
    fs::create_dir_all(new_home.join("Desktop")).unwrap();

    let prefix = tmp.path().join("pfx-src");
    create_sample_prefix(&prefix, "ana", &old_home);
    assert_eq!(detect_prefix_arch(&prefix).as_deref(), Some("win64"));
    assert_eq!(prefix_layout_tag(&prefix), "flat");

    let install_dir = prefix.join("drive_c/Games/MyGame");
    let est = estimate_prefix_backup(&prefix, std::slice::from_ref(&install_dir)).unwrap();
    assert_eq!(est.install_dirs_bytes, 8192);
    assert_eq!(est.caches_bytes, 2048 + 1024 + 512);
    assert!(est.estimated_bytes(&PrefixBackupOptions::default()) < est.total_bytes);

    let archive = tmp.path().join("out.tar.zst");
    let manifest = PrefixManifest {
        layout: prefix_layout_tag(&prefix).into(),
        arch: detect_prefix_arch(&prefix),
        original_path: prefix.display().to_string(),
        origin_user: Some("ana".into()),
        origin_home: Some(old_home.display().to_string()),
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let mut progress_calls = 0usize;
    let size = pack_prefix(
        &prefix,
        &archive,
        &manifest,
        std::slice::from_ref(&install_dir),
        &PrefixBackupOptions::default(),
        &cancel,
        &mut |_| progress_calls += 1,
    )
    .unwrap();
    assert!(size > 0);
    assert!(progress_calls > 0);

    // Instant manifest preview works without unpacking.
    let read_manifest = read_prefix_manifest(&archive).unwrap();
    assert_eq!(read_manifest.arch.as_deref(), Some("win64"));
    assert_eq!(read_manifest.origin_user.as_deref(), Some("ana"));
    assert_eq!(
        read_manifest.skipped_install_dirs,
        vec!["drive_c/Games/MyGame"]
    );

    // Restore for a different user `bo` with a different `$HOME`.
    let dest = tmp.path().join("pfx-restored");
    let host = HostUserDirs::under(new_home.clone(), "bo");
    let restored =
        unpack_prefix_with_host(&archive, &dest, false, Some(&host), &cancel, &mut |_| {}).unwrap();
    assert_eq!(restored.arch.as_deref(), Some("win64"));

    // Excluded install dir and caches were omitted.
    assert!(!dest.join("drive_c/Games/MyGame/big.pak").exists());
    assert!(!dest.join("drive_c/windows/temp/junk.tmp").exists());
    assert!(!dest.join("game.dxvk-cache").exists());

    // On Unix, classic Wine user folder is renamed ana -> bo with compat symlink ana -> bo.
    // On non-Unix hosts, prefix repair is a no-op so the original user directory stays `ana`.
    let expected_user = if cfg!(unix) { "bo" } else { "ana" };
    assert_eq!(
        fs::read(dest.join(format!(
            "drive_c/users/{expected_user}/AppData/Roaming/Game/save.bin"
        )))
        .unwrap(),
        b"save-data"
    );
    #[cfg(unix)]
    {
        assert_eq!(
            fs::read_link(dest.join("dosdevices/c:")).unwrap(),
            PathBuf::from("../drive_c")
        );
        assert_eq!(
            fs::read_link(dest.join("dosdevices/z:")).unwrap(),
            PathBuf::from("/")
        );
        assert_eq!(
            fs::read_link(dest.join("drive_c/users/ana")).unwrap(),
            PathBuf::from("bo")
        );
        assert_eq!(
            fs::read_link(dest.join("drive_c/users/bo/Documents")).unwrap(),
            new_home.join("Documents")
        );
        assert_eq!(
            fs::read_link(dest.join("drive_c/users/bo/Desktop")).unwrap(),
            new_home.join("Desktop")
        );
    }
}

#[test]
fn unpack_rejects_malicious_traversal_and_external_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let bad_archive = tmp.path().join("bad.tar.zst");
    {
        let file = File::create(&bad_archive).unwrap();
        let encoder = zstd::stream::write::Encoder::new(file, 1).unwrap();
        let mut tar = tar::Builder::new(encoder);

        let manifest = serde_json::to_vec(&PrefixManifest {
            format: PREFIX_BACKUP_FORMAT.into(),
            version: PREFIX_BACKUP_VERSION,
            layout: "flat".into(),
            ..Default::default()
        })
        .unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(manifest.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        tar.append_data(&mut h, MANIFEST_ENTRY_NAME, manifest.as_slice())
            .unwrap();

        let mut sym = tar::Header::new_gnu();
        sym.set_entry_type(tar::EntryType::Symlink);
        sym.set_size(0);
        sym.set_mode(0o777);
        tar.append_link(&mut sym, "prefix/escape", "/etc/passwd")
            .unwrap();

        let enc = tar.into_inner().unwrap();
        enc.finish().unwrap().flush().unwrap();
    }

    let dest = tmp.path().join("dest");
    let err = unpack_prefix_with_host(
        &bad_archive,
        &dest,
        false,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("unsafe link"), "got: {err:#}");
    assert!(!dest.exists());
}

#[test]
fn cancellation_aborts_packing_and_cleans_up_partial_file() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx");
    fs::create_dir_all(prefix.join("drive_c")).unwrap();
    fs::write(prefix.join("system.reg"), b"#arch=win64\n").unwrap();
    let archive = tmp.path().join("cancelled.tar.zst");

    let cancel = CancellationToken::new();
    cancel.cancel();
    let err = pack_prefix(
        &prefix,
        &archive,
        &PrefixManifest::default(),
        &[],
        &PrefixBackupOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(crate::is_cancelled(&err));
    assert!(!archive.exists());
    assert!(!partial_archive_path(&archive).exists());
}

#[test]
fn cache_path_classifier_handles_flat_and_proton_layouts() {
    assert!(is_cache_rel_path(Path::new("game.dxvk-cache")));
    assert!(is_cache_rel_path(Path::new("pfx/vkd3d-proton.cache")));
    assert!(is_cache_rel_path(Path::new("drive_c/windows/temp/a.tmp")));
    assert!(is_cache_rel_path(Path::new(
        "pfx/drive_c/users/steamuser/Temp/b.tmp"
    )));
    assert!(is_cache_rel_path(Path::new(
        "drive_c/users/ana/AppData/Local/Temp/c.tmp"
    )));
    // Temp directories themselves are preserved (only descendants are skipped).
    assert!(!is_cache_rel_path(Path::new("drive_c/windows/temp")));
    assert!(!is_cache_rel_path(Path::new("drive_c/users/ana/Temp")));
    assert!(!is_cache_rel_path(Path::new(
        "drive_c/users/ana/AppData/Local/Temp"
    )));
    assert!(!is_cache_rel_path(Path::new(
        "drive_c/users/ana/AppData/Roaming/Save/slot1.sav"
    )));
    assert!(!is_cache_rel_path(Path::new("system.reg")));
}

#[test]
fn empty_temp_dirs_survive_and_proton_steamuser_stays_isolated() {
    let tmp = tempfile::tempdir().unwrap();
    let host_home = tmp.path().join("host-home");
    fs::create_dir_all(host_home.join("Desktop")).unwrap();
    fs::create_dir_all(host_home.join("Documents")).unwrap();

    let src = tmp.path().join("proton-src");
    fs::create_dir_all(src.join("pfx/dosdevices")).unwrap();
    fs::create_dir_all(src.join("pfx/drive_c/windows/temp")).unwrap();
    fs::create_dir_all(src.join("pfx/drive_c/users/steamuser/Temp")).unwrap();
    fs::write(src.join("pfx/system.reg"), "#arch=win64\n").unwrap();
    fs::write(src.join("pfx/drive_c/windows/temp/junk.tmp"), b"junk").unwrap();
    fs::write(src.join("pfx/drive_c/users/steamuser/Temp/c.tmp"), b"junk").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = src.join("pfx/drive_c/tool.sh");
        fs::write(&script, b"#!/bin/sh\n").unwrap();
        let _ = fs::set_permissions(&script, fs::Permissions::from_mode(0o4755));
    }

    let archive = tmp.path().join("proton.tar.zst");
    let manifest = PrefixManifest {
        layout: prefix_layout_tag(&src).into(),
        arch: detect_prefix_arch(&src),
        original_path: src.display().to_string(),
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    pack_prefix(
        &src,
        &archive,
        &manifest,
        &[],
        &PrefixBackupOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    let dest = tmp.path().join("proton-restored");
    let host = HostUserDirs::under(host_home.clone(), "edward");
    unpack_prefix_with_host(&archive, &dest, false, Some(&host), &cancel, &mut |_| {}).unwrap();

    // Empty Temp directories survive while cached files inside them were skipped.
    assert!(dest.join("pfx/drive_c/windows/temp").is_dir());
    assert!(!dest.join("pfx/drive_c/windows/temp/junk.tmp").exists());
    assert!(dest.join("pfx/drive_c/users/steamuser/Temp").is_dir());
    assert!(!dest.join("pfx/drive_c/users/steamuser/Temp/c.tmp").exists());

    // Proton steamuser must not receive host $HOME XDG symlinks.
    assert!(
        fs::symlink_metadata(dest.join("pfx/drive_c/users/steamuser/Desktop")).is_err(),
        "steamuser should stay isolated from host Desktop"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dest.join("pfx/drive_c/tool.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o7000,
            0,
            "special mode bits (setuid/setgid/sticky) must be masked off"
        );
    }
}

#[test]
fn mismatched_zstd_archive_formats_fail_fast_at_entry_one() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("pfx");
    fs::create_dir_all(prefix.join("drive_c")).unwrap();
    fs::write(prefix.join("system.reg"), b"#arch=win64\n").unwrap();

    let pfx_archive = tmp.path().join("single-prefix.tar.zst");
    let cancel = CancellationToken::new();
    pack_prefix(
        &prefix,
        &pfx_archive,
        &PrefixManifest::default(),
        &[],
        &PrefixBackupOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    // Reading a single-prefix archive as a library bundle fails immediately.
    let err = crate::prefix::bundle::read_bundle_json(&pfx_archive).unwrap_err();
    assert!(
        err.to_string().contains("single Wine prefix backup"),
        "expected format hint, got: {err:#}"
    );

    // Writing a library bundle and reading it as a single-prefix archive fails immediately.
    let bundle_archive = tmp.path().join("library.tar.zst");
    crate::prefix::bundle::write_library_bundle(
        &bundle_archive,
        br#"{"format":"irori-backup","version":1}"#,
        &[],
        &cancel,
        &mut |_, _| {},
    )
    .unwrap();
    let err = read_prefix_manifest(&bundle_archive).unwrap_err();
    assert!(
        err.to_string().contains("library backup archive"),
        "expected format hint, got: {err:#}"
    );
}
