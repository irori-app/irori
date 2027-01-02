use super::*;
use irori_core::{WineKind, WineLaunch};

#[test]
fn galaxy_unlocks_count_before_gog_knows_them() {
    let achievement = |id: &str, key: &str, at: Option<&str>| irori_core::Achievement {
        id: id.into(),
        key: key.into(),
        unlocked_at: at.map(String::from),
        ..Default::default()
    };
    let mut list = vec![
        achievement("1", "first", None),
        achievement("2", "second", None),
        achievement("3", "third", Some("2024-01-01T00:00:00Z")),
        achievement("4", "fourth", None),
    ];
    let live = HashMap::from([
        (
            "1".to_string(),
            Some("2026-05-01T12:00:00+00:00".to_string()),
        ),
        ("second".to_string(), None),
        (
            "3".to_string(),
            Some("2026-05-01T12:00:00+00:00".to_string()),
        ),
    ]);
    merge_live_unlocks(&mut list, &live);
    let at: Vec<Option<&str>> = list.iter().map(|a| a.unlocked_at.as_deref()).collect();
    assert_eq!(
        at,
        [
            Some("2026-05-01T12:00:00+00:00"),
            Some(""),
            Some("2024-01-01T00:00:00Z"),
            None
        ],
        "by id or key; GOG's own answer stands"
    );
}

#[test]
fn builds_task_commands() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("Bin/x64")).unwrap();
    std::fs::write(d.path().join("Bin/x64/Game.exe"), b"MZ").unwrap();
    let info: GameInfoFile = serde_json::from_str(
        r#"{"name": "G", "playTasks": [
            {"type": "FileTask", "path": "bin\\X64\\game.exe", "isPrimary": true,
             "arguments": "-path \"C:\\a b\" -x", "workingDir": "bin\\x64"},
            {"type": "FileTask", "path": "cfg.exe", "arguments": ["-a", "b c"]}]}"#,
    )
    .unwrap();
    let t = task_command(d.path(), InstallPlatform::Windows, Some(&info), None).unwrap();
    assert_eq!(
        std::fs::canonicalize(t.exe).unwrap(),
        std::fs::canonicalize(d.path().join("Bin/x64/Game.exe")).unwrap()
    );
    assert_eq!(
        t.args,
        [
            "-path",
            if cfg!(windows) { r"C:\a b" } else { "C:/a b" },
            "-x"
        ]
    );
    assert_eq!(
        std::fs::canonicalize(t.cwd).unwrap(),
        std::fs::canonicalize(d.path().join("Bin/x64")).unwrap()
    );
    let t = task_command(d.path(), InstallPlatform::Windows, Some(&info), Some(1)).unwrap();
    assert_eq!(t.exe, d.path().join("cfg.exe"));
    assert_eq!(t.args, ["-a", "b c"]);
    let t = task_command(d.path(), InstallPlatform::Linux, None, None).unwrap();
    assert_eq!(t.exe, d.path().join("start.sh"));
    assert!(task_command(d.path(), InstallPlatform::Windows, None, None).is_err());

    assert_eq!(
        split_option(false, "--prefer-task 3 -dx11"),
        (Some(3), vec!["-dx11".to_string()])
    );
    assert_eq!(
        split_option(false, "-safe"),
        (None, vec!["-safe".to_string()])
    );
    assert_eq!(
        split_option(true, r"--prefer-task 1 -saves C:\Users\me\saves"),
        (
            Some(1),
            vec!["-saves".to_string(), r"C:\Users\me\saves".into()]
        )
    );
}

#[test]
fn wraps_wine_commands() {
    let t = TaskCommand {
        exe: "/g/game.exe".into(),
        args: vec!["-x".into()],
        cwd: "/g".into(),
    };
    let env = LaunchEnvironment {
        without_wine: false,
        env: BTreeMap::new(),
        env_remove: Vec::new(),
        wrappers: vec![vec!["gamemoderun".into()]],
        wine: Some(WineLaunch {
            bin: "/p/GE-Proton9-20/proton".into(),
            build_bin: "/p/GE-Proton9-20/proton".into(),
            kind: WineKind::Proton,
            prefix: "/pfx".into(),
            uses_umu: false,
            proton_verb: "waitforexitandrun",
        }),
    };
    let c = build_command(&t, &["-user".into()], &env, true, BTreeMap::new()).unwrap();
    assert_eq!(c.program, PathBuf::from("gamemoderun"));
    let args: Vec<String> = c
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "/p/GE-Proton9-20/proton",
            "waitforexitandrun",
            "/g/game.exe",
            "-x",
            "-user"
        ]
    );
    let native = build_command(
        &t,
        &[],
        &LaunchEnvironment::default(),
        false,
        BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(native.program, PathBuf::from("/g/game.exe"));
    assert!(
        build_command(
            &t,
            &[],
            &LaunchEnvironment::default(),
            true,
            BTreeMap::new()
        )
        .is_err()
    );
}

#[test]
fn launch_options_from_tasks() {
    let info: GameInfoFile = serde_json::from_str(
        r#"{"name": "Witcher", "playTasks": [
            {"type": "FileTask", "path": "w.exe", "isPrimary": true},
            {"type": "FileTask", "path": "manual.pdf", "category": "document", "name": "Manual"},
            {"type": "URLTask", "link": "https://x", "name": "Site"},
            {"type": "FileTask", "path": "cfg.exe", "name": "Config"},
            {"type": "FileTask", "path": "h.exe", "name": "Hidden", "isHidden": true}]}"#,
    )
    .unwrap();
    let o = launch_options_from_info(&info);
    assert_eq!(
        o,
        vec![
            LaunchOption::Basic {
                name: "Witcher".into(),
                parameters: "--prefer-task 0".into()
            },
            LaunchOption::Basic {
                name: "Config".into(),
                parameters: "--prefer-task 3".into()
            },
        ]
    );
    let single: GameInfoFile =
        serde_json::from_str(r#"{"playTasks": [{"type": "FileTask", "path": "a.exe"}]}"#).unwrap();
    assert!(launch_options_from_info(&single).is_empty());
}

#[test]
fn redmod_selection() {
    let d = tempfile::tempdir().unwrap();
    for m in ["b", "A", "nomod"] {
        std::fs::create_dir_all(d.path().join("mods").join(m)).unwrap();
    }
    std::fs::write(d.path().join("mods/b/info.json"), "{}").unwrap();
    std::fs::write(d.path().join("mods/A/info.json"), "{}").unwrap();
    let avail = available_mods(d.path());
    assert_eq!(avail, vec!["A", "b"]);
    assert_eq!(mods_to_load(&avail, &[]), vec!["A", "b"]);
    assert_eq!(
        mods_to_load(&avail, &["b".into(), "gone".into()]),
        vec!["b"]
    );
}

#[test]
fn identity_defaults() {
    let e = identity_env("1");
    assert!(e.contains(&("STORE", "gog".to_string())));
    assert!(e.contains(&("GAMEID", "umu-0".to_string())));
}

#[tokio::test]
async fn galaxy_handoff_delegates_launch_skips_comet_and_playtime_and_tracks_folder() {
    use irori_core::{EventBus, Store as _};
    use irori_settings_schema::{AppSettings, GameSettings, GogLaunchMode};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("WDC");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(
        game_dir.join("goggame-1487652667.info"),
        r#"{"gameId":"1487652667","rootGameId":"1487652667","name":"TWD","playTasks":[{"type":"FileTask","path":"WDC.exe","isPrimary":true}]}"#,
    )
    .unwrap();
    let log_file = tmp.path().join("game.log");
    std::fs::write(&log_file, "").unwrap();

    let client_exe = PathBuf::from(r"C:\Program Files (x86)\GOG Galaxy\GalaxyClient.exe");
    let store = GogStore::with_recorded_galaxy(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        crate::GogPaths::under(&tmp.path().join("store")),
        client_exe.clone(),
    );
    store
        .put_record(InstalledRecord {
            app_name: "1487652667".into(),
            platform: InstallPlatform::Windows,
            install_path: game_dir.to_string_lossy().into_owned(),
            imported_from_galaxy: true,
            ..Default::default()
        })
        .await
        .unwrap();

    // Auto defaults to direct when global gog_launch_via_galaxy is false.
    let direct_settings = GameSettings::default();
    assert!(
        !store
            .delegates_launch("1487652667", &direct_settings, false)
            .await
    );
    assert!(store.can_delegate_launch("1487652667").await);

    // Explicit per-game Galaxy mode delegates to GalaxyClient.exe.
    let galaxy_settings = GameSettings {
        gog_launch_mode: GogLaunchMode::Galaxy,
        ..Default::default()
    };
    assert!(
        store
            .delegates_launch("1487652667", &galaxy_settings, false)
            .await
    );
    assert!(
        !store
            .delegates_launch("1487652667", &galaxy_settings, true)
            .await
    );

    let plan = store
        .launch(
            "1487652667",
            &LaunchRequest {
                settings: galaxy_settings,
                environment: LaunchEnvironment::default(),
                option: None,
                extra_args: Vec::new(),
                offline: false,
                skip_version_check: false,
                log_file: log_file.clone(),
            },
            OpContext::detached(),
        )
        .await
        .unwrap();

    assert!(plan.watch.is_some());
    assert!(!plan.track_wineserver);
    let opened = store.recorded_galaxy_commands();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].program, client_exe);
    assert_eq!(
        opened[0].args,
        vec!["/command=runGame", "/gameId=1487652667"]
    );
    assert_eq!(
        opened[0].raw_args,
        vec![std::ffi::OsString::from(format!(
            "/path={}",
            irori_core::cmd_spec::windows_arg(&game_dir.to_string_lossy())
        ))]
    );
    let logged = std::fs::read_to_string(&log_file).unwrap();
    assert!(logged.contains("Handed to GOG Galaxy:"));
    assert!(!store.galaxy_reports("1487652667").await);

    // after_exit must clear the delegated marker without queueing GOG playtime.
    store.after_exit("1487652667", 600).await.unwrap();
    assert!(!store.paths().playtime_queue_file().exists());
}

/// With Galaxy already running, `GalaxyClient.exe` passes `runGame` to it and
/// exits with `-1` although the game starts: that must not fail the launch.
#[cfg(unix)]
#[tokio::test]
async fn galaxy_handoff_survives_client_exiting_with_error_status() {
    use irori_core::{EventBus, Store as _};
    use irori_settings_schema::{AppSettings, GameSettings, GogLaunchMode};
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("WDC");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(
        game_dir.join("goggame-1487652667.info"),
        r#"{"gameId":"1487652667","rootGameId":"1487652667","name":"TWD","playTasks":[{"type":"FileTask","path":"WDC.exe","isPrimary":true}]}"#,
    )
    .unwrap();
    let log_file = tmp.path().join("game.log");
    std::fs::write(&log_file, "").unwrap();
    let client_exe = tmp.path().join("GalaxyClient");
    std::fs::write(&client_exe, "#!/bin/sh\nexit 255\n").unwrap();
    std::fs::set_permissions(&client_exe, std::fs::Permissions::from_mode(0o755)).unwrap();

    let store = GogStore::with_paths(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        crate::GogPaths::under(&tmp.path().join("store")),
    );
    *store.galaxy_client_override.lock() = Some(client_exe);
    store
        .put_record(InstalledRecord {
            app_name: "1487652667".into(),
            platform: InstallPlatform::Windows,
            install_path: game_dir.to_string_lossy().into_owned(),
            imported_from_galaxy: true,
            ..Default::default()
        })
        .await
        .unwrap();

    let plan = store
        .launch(
            "1487652667",
            &LaunchRequest {
                settings: GameSettings {
                    gog_launch_mode: GogLaunchMode::Galaxy,
                    ..Default::default()
                },
                environment: LaunchEnvironment::default(),
                option: None,
                extra_args: Vec::new(),
                offline: false,
                skip_version_check: false,
                log_file: log_file.clone(),
            },
            OpContext::detached(),
        )
        .await
        .unwrap();

    assert!(plan.watch.is_some(), "the game's folder is still followed");
    let logged = std::fs::read_to_string(&log_file).unwrap();
    assert!(logged.contains("Handed to GOG Galaxy:"), "{logged}");
    assert!(logged.contains("exited at once"), "{logged}");
}
