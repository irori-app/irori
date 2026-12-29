use super::*;

#[test]
fn detects_steam_gamepad_ui() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |key: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_string())
        }
    };
    assert!(steam_gamepad_ui_from(env(&[(
        "XDG_CURRENT_DESKTOP",
        "gamescope"
    )])));
    assert!(steam_gamepad_ui_from(env(&[("SteamGamepadUI", "1")])));
    assert!(!steam_gamepad_ui_from(env(&[("SteamGamepadUI", "0")])));
    assert!(in_steam_game_mode_from(env(&[("SteamGamepadUI", "1")])));
    assert!(!in_steam_game_mode_from(env(&[("SteamGamepadUI", "0")])));
    assert!(!in_steam_game_mode_from(env(&[(
        "XDG_CURRENT_DESKTOP",
        "gamescope",
    )])));
    assert!(!steam_gamepad_ui_from(env(&[(
        "XDG_CURRENT_DESKTOP",
        "KDE"
    )])));
    assert!(!steam_gamepad_ui_from(env(&[])));

    // Standalone Irori session on gamescope is still a gamescope session
    // (no nested gamescope) but is not Steam's Game Mode.
    let standalone_gs = env(&[
        ("XDG_CURRENT_DESKTOP", "Irori:gamescope"),
        ("IRORI_SESSION", "1"),
    ]);
    assert!(standalone_session_from(standalone_gs));
    assert!(gamescope_session_from(standalone_gs));
    assert!(!steam_gamepad_ui_from(standalone_gs));
    assert!(!steam_gamepad_ui_with(
        env(&[("XDG_CURRENT_DESKTOP", "gamescope")]),
        true
    ));
    assert!(steam_gamepad_ui_from(env(&[
        ("XDG_CURRENT_DESKTOP", "gamescope"),
        ("IRORI_SESSION", "1"),
        ("SteamGamepadUI", "1"),
    ])));
}
#[test]
fn host_build_matrix() {
    for host in [
        HostPlatform::Linux,
        HostPlatform::Mac,
        HostPlatform::Windows,
    ] {
        assert!(host.supports(host.native()));
        assert!(host.supports(InstallPlatform::Windows));
        assert!(host.supports(InstallPlatform::Browser));
        assert!(!host.needs_wine(host.native()));
    }
    assert!(HostPlatform::Mac.needs_wine(InstallPlatform::Windows));
    assert!(HostPlatform::Linux.needs_wine(InstallPlatform::Windows));
    assert!(!HostPlatform::Windows.supports(InstallPlatform::Linux));
    assert!(!HostPlatform::Linux.supports(InstallPlatform::Mac));
    assert!(!HostPlatform::Mac.supports_wine(WineKind::Proton));
    assert!(!HostPlatform::Windows.supports_wine(WineKind::Wine));
}
#[test]
fn bundle_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Contents")).unwrap();
    let mut dict = plist::Dictionary::new();
    dict.insert(
        "CFBundleExecutable".into(),
        plist::Value::String("../outside".into()),
    );
    plist::Value::Dictionary(dict)
        .to_file_binary(dir.path().join("Contents/Info.plist"))
        .unwrap();
    assert!(
        bundle_executable(dir.path())
            .unwrap_err()
            .to_string()
            .contains("Invalid")
    );
}

#[test]
fn normalizes_windows_steam_paths() {
    assert_eq!(
        normalize_windows_steam_path("D:/Steam"),
        Some(r"D:\Steam".to_string())
    );
    assert_eq!(
        normalize_windows_steam_path("  \"D:/Games/Steam/\"  "),
        Some(r"D:\Games\Steam".to_string())
    );
    assert_eq!(normalize_windows_steam_path("D:"), Some(r"D:\".to_string()));
    assert_eq!(
        normalize_windows_steam_path("D:///"),
        Some(r"D:\".to_string())
    );
    assert_eq!(
        normalize_windows_steam_path(r"\\nas\Steam\"),
        Some(r"\\nas\Steam".to_string())
    );
    assert_eq!(normalize_windows_steam_path(""), None);
    assert_eq!(normalize_windows_steam_path("   "), None);
    assert_eq!(normalize_windows_steam_path("///"), None);
}

#[test]
fn selects_windows_steam_dir_with_registry_priority() {
    let env = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
    ];

    // HKCU forward-slash path with libraryfolders.vdf wins over default ProgramFiles.
    let picked = select_windows_steam_dir(
        &[Some("D:/Steam".to_string()), None, None],
        &env,
        |p| p == Path::new(r"D:\Steam") || p == Path::new(r"C:\Program Files (x86)\Steam"),
        |_| true,
        |_| true,
    );
    assert_eq!(picked, PathBuf::from(r"D:\Steam"));

    // Stale HKCU entry falls through to HKLM WOW6432Node entry that has Steam files.
    let picked = select_windows_steam_dir(
        &[
            Some(r"C:\OldSteam".to_string()),
            Some(r"E:\Steam\".to_string()),
            None,
        ],
        &env,
        |p| p == Path::new(r"E:\Steam"),
        |p| p == Path::new(r"E:\Steam"),
        |p| p == Path::new(r"E:\Steam"),
    );
    assert_eq!(picked, PathBuf::from(r"E:\Steam"));

    // Existing registry install beats non-existent fallback even before steamapps exists.
    let picked = select_windows_steam_dir(
        &[None, None, Some("F:/Steam".to_string())],
        &env,
        |_| false,
        |_| false,
        |p| p == Path::new(r"F:\Steam"),
    );
    assert_eq!(picked, PathBuf::from(r"F:\Steam"));

    // Empty registry falls back to existing ProgramFiles candidate.
    let picked = select_windows_steam_dir(
        &[None, Some("   ".to_string()), None],
        &env,
        |_| false,
        |_| false,
        |p| p == Path::new(r"C:\Program Files\Steam"),
    );
    assert_eq!(picked, PathBuf::from(r"C:\Program Files\Steam"));

    // Completely empty candidates fall back to Program Files (x86)\Steam.
    let picked =
        select_windows_steam_dir(&[None, None, None], &[], |_| false, |_| false, |_| false);
    assert_eq!(picked, PathBuf::from(r"C:\Program Files (x86)\Steam"));
}
