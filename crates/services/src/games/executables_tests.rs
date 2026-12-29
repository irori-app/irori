use super::*;

#[test]
fn start_dir_follows_four_level_cascade() {
    let tmp = tempfile::tempdir().unwrap();
    let install = tmp.path().join("Game");
    let bin = install.join("Binaries/Win64");
    let mod_dir = install.join("ModLoader");
    let prefix = tmp.path().join("Prefix");
    let drive_c = prefix.join("pfx/drive_c");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&mod_dir).unwrap();
    std::fs::create_dir_all(&drive_c).unwrap();

    let mut input = ExeStartDirInput {
        target_exe: "ModLoader\\skse64_loader.exe".into(),
        store_executable: "Binaries\\Win64\\Game.exe".into(),
        install_path: Some(install.clone()),
        uses_wine: true,
        wine_prefix: Some(prefix.clone()),
        steam_proton_prefix: None,
    };

    // 1. targetExe override parent wins (including relative path with backslashes).
    assert_eq!(resolve_exe_start_dir(&input), Some(mod_dir));

    // 2. Missing override falls back to store executable parent.
    input.target_exe = "/nonexistent/place/foo.exe".into();
    assert_eq!(resolve_exe_start_dir(&input), Some(bin));

    // 3. Missing store executable falls back to install_path.
    input.store_executable = "MissingSub/Game.exe".into();
    assert_eq!(resolve_exe_start_dir(&input), Some(install));

    // 4. Missing install_path falls back to Proton pfx/drive_c for Wine games.
    input.install_path = Some(tmp.path().join("Gone"));
    assert_eq!(resolve_exe_start_dir(&input), Some(drive_c.clone()));

    // Native games do not fall back to Wine prefix.
    input.uses_wine = false;
    assert_eq!(resolve_exe_start_dir(&input), None);
}

#[test]
fn start_dir_handles_plain_wine_and_steam_proton_prefixes() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("PlainWine");
    let plain_c = plain.join("drive_c");
    std::fs::create_dir_all(&plain_c).unwrap();

    let input = ExeStartDirInput {
        uses_wine: true,
        wine_prefix: Some(plain),
        ..Default::default()
    };
    assert_eq!(resolve_exe_start_dir(&input), Some(plain_c));

    let steam_pfx = tmp.path().join("steamapps/compatdata/620/pfx");
    let steam_c = steam_pfx.join("drive_c");
    std::fs::create_dir_all(&steam_c).unwrap();

    let steam_input = ExeStartDirInput {
        uses_wine: true,
        steam_proton_prefix: Some(steam_pfx),
        ..Default::default()
    };
    assert_eq!(resolve_exe_start_dir(&steam_input), Some(steam_c));
}

#[test]
fn scan_filters_junk_and_prioritizes_loaders_and_store_default() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("Binaries/Win64")).unwrap();
    std::fs::create_dir_all(root.join("_CommonRedist/vcredist")).unwrap();
    std::fs::create_dir_all(root.join("a/b/c/d")).unwrap();

    let store_exe = root.join("GameLauncher.exe");
    std::fs::write(&store_exe, b"MZ").unwrap();
    std::fs::write(root.join("skse64_loader.exe"), b"MZ").unwrap();
    std::fs::write(root.join("unins000.exe"), b"MZ").unwrap();
    std::fs::write(root.join("UnityCrashHandler64.exe"), b"MZ").unwrap();
    std::fs::write(root.join("Binaries/Win64/Game-Win64-Shipping.exe"), b"MZ").unwrap();
    std::fs::write(root.join("_CommonRedist/vcredist/vc_redist.x64.exe"), b"MZ").unwrap();
    // Beyond depth 3.
    std::fs::write(root.join("a/b/c/d/too_deep.exe"), b"MZ").unwrap();

    let found = scan_game_executables(root, Some(&store_exe), InstallPlatform::Windows);
    let rels: Vec<&str> = found.iter().map(|c| c.relative.as_str()).collect();
    assert_eq!(
        rels,
        vec![
            "skse64_loader.exe",
            "Binaries/Win64/Game-Win64-Shipping.exe",
            "GameLauncher.exe",
        ]
    );
    assert!(!found[0].is_store_default);
    assert!(!found[1].is_store_default);
    assert!(found[2].is_store_default);
}
