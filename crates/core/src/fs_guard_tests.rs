use super::*;

#[cfg(windows)]
#[test]
fn refuses_windows_roots_and_case_variants() {
    let home = Path::new(r"C:\Users\Player");
    let protected = vec![PathBuf::from(r"D:\Games\Irori")];
    for bad in [
        r"C:\",
        r"C:\Users",
        r"c:\users\player",
        r"C:\USERS\PLAYER\Downloads",
        r"D:\Games\Irori",
        r"C:\Users\Player\x\..\Games",
    ] {
        assert!(
            check_deletable(Path::new(bad), Some(home), &protected).is_err(),
            "{bad}"
        );
    }
    assert!(check_deletable(Path::new(r"D:\Games\Irori\Hades"), Some(home), &protected).is_ok());
    let windows = std::env::var_os("SystemRoot").unwrap();
    assert!(check_deletable(&PathBuf::from(windows).join("System32"), Some(home), &[]).is_err());
}

#[cfg(unix)]
#[test]
fn other_launchers_folders_and_whats_inside_them_stay() {
    let others = vec![
        (PathBuf::from("/home/u/Games/witcher"), "Lutris".to_string()),
        (
            PathBuf::from("/home/u/.local/share/bottles/bottles/Gaming"),
            "Bottles".to_string(),
        ),
    ];
    let check = |p: &str| check_other_launchers(Path::new(p), &others);
    for bad in [
        "/home/u/Games/witcher",
        "/home/u/.local/share/bottles/bottles",
        "/home/u/.local/share/bottles/bottles/Gaming",
    ] {
        let e = check(bad).unwrap_err().to_string();
        assert!(e.contains("Lutris") || e.contains("Bottles"), "{bad}: {e}");
    }
    for ok in [
        "/home/u/Games/witcher2",
        "/home/u/Games/Irori/Hades",
        "/home/u/Games/witcher/shadercache",
    ] {
        assert!(check(ok).is_ok(), "{ok} should be allowed");
    }
}

#[test]
fn launchers_pointing_at_broad_folders_are_not_recorded() {
    let home = dirs::home_dir().unwrap();
    let kept = keepable([
        home.clone(),
        home.join("Games"),
        PathBuf::from("/"),
        home.join("Games/witcher"),
        home.join("Games/witcher"),
    ]);
    assert_eq!(kept, [home.join("Games/witcher")]);
    let text = r#"{"found":{"Lutris":["/a/b"]},"imported":{"/c/d":"Bottles"},"later":1}"#;
    let o: OtherLaunchers = serde_json::from_str(text).unwrap();
    assert_eq!(o.found["Lutris"], [PathBuf::from("/a/b")]);
    assert_eq!(o.imported[Path::new("/c/d")], "Bottles");
}

#[cfg(unix)]
#[test]
fn refuses_broad_folders() {
    let home = Path::new("/home/u");
    let protected = vec![
        PathBuf::from("/home/u/.config/irori"),
        PathBuf::from("/home/u/Games/Irori"),
    ];
    let check = |p: &str| check_deletable(Path::new(p), Some(home), &protected);
    for bad in [
        "/",
        "/games",
        "/home",
        "/home/u",
        "/home/u/Games",
        "/home/u/Downloads",
        "/home/u/Games/Irori",
        "/usr/share/x",
        "relative/dir",
        "/home/u/a/../b",
    ] {
        assert!(check(bad).is_err(), "{bad} should be refused");
    }
    for ok in [
        "/home/u/Games/Irori/Hades",
        "/mnt/disk/games/Hades",
        "/home/u/Games/Other/x",
        "/var/mnt/Games - M2/Irori Launcher/EA app",
        "/run/media/mmcblk0p1/Hades",
        "/run/media/u/SDCard/Games/Hades",
    ] {
        assert!(check(ok).is_ok(), "{ok} should be allowed");
    }
    for bad_mount in [
        "/var/mnt",
        "/var/mnt/Games - M2",
        "/run/media",
        "/run/media/u",
        "/var/lib/flatpak/app",
        "/var/home/other/Games/Hades",
        "/run/user/1000/irori",
    ] {
        assert!(check(bad_mount).is_err(), "{bad_mount} should be refused");
    }
}

#[cfg(unix)]
#[test]
fn allows_nested_folders_under_ostree_var_home_while_protecting_roots() {
    let home = Path::new("/var/home/u");
    let protected = vec![PathBuf::from("/var/home/u/.config/irori")];
    let check = |p: &str| check_deletable(Path::new(p), Some(home), &protected);
    for bad in [
        "/var",
        "/var/home",
        "/var/home/u",
        "/var/home/u/Games",
        "/var/home/u/.config/irori",
        "/var/home/other/Games/Hades",
        "/var/log/journal/x",
    ] {
        assert!(check(bad).is_err(), "{bad} should be refused");
    }
    for ok in [
        "/var/home/u/.local/share/Steam/compatibilitytools.d/irori-GE-Proton-latest",
        "/var/home/u/Games/Irori/Hades",
    ] {
        assert!(check(ok).is_ok(), "{ok} should be allowed");
    }
}

#[test]
fn remove_wrappers_refuse_unsafe_paths_and_delete_valid_temp_subdir() {
    let temp_root = std::env::temp_dir();
    let traversal = temp_root.join("irori-test").join("..").join("escape");
    assert_eq!(
        remove_dir_all(&traversal).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    if let Some(home) = dirs::home_dir() {
        assert_eq!(
            remove_dir_all(&home).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
    let target = temp_root.join(format!("irori-fs-guard-test-{}", std::process::id()));
    std::fs::create_dir_all(target.join("nested")).unwrap();
    remove_dir_all(&target).unwrap();
    assert!(!target.exists());
    assert_eq!(
        remove_dir_all(&target).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[test]
fn bidirectional_irori_dir_check_rejects_ancestors_descendants_and_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths {
        config: root.join("xdg-config/irori"),
        data: root.join("xdg-data/irori"),
        cache: root.join("xdg-cache/irori"),
    };
    std::fs::create_dir_all(paths.state_dir()).unwrap();
    std::fs::create_dir_all(paths.data.join("extensions/other-ext")).unwrap();
    std::fs::create_dir_all(paths.cache.join("images")).unwrap();

    // Exact matches, ancestors, descendants, relative paths, and `..` must fail.
    for bad in [
        root.to_path_buf(),
        root.join("xdg-config"),
        root.join("xdg-data"),
        root.join("xdg-cache"),
        paths.config.clone(),
        paths.data.clone(),
        paths.cache.clone(),
        paths.state_dir(),
        paths.config.join("stores/epic"),
        paths.config.join(".").join("stores/gog"),
        paths.data.join("extensions/other-ext"),
        paths.data.join("packs/community-theme"),
        paths.cache.join("images/orig"),
        paths.state_dir().join("downloads.json"),
        PathBuf::from("relative/install/path"),
        root.join("games/../xdg-data/irori/packs"),
    ] {
        assert!(
            check_outside_paths(&bad, &paths).is_err(),
            "{} must be rejected",
            bad.display()
        );
    }

    // Sibling paths with shared prefixes and external install roots must succeed.
    for ok in [
        root.join("games/Hades"),
        root.join("xdg-data/irori-games/Hades"),
        root.join("xdg-config/irori-backup/game"),
        root.join("external/library/Celeste"),
    ] {
        assert!(
            check_outside_paths(&ok, &paths).is_ok(),
            "{} should be allowed",
            ok.display()
        );
    }

    // Symlink escaping into or enclosing an Irori directory must be rejected.
    #[cfg(unix)]
    {
        let link_into_data = root.join("games/sneaky-data");
        std::fs::create_dir_all(root.join("games")).unwrap();
        std::os::unix::fs::symlink(paths.data.join("extensions"), &link_into_data).unwrap();
        assert!(check_outside_paths(&link_into_data.join("other-ext"), &paths).is_err());

        let link_to_parent = root.join("games/sneaky-parent");
        std::os::unix::fs::symlink(root, &link_to_parent).unwrap();
        assert!(check_outside_paths(&link_to_parent, &paths).is_err());
    }
}
