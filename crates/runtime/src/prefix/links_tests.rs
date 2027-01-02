use super::*;

#[test]
fn normalize_rel_rejects_traversal_and_absolute() {
    assert!(normalize_rel_inside_prefix("").is_err());
    assert!(normalize_rel_inside_prefix("   ").is_err());
    assert!(normalize_rel_inside_prefix("../escape").is_err());
    assert!(normalize_rel_inside_prefix("drive_c/../../etc").is_err());
    assert!(normalize_rel_inside_prefix("/abs/path").is_err());
    assert_eq!(
        normalize_rel_inside_prefix("drive_c/Games/Mods/").unwrap(),
        PathBuf::from("drive_c/Games/Mods")
    );
    assert_eq!(
        normalize_rel_inside_prefix("./drive_c\\Mods").unwrap(),
        PathBuf::from("drive_c/Mods")
    );
}

#[cfg(unix)]
#[test]
fn scan_filters_wine_managed_links_and_detects_broken_external_links() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    let host_mods = dir.path().join("host-mods");
    std::fs::create_dir_all(prefix.join("drive_c/users/alice")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/Games")).unwrap();
    std::fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(&host_mods).unwrap();

    // Wine-managed links must be filtered out of scan_external_symlinks.
    std::os::unix::fs::symlink(Path::new("/"), prefix.join("dosdevices/z:")).unwrap();
    std::os::unix::fs::symlink(&host_mods, prefix.join("drive_c/users/alice/Documents")).unwrap();

    // User-created external link is reported.
    std::os::unix::fs::symlink(&host_mods, prefix.join("drive_c/Games/Mods")).unwrap();
    let scanned = scan_external_symlinks(&prefix);
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].rel_path, "drive_c/Games/Mods");
    assert_eq!(scanned[0].target, host_mods);
    assert!(!scanned[0].broken);

    // Detect broken link when target is missing.
    std::fs::remove_file(prefix.join("drive_c/Games/Mods")).unwrap();
    let missing_target = dir.path().join("unmounted-drive/Mods");
    std::os::unix::fs::symlink(&missing_target, prefix.join("drive_c/Games/External")).unwrap();
    let broken_scan = scan_external_symlinks(&prefix);
    assert_eq!(broken_scan.len(), 1);
    assert!(broken_scan[0].broken);
}

#[cfg(unix)]
#[test]
fn recreate_external_symlinks_is_strictly_opt_in_and_remaps_home() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("restored-pfx");
    std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
    let new_home = dir.path().join("new-home");
    let local_mods = new_home.join("Mods");
    std::fs::create_dir_all(&local_mods).unwrap();

    let entries = vec![
        ExternalSymlinkEntry {
            rel_path: "drive_c/Mods".into(),
            target: "/old-home/Mods".into(),
        },
        ExternalSymlinkEntry {
            rel_path: "drive_c/Skipped".into(),
            target: "/old-home/Skipped".into(),
        },
    ];

    // Default empty selection recreates nothing.
    let none =
        recreate_external_symlinks(&prefix, &entries, &[], Some("/old-home"), Some(&new_home));
    assert!(none.is_empty());
    assert!(std::fs::symlink_metadata(prefix.join("drive_c/Mods")).is_err());

    // Opting into only drive_c/Mods recreates only that link with remapped home.
    let res = recreate_external_symlinks(
        &prefix,
        &entries,
        &["drive_c/Mods".into()],
        Some("/old-home"),
        Some(&new_home),
    );
    assert_eq!(res.len(), 1);
    let info = res[0].1.as_ref().unwrap();
    assert_eq!(info.target, local_mods);
    assert!(!info.broken);
    assert!(std::fs::symlink_metadata(prefix.join("drive_c/Skipped")).is_err());
}

#[cfg(unix)]
#[test]
fn restore_rejects_traversal_in_raw_or_remapped_targets() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("pfx-sec");
    std::fs::create_dir_all(prefix.join("drive_c")).unwrap();

    // Opt-in symlink restore must reject `..` traversal in raw or home-remapped targets.
    let bad_entries = vec![
        ExternalSymlinkEntry {
            rel_path: "drive_c/BadRaw".into(),
            target: "/old-home/../etc".into(),
        },
        ExternalSymlinkEntry {
            rel_path: "drive_c/BadRemap".into(),
            target: "/old-home/Mods/../../etc".into(),
        },
    ];
    let new_home = dir.path().join("new-home");
    std::fs::create_dir_all(&new_home).unwrap();
    let res = recreate_external_symlinks(
        &prefix,
        &bad_entries,
        &["drive_c/BadRaw".into(), "drive_c/BadRemap".into()],
        Some("/old-home"),
        Some(&new_home),
    );
    assert_eq!(res.len(), 2);
    assert!(res.iter().all(|(_, r)| r.is_err()));
    assert!(std::fs::symlink_metadata(prefix.join("drive_c/BadRaw")).is_err());
    assert!(std::fs::symlink_metadata(prefix.join("drive_c/BadRemap")).is_err());
}

#[cfg(unix)]
#[test]
fn scan_ignores_file_symlinks_and_wine_proton_runtime_trees() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("flat-pfx");
    let proton_prefix = dir.path().join("proton-pfx");
    let host_mods = dir.path().join("host-mods");
    let host_saves = dir.path().join("host-saves");
    let fake_proton = dir.path().join("GE-Proton/files");
    let host_dll = fake_proton.join("lib64/wine/x86_64-windows/kernel32.dll");
    let host_share = fake_proton.join("share/wine/foo");
    let host_custom_file = dir.path().join("outside-file.dll");

    std::fs::create_dir_all(prefix.join("drive_c/windows/system32")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/windows/syswow64")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/windows/mono")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/Program Files/Common Files/System/ado")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/openxr")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/Games")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c/users/steamuser/Documents/My Games")).unwrap();
    std::fs::create_dir_all(&host_mods).unwrap();
    std::fs::create_dir_all(&host_saves).unwrap();
    std::fs::create_dir_all(host_dll.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&host_share).unwrap();
    std::fs::write(&host_dll, b"dll").unwrap();
    std::fs::write(&host_custom_file, b"custom").unwrap();

    // Live external file symlinks inside and outside drive_c/windows must be skipped.
    std::os::unix::fs::symlink(
        &host_dll,
        prefix.join("drive_c/windows/system32/kernel32.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&host_dll, prefix.join("drive_c/windows/syswow64/ntdll.dll"))
        .unwrap();
    std::os::unix::fs::symlink(
        &host_dll,
        prefix.join("drive_c/Program Files/Common Files/System/ado/msado15.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        &host_custom_file,
        prefix.join("drive_c/openxr/wineopenxr64.json"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&host_custom_file, prefix.join("drive_c/Games/custom.dll")).unwrap();

    // Live Wine/Proton directory symlinks must also be skipped.
    std::os::unix::fs::symlink(&host_share, prefix.join("drive_c/windows/mono/mono-2.0")).unwrap();
    std::os::unix::fs::symlink(
        &host_share,
        prefix.join("drive_c/Program Files/RuntimeShare"),
    )
    .unwrap();

    // Broken Wine/Proton/NixOS/DLL symlinks must be skipped even when target metadata is absent.
    std::os::unix::fs::symlink(
        Path::new("/nix/store/fake-hash-wine/lib/wine/x86_64-windows/user32.dll"),
        prefix.join("drive_c/Program Files/user32.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        dir.path()
            .join("deleted-proton/files/lib64/wine/x86_64-windows/d3d11.dll"),
        prefix.join("drive_c/Games/d3d11.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("deleted-custom/overlay.dll"),
        prefix.join("drive_c/Games/overlay.dll"),
    )
    .unwrap();

    // Genuine user-created directory links (live, nested under real Documents, and broken).
    std::os::unix::fs::symlink(&host_mods, prefix.join("drive_c/Games/Mods")).unwrap();
    std::os::unix::fs::symlink(
        &host_saves,
        prefix.join("drive_c/users/steamuser/Documents/My Games/Skyrim"),
    )
    .unwrap();
    let missing_saves = dir.path().join("unmounted-drive/Saves");
    std::os::unix::fs::symlink(&missing_saves, prefix.join("drive_c/Games/UnmountedSaves"))
        .unwrap();

    let scanned = scan_external_symlinks(&prefix);
    let rels: Vec<&str> = scanned.iter().map(|l| l.rel_path.as_str()).collect();
    assert_eq!(
        rels,
        vec![
            "drive_c/Games/Mods",
            "drive_c/Games/UnmountedSaves",
            "drive_c/users/steamuser/Documents/My Games/Skyrim",
        ]
    );
    assert!(!scanned[0].broken);
    assert!(scanned[1].broken);
    assert!(!scanned[2].broken);

    // Proton pfx/ layout skips pfx/drive_c/windows while reporting pfx/drive_c/Games/Mods.
    std::fs::create_dir_all(proton_prefix.join("pfx/drive_c/windows/system32")).unwrap();
    std::fs::create_dir_all(proton_prefix.join("pfx/drive_c/Games")).unwrap();
    std::os::unix::fs::symlink(
        &host_dll,
        proton_prefix.join("pfx/drive_c/windows/system32/d3d11.dll"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&host_mods, proton_prefix.join("pfx/drive_c/Games/Mods")).unwrap();
    let proton_scanned = scan_external_symlinks(&proton_prefix);
    assert_eq!(proton_scanned.len(), 1);
    assert_eq!(proton_scanned[0].rel_path, "pfx/drive_c/Games/Mods");
}

#[test]
fn is_ignored_external_symlink_classifies_legacy_entries() {
    let user_dir = Path::new("/home/alice/Mods/v1.2");
    assert!(is_ignored_external_symlink(
        Path::new("drive_c/Games/some.dll"),
        Path::new("/home/alice/some.dll"),
        Some(false),
    ));
    assert!(is_ignored_external_symlink(
        Path::new("drive_c/windows/system32/kernel32.dll"),
        Path::new("/nix/store/abc-wine/lib/wine/x86_64-windows/kernel32.dll"),
        None,
    ));
    assert!(is_ignored_external_symlink(
        Path::new("pfx/drive_c/windows/mono/mono-2.0"),
        user_dir,
        Some(true),
    ));
    assert!(is_ignored_external_symlink(
        Path::new("drive_c/Program Files/app"),
        Path::new("/home/alice/.local/share/irori/tools/GE-Proton/files/share/default_pfx/foo"),
        None,
    ));
    assert!(is_ignored_external_symlink(
        Path::new("drive_c/Games/dinput8.dll"),
        Path::new("/home/alice/missing/dinput8.dll"),
        None,
    ));
    assert!(!is_ignored_external_symlink(
        Path::new("drive_c/Games/Mods"),
        user_dir,
        Some(true),
    ));
    assert!(!is_ignored_external_symlink(
        Path::new("drive_c/Games/Mods"),
        user_dir,
        None,
    ));
    assert!(!is_ignored_external_symlink(
        Path::new("drive_c/users/steamuser/Saved Games"),
        Path::new("/mnt/nas/Saved Games"),
        Some(true),
    ));
    assert!(!is_ignored_external_symlink(
        Path::new("drive_c/users/steamuser/Documents/My Games/Fallout"),
        Path::new("/mnt/nas/Fallout"),
        Some(true),
    ));
}
