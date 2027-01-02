#![cfg(test)]

use std::path::Path;
use std::sync::Arc;

#[cfg(unix)]
use irori_core::{GameInfo, InstallPlatform, Runner};
use irori_services::Backend;

use crate::PrefixServiceExt as _;
#[cfg(unix)]
use crate::test_support::StubStore;
use crate::test_support::init_test_paths as isolate_paths;

#[cfg(target_os = "linux")]
fn list_store(
    runner: Runner,
    pairs: &[(&str, &str)],
) -> Arc<dyn irori_core::Store<irori_settings_schema::GameSettings>> {
    let games = pairs
        .iter()
        .map(|(app, title)| {
            GameInfo {
                runner: Some(runner.clone()),
                app_name: (*app).into(),
                title: (*title).into(),
                ..Default::default()
            }
            .finalize()
        })
        .collect();
    Arc::new(StubStore::new(runner, games))
}

const MENU_SCRIPT: &str = r#"
name: Test Game
game_slug: test-game
version: Local
slug: test-game-local
runner: linux
script:
  game:
    exe: $GAMEDIR/lang.cfg
  installer:
  - input_menu:
      id: lang
      description: Choose the language
      options:
      - en: English
      - de: Deutsch
      preselect: en
  - write_file:
      file: $GAMEDIR/lang.cfg
      content: lang=$INPUT_lang
"#;

fn script_install(game_dir: &Path) -> crate::ScriptInstall {
    let script = irori_scripts::Script::parse(MENU_SCRIPT).unwrap();
    let ctx = crate::scripts::script_context(&Default::default(), &script, game_dir);
    let approvals = irori_scripts::Approvals::all(&irori_scripts::consent(&script, &ctx));
    crate::ScriptInstall {
        script: Arc::new(script),
        game_dir: game_dir.to_path_buf(),
        approvals,
        picked: Default::default(),
        source_url: Some("file:///scripts/test-game.yml".into()),
        resolution: None,
        sandbox: Default::default(),
    }
}

#[test]
fn script_installs_ask_the_ui_and_produce_a_library_entry() {
    use futures::StreamExt as _;
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("test-game");
    let mut run = b.start_script_install(script_install(&game_dir));
    let rt = b.runtime();
    match rt.block_on(run.prompts.next()) {
        Some(crate::ScriptPrompt::Menu { request, reply }) => {
            assert_eq!(request.preselect.as_deref(), Some("en"));
            reply.send(Some("de".into())).unwrap();
        }
        other => panic!("expected the language menu, got {other:?}"),
    }
    let outcome = rt.block_on(run.result).unwrap().unwrap();
    assert_eq!(
        std::fs::read_to_string(game_dir.join("lang.cfg")).unwrap(),
        "lang=de"
    );
    let progress = run.progress.lock().clone();
    assert_eq!(progress.step.map(|s| (s.number, s.total)), Some((2, 2)));
    assert!(progress.wine.is_none(), "a Linux script uses no Wine");
    assert!(run.log_file.is_file());

    let game =
        crate::scripts::script_game(&outcome, &game_dir, None, None, Default::default()).unwrap();
    assert!(matches!(
        game.entry,
        crate::scripts::ScriptLibraryEntry::App { windows: false, .. }
    ));
    let record = game
        .settings
        .iter()
        .find(|(k, _)| *k == "iroriLutrisScript")
        .map(|(_, v)| v.clone())
        .unwrap();
    assert_eq!(record["slug"], "test-game");
    assert_eq!(record["sourceUrl"], "file:///scripts/test-game.yml");
}

#[test]
fn unanswered_script_questions_cancel_and_roll_back() {
    use futures::StreamExt as _;
    isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let game_dir = tmp.path().join("test-game");
    let mut run = b.start_script_install(script_install(&game_dir));
    let rt = b.runtime();
    // The window closed the question: its reply sender is dropped.
    drop(rt.block_on(run.prompts.next()));
    let e = rt.block_on(run.result).unwrap().unwrap_err();
    assert!(irori_runtime::is_cancelled(&e), "{e:#}");
    assert!(!game_dir.exists());
    assert!(run.progress.lock().rolling_back);
}

#[cfg(unix)]
fn setup_windows_file_backend(
    app_name: &str,
    wine_script: &str,
) -> (tempfile::TempDir, Backend, irori_core::GameId) {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("prefix");
    std::fs::create_dir_all(prefix.join("dosdevices")).unwrap();
    std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
    for reg in ["system.reg", "user.reg", "userdef.reg"] {
        std::fs::write(prefix.join(reg), "").unwrap();
    }
    let fake_wine = dir.path().join("fake-wine");
    std::fs::write(&fake_wine, wine_script).unwrap();
    std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake_wineserver = dir.path().join("fake-wineserver");
    let ws_log = dir.path().join("wineserver.log");
    std::fs::write(
        &fake_wineserver,
        format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 0\n",
            ws_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();

    let game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: app_name.into(),
            title: "ExampleGame1".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let id = game.id();
    let store: irori_settings_schema::DynStore = Arc::new(StubStore {
        runner: Runner::Sideload,
        games: vec![game],
    });
    let b = Backend::start_headless(move |_, _| vec![store]).unwrap();
    b.settings
        .set_game_value(&id, "disableUMU", Some(serde_json::Value::Bool(true)));
    b.settings.set_game_value(
        &id,
        "winePrefix",
        Some(serde_json::Value::String(prefix.display().to_string())),
    );
    b.settings.set_game_value(
        &id,
        "wineVersion",
        Some(serde_json::json!({
            "bin": fake_wine.display().to_string(),
            "wineserver": fake_wineserver.display().to_string(),
            "name": "Fake Wine",
            "type": "wine",
        })),
    );
    (dir, b, id)
}

/// Issue #494: double-clicking a Windows file and opening it in a game's prefix
/// marks that game as running so the user can view live logs and stop it.
#[cfg(unix)]
#[test]
fn opening_a_windows_file_tracks_running_logs_and_stop() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-track",
        "#!/bin/sh\necho \"opened $*\"\nexec sleep 60\n",
    );
    let exe = dir.path().join("ExampleTool.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    let rt = b.runtime();
    rt.block_on(crate::Svc(b.clone()).open_windows_file(&id, &exe))
        .unwrap();

    assert!(b.is_running(&id), "game appears as running");
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Playing)
    );
    assert!(b.running_pid(&id).is_some());

    let log_path = b.game_log(&id);
    let saw_output = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&log_path)
                && text.contains("opened ")
                && text.contains("ExampleTool.exe")
            {
                return Some(text);
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&log_path).ok();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    let log = saw_output.expect("game log exists");
    assert!(log.contains("Launch command:"), "{log}");
    assert!(
        log.contains("opened ") && log.contains("ExampleTool.exe"),
        "{log}"
    );

    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(
        cleared,
        "stop terminates the prefix process and clears status"
    );
    assert!(
        std::fs::read_to_string(dir.path().join("wineserver.log"))
            .unwrap_or_default()
            .contains("-k"),
        "stop kills the prefix wineserver"
    );
    assert!(
        !b.sessions().iter().any(|s| s.game == id.key()),
        "opening a Windows file does not pollute play session history"
    );
}

/// Opening a second Windows file while the game is already running appends to
/// the active game log without replacing or clearing the running session.
#[cfg(unix)]
#[test]
fn opening_a_second_windows_file_while_running_keeps_active_session() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-second",
        "#!/bin/sh\ncase \"$*\" in\n  *Helper.exe*) echo \"helper ran\"; exit 0 ;;\n  *) echo \"main running\"; exec sleep 60 ;;\nesac\n",
    );
    let main_exe = dir.path().join("Main.exe");
    let helper_exe = dir.path().join("Helper.exe");
    std::fs::write(&main_exe, b"MZ").unwrap();
    std::fs::write(&helper_exe, b"MZ").unwrap();

    let rt = b.runtime();
    rt.block_on(crate::Svc(b.clone()).open_windows_file(&id, &main_exe))
        .unwrap();
    let main_pid = b.running_pid(&id).expect("main process tracked");

    let log_path = b.game_log(&id);
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if std::fs::read_to_string(&log_path).is_ok_and(|t| t.contains("main running")) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    rt.block_on(crate::Svc(b.clone()).open_windows_file(&id, &helper_exe))
        .unwrap();
    let saw_helper = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&log_path)
                && text.contains("helper ran")
            {
                return text;
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&log_path).unwrap_or_default();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    assert!(saw_helper.contains("main running"), "{saw_helper}");
    assert!(saw_helper.contains("Running in prefix:"), "{saw_helper}");
    assert!(saw_helper.contains("helper ran"), "{saw_helper}");
    assert_eq!(b.running_pid(&id), Some(main_pid));
    assert_eq!(
        b.statuses.get(&id).map(|s| s.kind),
        Some(irori_core::StatusKind::Playing)
    );

    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(cleared, "stop terminates the main process cleanly");
}

/// Issue #604: `windows_file_prefixes` lists every Wine prefix Irori knows
/// about (manually added games with missing executables, third-party launcher
/// prefixes, standalone folders under the prefix root, and installed games
/// whose prefix has not been created yet), and `open_windows_file_in_prefix` /
/// `open_windows_uri_in_prefix` run with each prefix's matching Wine build.
#[cfg(unix)]
#[test]
fn windows_file_prefixes_list_and_open_across_all_prefix_sources() {
    use std::os::unix::fs::PermissionsExt as _;

    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let make_prefix = |path: &std::path::Path| {
        std::fs::create_dir_all(path.join("dosdevices")).unwrap();
        std::fs::create_dir_all(path.join("drive_c")).unwrap();
        for reg in ["system.reg", "user.reg", "userdef.reg"] {
            std::fs::write(path.join(reg), "").unwrap();
        }
    };
    let make_fake_wine = |name: &str, log_path: &std::path::Path| {
        let bin = dir.path().join(format!("fake-wine-{name}"));
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"{name}:$WINEPREFIX:$*\" >> \"{}\"\nexit 0\n",
                log_path.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    };

    let prefix_root = dir.path().join("Prefixes");
    let standalone_pfx = prefix_root.join("Standalone");
    make_prefix(&standalone_pfx);

    // Manually added game whose executable is missing/unmounted (`is_installed: false`)
    // with a custom Wine prefix outside `prefix_root`.
    let missing_sideload_pfx = dir.path().join("CustomPrefixes/SilentHill2");
    make_prefix(&missing_sideload_pfx);

    // Third-party launcher prefix recorded in `launchers.json`.
    let launcher_pfx = dir.path().join("Launchers/Battle.net");
    make_prefix(&launcher_pfx);

    // Installed Windows game whose prefix does not exist on disk yet.
    let uninit_pfx = dir.path().join("CustomPrefixes/NeverLaunched");

    let run_log = dir.path().join("runs.log");
    let fake_wineserver = dir.path().join("fake-wineserver");
    std::fs::write(&fake_wineserver, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wine_sideload = make_fake_wine("sideload", &run_log);
    let wine_launcher = make_fake_wine("launcher", &run_log);
    let wine_default = make_fake_wine("default", &run_log);

    let missing_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "issue604-missing".into(),
            title: "Silent Hill 2".into(),
            is_installed: false,
            ..Default::default()
        }
        .finalize(),
    );
    let missing_id = missing_game.id();

    let uninit_game = Arc::new(
        GameInfo {
            runner: Some(Runner::Sideload),
            app_name: "issue604-uninit".into(),
            title: "Never Launched".into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    );
    let uninit_id = uninit_game.id();

    let sideload_store: irori_settings_schema::DynStore = Arc::new(StubStore {
        runner: Runner::Sideload,
        games: vec![missing_game, uninit_game],
    });
    let b = Backend::start_headless(move |_, _| vec![sideload_store]).unwrap();

    // Configure global prefix root and default Wine build.
    b.settings.update_app(|app| {
        app.default_wine_prefix_dir = prefix_root.display().to_string();
        app.game.disable_umu = true;
        app.game.wine_version = irori_settings_schema::WineInstallation {
            bin: wine_default.display().to_string(),
            wineserver: Some(fake_wineserver.display().to_string()),
            name: "Default Fake Wine".into(),
            kind: irori_core::WineKind::Wine,
            ..Default::default()
        };
    });

    // Configure the missing-exe sideloaded game's custom prefix & Wine build.
    b.settings
        .set_game_value(&missing_id, "disableUMU", Some(serde_json::json!(true)));
    b.settings.set_game_value(
        &missing_id,
        "winePrefix",
        Some(serde_json::json!(
            missing_sideload_pfx.display().to_string()
        )),
    );
    b.settings.set_game_value(
        &missing_id,
        "wineVersion",
        Some(serde_json::json!({
            "bin": wine_sideload.display().to_string(),
            "wineserver": fake_wineserver.display().to_string(),
            "name": "Sideload Fake Wine",
            "type": "wine",
        })),
    );

    // Configure the never-launched installed game's uninitialized prefix.
    b.settings.set_game_value(
        &uninit_id,
        "winePrefix",
        Some(serde_json::json!(uninit_pfx.display().to_string())),
    );

    // Write `launchers.json` for a third-party launcher prefix.
    let launchers_path = irori_core::Paths::get()
        .store_config_dir(&Runner::Launchers)
        .join("launchers.json");
    irori_core_io::json_store::write(
        &launchers_path,
        &serde_json::json!({
            "setups": {
                "battlenet": {
                    "prefix": launcher_pfx.display().to_string(),
                    "wine": {
                        "bin": wine_launcher.display().to_string(),
                        "wineserver": fake_wineserver.display().to_string(),
                        "name": "Launcher Fake Wine",
                        "type": "wine",
                    }
                }
            }
        }),
    )
    .unwrap();

    let rt = b.runtime();
    assert!(
        rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))),
        "stores finish startup"
    );

    // `wine_prefixes` (Wine manager) includes custom prefixes of missing-exe sideloaded games.
    let manager_list = rt.block_on(b.wine_prefixes());
    let missing_entry = manager_list
        .iter()
        .find(|e| e.name() == "SilentHill2")
        .expect("missing-exe sideloaded game's custom prefix appears in wine_prefixes");
    assert_eq!(missing_entry.former, ["Silent Hill 2"]);

    // `windows_file_prefixes` lists all four categories.
    let picker_list = rt.block_on(b.windows_file_prefixes());
    let names: Vec<String> = picker_list.iter().map(|e| e.name()).collect();
    assert!(
        names.iter().any(|n| n == "SilentHill2"),
        "missing sideload prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "Battle.net"),
        "launcher prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "Standalone"),
        "standalone prefix listed: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "NeverLaunched"),
        "uninitialized installed game prefix listed: {names:?}"
    );
    let bnet = picker_list
        .iter()
        .find(|e| e.name() == "Battle.net")
        .unwrap();
    assert!(bnet.is_launcher);

    // Running a `.exe` in each non-installed / launcher / standalone prefix picks the right Wine build.
    let exe = dir.path().join("Patch.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    rt.block_on(b.open_windows_file_in_prefix(&missing_sideload_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_file_in_prefix(&launcher_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_file_in_prefix(&standalone_pfx, &exe))
        .unwrap();
    rt.block_on(b.open_windows_uri_in_prefix(&launcher_pfx, "ddnet:[::1]:8303"))
        .unwrap();

    let log_text = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&run_log)
                && text.lines().count() >= 4
            {
                return text;
            }
            if tokio::time::Instant::now() >= deadline {
                return std::fs::read_to_string(&run_log).unwrap_or_default();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });

    assert!(
        log_text.contains("sideload:") && log_text.contains("SilentHill2"),
        "missing-exe sideload prefix uses its configured Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("launcher:") && log_text.contains("Battle.net"),
        "launcher prefix uses launchers.json Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("default:") && log_text.contains("Standalone"),
        "standalone prefix falls back to global default Wine build:\n{log_text}"
    );
    assert!(
        log_text.contains("launcher:") && log_text.contains("ddnet:[::1]:8303"),
        "URI opens in launcher prefix via launcher Wine build:\n{log_text}"
    );

    let _ = std::fs::remove_file(&launchers_path);
}

/// Opening a Windows file by prefix path when an installed game uses that
/// prefix delegates to the game's tracked run (issue #494 parity).
#[cfg(unix)]
#[test]
fn open_windows_file_in_prefix_tracks_installed_game() {
    let (dir, b, id) = setup_windows_file_backend(
        "winfile-prefix-track",
        "#!/bin/sh\necho \"tracked $*\"\nexec sleep 60\n",
    );
    let prefix = dir.path().join("prefix");
    let exe = dir.path().join("ModTool.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    let rt = b.runtime();
    assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));
    rt.block_on(b.open_windows_file_in_prefix(&prefix, &exe))
        .unwrap();

    assert!(b.is_running(&id), "installed game is tracked as running");
    rt.block_on(b.stop(&id)).unwrap();
    let cleared = rt.block_on(async {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if !b.is_running(&id) && b.statuses.get(&id).is_none() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert!(cleared, "stop terminates tracked prefix run");
}

#[cfg(target_os = "linux")]
#[test]
fn scenario_execution_preview_uses_selected_environment_platform_and_inactive_gamescope() {
    use irori_core::{GameId, InstalledInfo};
    use serde_json::json;
    isolate_paths();
    let folder = tempfile::tempdir().unwrap();
    let cwd = folder.path().join("working folder");
    std::fs::create_dir(&cwd).unwrap();
    let make = |name: &str| {
        Arc::new(
            GameInfo {
                runner: Some(Runner::Sideload),
                app_name: name.into(),
                title: name.into(),
                is_installed: true,
                flatpak_app_id: (name == "preview-flatpak").then(|| "org.example.Sample".into()),
                ms_store_aumid: (name == "preview-store").then(|| "Example_000!App".into()),
                install: Some(InstalledInfo {
                    platform: if name == "preview-store" {
                        InstallPlatform::Windows
                    } else {
                        InstallPlatform::Linux
                    },
                    install_path: folder.path().display().to_string(),
                    executable: "game with spaces".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let store = StubStore {
        runner: Runner::Sideload,
        games: vec![
            make("preview-local"),
            make("preview-flatpak"),
            make("preview-store"),
        ],
    };
    let steam = list_store(Runner::Steam, &[("882329", "Steam example")]);
    let b = Backend::start_for_tests(move |_, _| vec![Arc::new(store), steam]).unwrap();
    struct RestoreOnline(Backend);
    impl Drop for RestoreOnline {
        fn drop(&mut self) {
            self.0.set_working_offline(false);
        }
    }
    let _restore_online = RestoreOnline(b.clone());
    b.set_working_offline(true);
    let steam_id = GameId::new(Runner::Steam, "882329");
    let local = GameId::new(Runner::Sideload, "preview-local");
    let fp = GameId::new(Runner::Sideload, "preview-flatpak");
    let ms = GameId::new(Runner::Sideload, "preview-store");
    let rt = b.runtime();
    let preview = |id: &GameId| rt.block_on(b.how_it_starts(id));
    let timeout = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (b.game(&ms).is_none() || b.game(&steam_id).is_none())
        && std::time::Instant::now() < timeout
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for id in [&local, &fp, &ms, &steam_id] {
        for (key, value) in [
            (
                "enviromentOptions",
                json!([{"key":"EXAMPLE_TOKEN","value":"fixture-value"},{"key":"NORMAL","value":"visible"}]),
            ),
            ("launcherArgs", json!(r#"--lang "pt BR""#)),
            ("iroriWorkingDir", json!(cwd)),
            ("nvidiaPrime", true.into()),
            ("useGameMode", true.into()),
        ] {
            b.settings.set_game_value(id, key, Some(value));
        }
    }
    let how = preview(&local).unwrap();
    assert!(
        how.env
            .iter()
            .any(|(k, v)| k == "EXAMPLE_TOKEN" && v == crate::how_it_starts::MASK)
    );
    assert!(how.env.iter().any(|(k, v)| k == "NORMAL" && v == "visible"));
    assert!(how.env.iter().any(|(k, v)| k == "DRI_PRIME" && v == "1"));
    assert!(!how.as_command().contains("fixture-value"));
    assert!(how.command.ends_with(&[
        folder.path().join("game with spaces").display().to_string(),
        "--lang".into(),
        "pt BR".into()
    ]));
    assert_eq!(
        how.command.iter().any(|s| s.ends_with("gamemoderun")),
        irori_runtime::has_gamemode_bin()
    );
    let flatpak = preview(&fp).unwrap();
    assert!(flatpak.command.ends_with(&[
        "run".into(),
        format!("--cwd={}", cwd.display()),
        "org.example.Sample".into(),
        "--lang".into(),
        "pt BR".into()
    ]));
    assert!(!flatpak.sandboxed);
    assert!(!flatpak.as_command().contains("fixture-value"));
    let steam = preview(&steam_id).unwrap();
    assert!(steam.handed_over && steam.command.is_empty() && steam.env.is_empty());
    let delegated = preview(&ms).unwrap();
    assert!(delegated.handed_over && delegated.without_wine);
    assert_eq!(
        delegated.command.last().unwrap(),
        r"shell:AppsFolder\Example_000!App"
    );
    assert!(delegated.env.is_empty());
    for key in ["nvidiaPrime", "useGameMode"] {
        b.settings.set_game_value(&local, key, Some(false.into()));
    }
    for enabled in [false, true, false] {
        b.settings.set_game_value(&local,"gamescope",Some(json!({
            "iroriEnabled":enabled,"enableUpscaling":true,"upscaleWidth":"1600","upscaleHeight":"900"
        })));
        let saved = b.settings.game(&local);
        assert_eq!(saved.gamescope.upscale_width, "1600");
        assert_eq!(saved.gamescope.upscale_height, "900");
        let expected = enabled && !irori_runtime::locations::is_gamescope_session();
        let result = preview(&local);
        if expected && which::which("gamescope").is_err() {
            assert!(result.unwrap_err().to_string().contains("gamescope"));
            continue;
        }
        let how = result.unwrap();
        assert_eq!(
            how.command.iter().any(|s| s.ends_with("gamescope")),
            expected
        );
        assert_eq!(
            how.command
                .windows(4)
                .any(|a| a == ["-W", "1600", "-H", "900"]),
            expected
        );
        assert!(!how.command.iter().any(|s| s.ends_with("gamemoderun")));
        assert!(!how.env.iter().any(|(k, v)| k == "DRI_PRIME" && v == "1"));
    }
}
