use super::*;

fn absolute(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{path}")
    } else {
        path.to_owned()
    }
}

fn windows_app() -> SideloadApp {
    SideloadApp {
        title: "  Game  ".into(),
        executable: Some(absolute("/games/Game/game.exe").into()),
        platform: SideloadPlatform::Windows,
        browser_url: Some("example.com".into()),
        custom_user_agent: Some("UA".into()),
        launch_fullscreen: true,
        cover_art: Some(absolute("/art/cover.png")),
        background_art: Some(" ".into()),
        ..Default::default()
    }
}

#[test]
fn ids_are_short_and_distinct() {
    let a = generate_app_name();
    let b = generate_app_name();
    assert_eq!(a.len(), 22);
    assert_ne!(a, b);
    assert!(
        a.chars()
            .all(|c| c.is_ascii_alphanumeric() && !"0OIl".contains(c))
    );
}

#[test]
fn normalizes_executable_apps() {
    let app = windows_app().normalized().unwrap();
    assert_eq!(app.title, "Game");
    assert!(app.browser_url.is_none());
    assert!(app.custom_user_agent.is_none());
    assert!(!app.launch_fullscreen);
    assert!(app.background_art.is_none());
    assert_eq!(
        app.install_dir(),
        Some(PathBuf::from(absolute("/games/Game")))
    );

    let mut relative = windows_app();
    relative.executable = Some("game.exe".into());
    assert!(relative.normalized().is_err());
    let mut missing = windows_app();
    missing.executable = None;
    assert!(missing.normalized().is_err());
    let mut untitled = windows_app();
    untitled.title = " ".into();
    assert!(untitled.normalized().is_err());
}

#[test]
fn normalizes_apps_another_launcher_starts() {
    let app = SideloadApp {
        title: "Hades".into(),
        platform: SideloadPlatform::Windows,
        launch_link: Some(" playnite://playnite/start/abc ".into()),
        install_folder: Some(absolute("/games/Hades").into()),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(
        app.launch_link.as_deref(),
        Some("playnite://playnite/start/abc")
    );
    assert!(app.executable.is_none());
    assert_eq!(
        app.presence_path(),
        Some(Path::new(&absolute("/games/Hades")))
    );
    assert_eq!(
        StoredApp {
            app_name: "p".into(),
            prefix_name: None,
            app: app.clone(),
        }
        .to_game_info(true)
        .install
        .unwrap()
        .install_path,
        absolute("/games/Hades")
    );

    let mut no_folder = app.clone();
    no_folder.install_folder = None;
    assert!(no_folder.normalized().is_err());
    let mut web = app.clone();
    web.launch_link = Some("https://example.com/".into());
    assert!(web.normalized().is_err());
    let mut linux = app;
    linux.platform = SideloadPlatform::Linux;
    assert!(linux.normalized().is_err());
}

#[test]
fn normalizes_games_started_by_a_command() {
    let folder = absolute("/games/Celeste");
    let app = SideloadApp {
        title: "Celeste".into(),
        platform: SideloadPlatform::Linux,
        command: Some("  flatpak run com.example.Celeste --fullscreen ".into()),
        install_folder: Some(folder.clone().into()),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(
        app.command.as_deref(),
        Some("flatpak run com.example.Celeste --fullscreen")
    );
    assert!(app.executable.is_none());
    assert_eq!(app.presence_path(), Some(Path::new(&folder)));
    let (program, args) = app.command_line().unwrap();
    assert_eq!(program, PathBuf::from("flatpak"));
    assert_eq!(args, ["run", "com.example.Celeste", "--fullscreen"]);

    // A command works even with neither folder nor executable (cwd defaults to $HOME).
    let mut no_folder = app.clone();
    no_folder.install_folder = None;
    let normalized_cmd = no_folder.clone().normalized().unwrap();
    assert!(normalized_cmd.presence_path().is_none());
    let mut with_program = no_folder.clone();
    with_program.executable = Some(absolute("/games/Celeste/Celeste").into());
    assert!(with_program.normalized().is_ok());
    // Only Linux and macOS games start by a command.
    let mut windows = app.clone();
    windows.platform = SideloadPlatform::Windows;
    assert!(windows.normalized().is_err());
    for bad in ["run \"unclosed", "./relative.sh", "'it''s"] {
        let mut broken = app.clone();
        broken.command = Some(bad.into());
        assert!(broken.normalized().is_err(), "{bad}");
    }
    // Single quotes are POSIX shell syntax, which Windows' rules don't read.
    if cfg!(unix) {
        let mut quoted = app.clone();
        quoted.command = Some("'/opt/My Game/start' --x 'it'\\''s'".into());
        assert!(quoted.normalized().is_ok());
    }
}

#[test]
fn normalizes_browser_apps() {
    let app = SideloadApp {
        title: "Web".into(),
        platform: SideloadPlatform::Browser,
        browser_url: Some(" play.example.com/game ".into()),
        executable: Some("/x".into()),
        custom_user_agent: Some("".into()),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(
        app.browser_url.as_deref(),
        Some("https://play.example.com/game")
    );
    assert!(app.executable.is_none());
    assert!(app.custom_user_agent.is_none());

    assert_eq!(normalize_url("http://a.b").unwrap(), "http://a.b/");
    assert!(normalize_url("ftp://a.b").is_err());
    assert!(normalize_url("https://").is_err());
    let no_url = SideloadApp {
        title: "Web".into(),
        platform: SideloadPlatform::Browser,
        ..Default::default()
    };
    assert!(no_url.normalized().is_err());
}

#[test]
fn art_paths_become_file_urls() {
    assert_eq!(
        art_url(&absolute("/a b/c.png")),
        if cfg!(windows) {
            "file:///C:/a%20b/c.png"
        } else {
            "file:///a%20b/c.png"
        }
    );
    assert_eq!(art_url("https://x/y.jpg"), "https://x/y.jpg");
    assert_eq!(art_url("file:///z.png"), "file:///z.png");
}

#[test]
fn maps_to_game_info() {
    let stored = StoredApp {
        app_name: "abc".into(),
        prefix_name: None,
        app: windows_app().normalized().unwrap(),
    };
    // A program that is gone leaves the app listed, not installed.
    assert!(!stored.to_game_info(false).is_installed);
    let g = stored.to_game_info(true);
    assert_eq!(g.runner, Some(Runner::Sideload));
    assert_eq!(g.app_name, "abc");
    assert_eq!(g.sort_title, "game");
    assert!(g.is_installed);
    assert!(g.can_run_offline);
    assert_eq!(
        g.art_cover.as_deref(),
        Some(if cfg!(windows) {
            "file:///C:/art/cover.png"
        } else {
            "file:///art/cover.png"
        })
    );
    assert!(g.art_square.is_none());
    assert_eq!(g.folder_name.as_deref(), Some("Game"));
    let install = g.install.unwrap();
    assert_eq!(install.executable, absolute("/games/Game/game.exe"));
    assert_eq!(
        Path::new(&install.install_path),
        Path::new(&absolute("/games/Game"))
    );
    assert_eq!(install.platform, InstallPlatform::Windows);

    let web = StoredApp {
        app_name: "w".into(),
        prefix_name: None,
        app: SideloadApp {
            title: "Web".into(),
            platform: SideloadPlatform::Browser,
            browser_url: Some("https://x.org/".into()),
            launch_fullscreen: true,
            background_art: Some("https://x.org/bg.png".into()),
            ..Default::default()
        },
    }
    .to_game_info(false);
    assert!(web.is_installed);
    assert!(!web.can_run_offline);
    assert!(web.launch_full_screen);
    assert_eq!(web.browser_url.as_deref(), Some("https://x.org/"));
    assert_eq!(web.cover_art(), Some("https://x.org/bg.png"));
    assert_eq!(web.install.unwrap().platform, InstallPlatform::Browser);
}

#[test]
fn library_file_roundtrip() {
    let file = LibraryFile {
        version: LIBRARY_VERSION,
        apps: vec![StoredApp {
            app_name: "id1".into(),
            prefix_name: None,
            app: windows_app().normalized().unwrap(),
        }],
    };
    let json = serde_json::to_string(&file).unwrap();
    assert!(json.contains("\"app_name\":\"id1\""));
    assert!(json.contains("\"platform\":\"windows\""));
    let back: LibraryFile = serde_json::from_str(&json).unwrap();
    assert_eq!(back.apps, file.apps);
}

#[test]
fn normalizes_flatpak_apps_and_session_tracking() {
    let app = SideloadApp {
        title: " Prism Launcher ".into(),
        platform: SideloadPlatform::Linux,
        flatpak_id: Some(" org.prismlauncher.PrismLauncher ".into()),
        executable: Some(absolute("/ignored/file").into()),
        install_folder: Some(absolute("/ignored/dir").into()),
        command: Some("ignored".into()),
        track: SessionTrack::Process {
            query: " java ".into(),
        },
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(
        app.flatpak_id.as_deref(),
        Some("org.prismlauncher.PrismLauncher")
    );
    assert!(app.executable.is_none());
    assert!(app.install_folder.is_none());
    assert!(app.command.is_none());
    assert_eq!(
        app.track,
        SessionTrack::Process {
            query: "java".into()
        }
    );

    let mut invalid_id = app.clone();
    invalid_id.flatpak_id = Some("--bad".into());
    assert!(invalid_id.normalized().is_err());

    let mut wrong_platform = app.clone();
    wrong_platform.platform = SideloadPlatform::Windows;
    assert!(wrong_platform.normalized().is_err());

    let mut short_proc = app.clone();
    short_proc.track = SessionTrack::Process { query: "ja".into() };
    assert!(short_proc.normalized().is_err());

    let mut rel_folder = app;
    rel_folder.track = SessionTrack::Folder {
        folder: PathBuf::from("relative/dir"),
    };
    assert!(rel_folder.normalized().is_err());
}

#[test]
fn normalizes_ms_store_apps_and_roundtrips_through_game_info() {
    let dir = absolute("/games/Minecraft");
    let app = SideloadApp {
        title: " Minecraft ".into(),
        platform: SideloadPlatform::Windows,
        ms_store_aumid: Some(" Microsoft.MinecraftUWP_8wekyb3d8bbwe!App ".into()),
        install_folder: Some(dir.into()),
        executable: Some(PathBuf::from("Minecraft.Windows.exe")),
        launcher_args: "--ignored".into(),
        track: SessionTrack::Process {
            query: "Minecraft.Windows".into(),
        },
        ..Default::default()
    }
    .normalized()
    .unwrap();
    assert_eq!(
        app.ms_store_aumid.as_deref(),
        Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App")
    );
    assert!(app.launcher_args.is_empty());
    assert!(app.presence_path().is_none());

    let stored = StoredApp {
        app_name: "ms-mc".into(),
        prefix_name: None,
        app: app.clone(),
    };
    let (info, explicit, extras) = stored.clone().into_game_info_and_extras(true);
    assert_eq!(
        info.ms_store_aumid.as_deref(),
        Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App")
    );
    let back = StoredApp::from_game_info(&info, explicit, extras.as_deref());
    assert_eq!(back, stored);

    let mut invalid_aumid = app.clone();
    invalid_aumid.ms_store_aumid = Some("bad aumid!App".into());
    assert!(invalid_aumid.normalized().is_err());

    let mut wrong_platform = app;
    wrong_platform.platform = SideloadPlatform::Linux;
    assert!(wrong_platform.normalized().is_err());
}

#[test]
fn stored_app_roundtrips_through_game_info_and_extras() {
    let cases = vec![
        StoredApp {
            app_name: "win1".into(),
            prefix_name: Some("OrigTitle".into()),
            app: windows_app().normalized().unwrap(),
        },
        StoredApp {
            app_name: "lin1".into(),
            prefix_name: None,
            app: SideloadApp {
                title: "Native".into(),
                executable: Some(PathBuf::from("/opt/game/run.sh")),
                platform: SideloadPlatform::Linux,
                cover_art: Some("/opt/game/cover.png".into()),
                background_art: Some("~/hero.png".into()),
                install_folder: Some(PathBuf::from("/opt/game")),
                launcher_args: "--fullscreen".into(),
                description: Some("Long description".into()),
                developer: Some("Studio".into()),
                release_date: Some("2025-01-01".into()),
                genres: vec!["Action".into(), "RPG".into()],
                command: Some("./run.sh --hd".into()),
                ..Default::default()
            },
        },
        StoredApp {
            app_name: "web1".into(),
            prefix_name: None,
            app: SideloadApp {
                title: "Web".into(),
                platform: SideloadPlatform::Browser,
                browser_url: Some("https://example.org/".into()),
                custom_user_agent: Some("CustomUA".into()),
                launch_fullscreen: true,
                background_art: Some("https://example.org/bg.png".into()),
                ..Default::default()
            },
        },
    ];
    for original in cases {
        let (game, explicit, extras) = original.clone().into_game_info_and_extras(true);
        let recovered = StoredApp::from_game_info(&game, explicit, extras.as_deref());
        assert_eq!(recovered, original);
    }
}

#[test]
fn explicit_install_folder_matching_executable_dir_allocates_no_app_extras() {
    let native = |path: &str| {
        let abs = absolute(path);
        if cfg!(windows) {
            abs.replace('/', "\\")
        } else {
            abs
        }
    };
    let original = StoredApp {
        app_name: "pgo000001".into(),
        prefix_name: None,
        app: SideloadApp {
            title: "Training Game 0001".into(),
            executable: Some(PathBuf::from(native("/games/seed/game.sh"))),
            platform: SideloadPlatform::Linux,
            cover_art: Some(native("/art/cover-0001.png")),
            background_art: Some(native("/art/hero-01.png")),
            install_folder: Some(PathBuf::from(native("/games/seed"))),
            launcher_args: String::new(),
            description: Some("Desc".into()),
            developer: Some("Studio".into()),
            release_date: Some("2025-01-01".into()),
            genres: vec!["Action".into()],
            ..Default::default()
        },
    };
    let (game, explicit, extras) = original.clone().into_game_info_and_extras(true);
    assert!(explicit);
    assert!(
        extras.is_none(),
        "explicit install_folder matching install_path must not allocate AppExtras"
    );
    let recovered = StoredApp::from_game_info(&game, explicit, extras.as_deref());
    assert_eq!(recovered, original);
}

#[test]
fn explicit_file_url_cover_art_roundtrips_losslessly() {
    let original = StoredApp {
        app_name: "file-art".into(),
        prefix_name: None,
        app: SideloadApp {
            title: "File Art".into(),
            executable: Some(PathBuf::from(absolute("/games/a/run.sh"))),
            platform: SideloadPlatform::Linux,
            cover_art: Some("file:///tmp/cover.png".into()),
            ..Default::default()
        },
    };
    let (game, explicit, extras) = original.clone().into_game_info_and_extras(true);
    let recovered = StoredApp::from_game_info(&game, explicit, extras.as_deref());
    assert_eq!(recovered, original);
}

#[cfg(unix)]
#[test]
fn non_utf8_install_folder_is_preserved_losslessly_in_extras() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    let raw_dir = PathBuf::from(OsString::from_vec(b"/games/caf\xff".to_vec()));
    let original = StoredApp {
        app_name: "non-utf8".into(),
        prefix_name: None,
        app: SideloadApp {
            title: "Non UTF8".into(),
            executable: Some(PathBuf::from("/games/a/run.sh")),
            platform: SideloadPlatform::Linux,
            install_folder: Some(raw_dir.clone()),
            ..Default::default()
        },
    };
    let (game, explicit, extras) = original.clone().into_game_info_and_extras(true);
    assert!(!explicit);
    assert_eq!(
        extras.as_deref().and_then(|e| e.install_folder.as_ref()),
        Some(&raw_dir)
    );
    let recovered = StoredApp::from_game_info(&game, explicit, extras.as_deref());
    assert_eq!(recovered, original);
}

#[test]
fn reconcile_install_folder_tracks_executable_directory_changes() {
    let old_flat = PathBuf::from(absolute("/games/OldGame"));
    let old_flat_exe = old_flat.join("game.exe");
    let new_flat = PathBuf::from(absolute("/moved/NewGame"));
    let new_flat_exe = new_flat.join("game.exe");

    // Flat move clears redundant explicit `install_folder` so `install_dir()` follows `new_exe`.
    assert_eq!(
        reconcile_install_folder(
            Some(&old_flat_exe),
            Some(&new_flat_exe),
            Some(&old_flat),
            false
        ),
        None
    );

    // `keep_explicit = true` (e.g. launch_link apps) sets the new folder explicitly.
    assert_eq!(
        reconcile_install_folder(
            Some(&old_flat_exe),
            Some(&new_flat_exe),
            Some(&old_flat),
            true
        ),
        Some(new_flat.clone())
    );

    // Changing to another executable inside the same install folder keeps `old_install_folder`.
    let inside_sub = old_flat.join("bin/launcher.exe");
    assert_eq!(
        reconcile_install_folder(
            Some(&old_flat_exe),
            Some(&inside_sub),
            Some(&old_flat),
            false
        ),
        Some(old_flat.clone())
    );

    // Sibling folder with shared prefix name (`OldGame2` vs `OldGame`) is NOT inside `OldGame`.
    let sibling_exe = PathBuf::from(absolute("/games/OldGame2/game.exe"));
    assert_eq!(
        reconcile_install_folder(
            Some(&old_flat_exe),
            Some(&sibling_exe),
            Some(&old_flat),
            false
        ),
        None
    );

    // Nested executable preserves relative subfolder when re-rooting.
    let old_root = PathBuf::from(absolute("/games/UnrealOld"));
    let old_nested = old_root.join("Binaries/Win64/Game.exe");
    let new_root = PathBuf::from(absolute("/drive2/UnrealNew"));
    let new_nested = new_root.join("Binaries/Win64/GameDX12.exe");
    assert_eq!(
        reconcile_install_folder(Some(&old_nested), Some(&new_nested), Some(&old_root), false),
        Some(new_root)
    );

    // Never collapses `install_folder` to a bare filesystem/drive root.
    let shallow_nested = PathBuf::from(absolute("/Binaries/Win64/Game.exe"));
    assert_eq!(
        reconcile_install_folder(
            Some(&old_nested),
            Some(&shallow_nested),
            Some(&old_root),
            false
        ),
        None
    );

    // When no explicit `install_folder` was set, stay `None`.
    assert_eq!(
        reconcile_install_folder(Some(&old_flat_exe), Some(&new_flat_exe), None, false),
        None
    );

    // On Windows, case differences inside the same folder still count as inside.
    if cfg!(windows) {
        let upper = PathBuf::from(r"C:\Games\OldGame");
        let lower_exe = PathBuf::from(r"c:/games/oldgame/bin/other.exe");
        assert_eq!(
            reconcile_install_folder(Some(&old_flat_exe), Some(&lower_exe), Some(&upper), false),
            Some(upper)
        );
    }
}
