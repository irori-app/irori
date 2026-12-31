use super::*;
use irori_core::EventBus;
use irori_settings_schema::AppSettings;

#[test]
fn sideload_app_and_platform_round_trip_preserves_every_field() {
    for plat in [
        SideloadPlatform::Windows,
        SideloadPlatform::Linux,
        SideloadPlatform::Mac,
        SideloadPlatform::Browser,
    ] {
        assert_eq!(from_platform(to_platform(plat)), plat);
    }

    let app = SideloadApp {
        title: "Custom Game".into(),
        executable: Some(PathBuf::from("/games/custom/run.sh")),
        platform: SideloadPlatform::Linux,
        browser_url: Some("https://example.invalid".into()),
        custom_user_agent: Some("CustomUA/1.0".into()),
        launch_fullscreen: true,
        cover_art: Some("/art/cover.png".into()),
        background_art: Some("/art/hero.png".into()),
        icon_art: Some("/art/icon.png".into()),
        install_folder: Some(PathBuf::from("/games/custom")),
        launcher_args: "--fullscreen".into(),
        description: Some("A sideloaded game".into()),
        developer: Some("Indie Studio".into()),
        release_date: Some("2025-05-01".into()),
        genres: vec!["Action".into(), "RPG".into()],
        launch_link: Some("playnite://playnite/start/abc".into()),
        command: Some("./run.sh --fast".into()),
        flatpak_id: Some("org.prismlauncher.PrismLauncher".into()),
        ms_store_aumid: Some("Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into()),
        desktop_entry_id: Some("org.supertuxkart.SuperTuxKart.desktop".into()),
        terminal: true,
        try_exec: Some("supertuxkart".into()),
        track: SessionTrack::Process {
            query: "java".into(),
        },
        remote_path_hint: Some("~/Games/Custom/run.sh".into()),
    };
    assert_eq!(from_app(to_app(app.clone())), app);
}

#[tokio::test]
async fn sideload_port_crud_validation_scanning_and_prefix_detection() {
    let dir = tempfile::tempdir().unwrap();
    let store = SideloadStore::with_config_dir(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        dir.path().join("sideload-cfg"),
    );
    let port = new(store);

    // Validation rejects empty title.
    let invalid = SideloadApp {
        title: "   ".into(),
        platform: SideloadPlatform::Browser,
        browser_url: Some("https://example.invalid".into()),
        ..Default::default()
    };
    assert!(port.validate_app(&invalid).is_err());

    // Add, read, edit, and remove a browser app.
    let app = SideloadApp {
        title: "Web Arcade".into(),
        platform: SideloadPlatform::Browser,
        browser_url: Some("https://example.invalid/play".into()),
        launch_fullscreen: true,
        ..Default::default()
    };
    port.validate_app(&app).unwrap();
    let id = port.add_app(app.clone()).await.unwrap();
    let stored = port.app(&id.app_name).expect("added app readable");
    assert_eq!(stored.title, "Web Arcade");
    assert!(stored.launch_fullscreen);
    assert!(port.game(&id.app_name).is_some());

    let mut edited = stored;
    edited.title = "Web Arcade DX".into();
    port.edit_app(&id.app_name, edited).await.unwrap();
    assert_eq!(port.app(&id.app_name).unwrap().title, "Web Arcade DX");

    port.remove_app(&id.app_name, false).await.unwrap();
    assert!(port.app(&id.app_name).is_none());

    // Folder scan and prefix snapshot / executable detection.
    let game_root = dir.path().join("scan-root");
    let exe_path = game_root.join("MyGame/MyGame.exe");
    std::fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
    std::fs::write(&exe_path, b"MZ").unwrap();
    let scanned = port.scan_folder(&game_root);
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].executable, exe_path);
    assert_eq!(scanned[0].platform, SideloadPlatform::Windows);

    let prefix = dir.path().join("prefix");
    let prog_files = prefix.join("drive_c/Program Files/CoolGame");
    std::fs::create_dir_all(prefix.join("drive_c/Program Files")).unwrap();
    let before = port.capture_prefix_snapshot(&prefix, None);
    let installer = dir.path().join("setup_coolgame.exe");
    std::fs::write(&installer, b"MZ").unwrap();
    assert_eq!(
        port.detect_installed_executables(&prefix, "Cool Game", &installer, None, &before),
        DetectionOutcome::None
    );

    std::fs::create_dir_all(&prog_files).unwrap();
    let installed_exe = prog_files.join("CoolGame.exe");
    std::fs::write(&installed_exe, b"MZ").unwrap();
    match port.detect_installed_executables(&prefix, "Cool Game", &installer, None, &before) {
        DetectionOutcome::Picked(c) => assert_eq!(c.executable, installed_exe),
        other => panic!("expected Picked(CoolGame.exe), got {other:?}"),
    }
}
