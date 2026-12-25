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
