use super::lifecycle::{remove_prefix_dir, titles_in_prefix};
#[cfg(unix)]
use super::move_install::copy_dir;
use super::move_install::{Moved, holds_files, move_dir};
use super::windows_elevate::{
    ERROR_ELEVATION_REQUIRED, elevation_log_note, format_shell_execute_parameters,
    format_taskkill_parameters, is_elevation_required, shell_execute_show_cmd,
};
use super::*;

#[cfg(test)]
mod platform_tests {
    use super::*;

    #[test]
    fn knows_save_folders_without_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!holds_files(&dir.path().join("missing")));
        std::fs::create_dir_all(dir.path().join("slot/empty")).unwrap();
        assert!(!holds_files(dir.path()), "folders alone are no saves");
        std::fs::write(dir.path().join("slot/1.sav"), "x").unwrap();
        assert!(holds_files(dir.path()));
    }

    #[test]
    fn moves_by_renaming_on_the_same_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/save.dat"), "x").unwrap();
        assert_eq!(move_dir(&src, &dst, &|_| {}).unwrap(), Moved::Renamed);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("data/save.dat")).unwrap(), b"x");
    }

    #[test]
    fn a_failed_move_leaves_the_source_whole() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Game");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.bin"), "a").unwrap();
        // The destination's parent is a file, so the move cannot even start.
        let file = dir.path().join("a-file");
        std::fs::write(&file, "").unwrap();
        assert!(move_dir(&src, &file.join("Game"), &|_| {}).is_err());
        assert!(src.join("a.bin").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_removes_what_it_wrote() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("Game"), dir.path().join("to/Game"));
        std::fs::create_dir_all(src.join("data")).unwrap();
        std::fs::write(src.join("data/a.bin"), "a").unwrap();
        let locked = src.join("data/z.bin");
        std::fs::write(&locked, "z").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&locked).is_ok() {
            return; // running as root: nothing is unreadable
        }
        assert!(copy_dir(&src, &dst, &|_| {}).is_err());
        assert!(!dst.exists(), "the partial copy is gone");
        assert!(src.join("data/a.bin").is_file(), "the source is untouched");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_prefix_other_games_play_in_names_them() {
        let others = vec![
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
            ("celeste".to_string(), PathBuf::from("/prefixes/shared/")),
            ("Doom".to_string(), PathBuf::from("/prefixes/doom")),
            ("Hades".to_string(), PathBuf::from("/prefixes/shared")),
        ];
        assert_eq!(
            titles_in_prefix(others.clone().into_iter(), Path::new("/prefixes/shared")),
            ["celeste", "Hades"]
        );
        assert!(titles_in_prefix(others.into_iter(), Path::new("/prefixes/mine")).is_empty());
    }

    #[tokio::test]
    async fn uninstall_never_removes_shared_crossover_bottles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cxbottle.conf"), "[Bottle]").unwrap();
        std::fs::create_dir_all(dir.path().join("drive_c")).unwrap();
        let error = remove_prefix_dir(dir.path(), &irori_settings_schema::AppSettings::default())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("CrossOver"));
        assert!(dir.path().join("cxbottle.conf").exists());
    }
}

#[cfg(test)]
mod launch_tests {
    use super::sandbox_spawn::detect_external_launcher_on;
    use super::{
        ERROR_ELEVATION_REQUIRED, elevation_log_note, failed_start,
        format_shell_execute_parameters, format_taskkill_parameters, is_elevation_required,
        launch_sandbox, launch_steam_runtime, propagate_env_remove, shell_execute_show_cmd,
    };
    use irori_core::{CommandSpec, InstallPlatform, Runner, cmd_spec::ConsoleWindow};
    use irori_settings_schema::SandboxSettings;
    use std::process::ExitStatus;

    #[test]
    fn the_default_steam_runtime_leaves_emulators_alone() {
        let sniper = || Some("umu-sniper".to_string());
        for runner in [Runner::Gog, Runner::Sideload, Runner::Legendary] {
            assert_eq!(launch_steam_runtime(&runner, false, sniper()), sniper());
        }
        assert_eq!(
            launch_steam_runtime(&Runner::Emulation, false, sniper()),
            None
        );
        // A ROM's own choice is kept as it is.
        assert_eq!(
            launch_steam_runtime(&Runner::Emulation, true, sniper()),
            sniper()
        );
    }

    #[test]
    fn the_default_sandbox_holds_only_games_it_can() {
        let on = SandboxSettings {
            no_network: true,
            no_home: false,
        };
        let off = SandboxSettings::default();
        let supported = cfg!(any(target_os = "linux", target_os = "windows"));
        let windows_game = launch_sandbox(
            &Runner::Gog,
            InstallPlatform::Windows,
            false,
            off,
            None,
            on,
            None,
        );
        assert_eq!(windows_game, if supported { on } else { off });
        // ROMs, launchers' games, Steam's and web apps keep starting.
        for runner in [Runner::Emulation, Runner::Launchers, Runner::Steam] {
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    false,
                    off,
                    None,
                    on,
                    None
                ),
                off
            );
        }
        assert_eq!(
            launch_sandbox(
                &Runner::Sideload,
                InstallPlatform::Browser,
                false,
                off,
                None,
                on,
                None
            ),
            off
        );
        // A game's own choice is kept as it is.
        assert_eq!(
            launch_sandbox(
                &Runner::Emulation,
                InstallPlatform::Windows,
                true,
                on,
                None,
                off,
                None
            ),
            on
        );
    }

    #[test]
    fn launch_sandbox_precedence_matrix() {
        let global = SandboxSettings {
            no_network: true,
            no_home: false,
        };
        let store = SandboxSettings {
            no_network: false,
            no_home: true,
        };
        let per_game = SandboxSettings {
            no_network: true,
            no_home: true,
        };
        let one_off = SandboxSettings {
            no_network: false,
            no_home: false,
        };
        let one_off_unsandboxed = SandboxSettings::default();
        let all_on = SandboxSettings {
            no_network: true,
            no_home: true,
        };
        let off = SandboxSettings::default();
        let supported = cfg!(any(target_os = "linux", target_os = "windows"));

        for runner in [Runner::Gog, Runner::Sideload, Runner::Itch] {
            // 1. one_off_sandbox (including explicit unsandboxed default()) beats everything,
            // even with per-game override and store_sandbox enabled.
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    true,
                    per_game,
                    Some(all_on),
                    global,
                    Some(one_off_unsandboxed),
                ),
                one_off_unsandboxed
            );
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    true,
                    per_game,
                    Some(store),
                    global,
                    Some(one_off),
                ),
                one_off
            );
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    false,
                    off,
                    Some(all_on),
                    global,
                    Some(one_off_unsandboxed),
                ),
                off
            );
            // 2. Persisted explicit-false per-game override beats store_sandbox = {true, true} and global.
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    true,
                    off,
                    Some(all_on),
                    all_on,
                    None,
                ),
                off
            );
            // 2b. Persisted per-game override beats per-store and global defaults.
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    true,
                    per_game,
                    Some(store),
                    global,
                    None,
                ),
                per_game
            );
            // 3. Per-store default beats global default when un-overridden.
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    false,
                    off,
                    Some(store),
                    global,
                    None,
                ),
                if supported { store } else { off }
            );
            // 4. Global default applies when neither per-game nor per-store is set.
            assert_eq!(
                launch_sandbox(
                    &runner,
                    InstallPlatform::Windows,
                    false,
                    off,
                    None,
                    global,
                    None,
                ),
                if supported { global } else { off }
            );
        }

        // Ineligible runners and Browser apps ignore stale store and global defaults
        // unless explicitly overridden on the game.
        for (runner, platform) in [
            (Runner::Emulation, InstallPlatform::Windows),
            (Runner::Steam, InstallPlatform::Windows),
            (Runner::Launchers, InstallPlatform::Windows),
            (Runner::Sideload, InstallPlatform::Browser),
        ] {
            assert_eq!(
                launch_sandbox(&runner, platform, false, off, Some(store), global, None),
                off
            );
            assert_eq!(
                launch_sandbox(
                    &runner,
                    platform,
                    false,
                    off,
                    Some(store),
                    global,
                    Some(one_off)
                ),
                off
            );
            assert_eq!(
                launch_sandbox(&runner, platform, true, per_game, Some(store), global, None),
                per_game
            );
            assert_eq!(
                launch_sandbox(
                    &runner,
                    platform,
                    true,
                    per_game,
                    Some(store),
                    global,
                    Some(one_off),
                ),
                one_off
            );
        }
    }

    #[test]
    fn windows_sandbox_detects_external_launchers_and_watched_sessions() {
        let regular = CommandSpec::new(r"C:\Games\Hades\Hades.exe").arg("--windowed");
        assert_eq!(detect_external_launcher_on(true, false, &regular), None);
        assert!(detect_external_launcher_on(true, true, &regular).is_some());
        assert_eq!(detect_external_launcher_on(false, true, &regular), None);

        let lnk = CommandSpec::new(r"C:\Users\Public\Desktop\Game.LNK");
        assert_eq!(
            detect_external_launcher_on(true, false, &lnk).as_deref(),
            Some(r"C:\Users\Public\Desktop\Game.LNK")
        );

        let url = CommandSpec::new(r"C:\Games\Game.url");
        assert_eq!(
            detect_external_launcher_on(true, false, &url).as_deref(),
            Some(r"C:\Games\Game.url")
        );

        let rundll = CommandSpec::new("rundll32.exe")
            .arg("shell32.dll,ShellExec_RunDLL")
            .arg("playnite://playnite/start/123");
        assert_eq!(
            detect_external_launcher_on(true, true, &rundll).as_deref(),
            Some("playnite://playnite/start/123")
        );

        let rundll_file_proto = CommandSpec::new(r"C:\Windows\System32\rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg("https://example.com/play");
        assert_eq!(
            detect_external_launcher_on(true, false, &rundll_file_proto).as_deref(),
            Some("https://example.com/play")
        );

        let http_uri = CommandSpec::new("https://play.example.com/game");
        assert_eq!(
            detect_external_launcher_on(true, false, &http_uri).as_deref(),
            Some("https://play.example.com/game")
        );

        let uri = CommandSpec::new("steam://rungameid/1145360");
        assert_eq!(
            detect_external_launcher_on(true, false, &uri).as_deref(),
            Some("steam://rungameid/1145360")
        );

        let cmd_start = CommandSpec::new("CMD.EXE").args(["/C", "START", "", r"C:\Games\Game.lnk"]);
        assert!(detect_external_launcher_on(true, false, &cmd_start).is_some());

        let explorer = CommandSpec::new("explorer.exe").arg(r"shell:AppsFolder\Foo!App");
        assert_eq!(
            detect_external_launcher_on(true, false, &explorer).as_deref(),
            Some(r"shell:AppsFolder\Foo!App")
        );
    }

    #[test]
    fn windows_no_home_override_routes_to_normal_user_app_firewall() {
        use super::super::sandbox_spawn::windows_launch_route;
        use crate::windows_sandbox::WindowsSandboxMode;
        use irori_settings_schema::{GameSettings, GameSettingsOverrides};

        let defaults = GameSettings {
            sandbox: SandboxSettings {
                no_network: true,
                no_home: true,
            },
            ..GameSettings::default()
        };
        let mut overrides = GameSettingsOverrides::default();
        overrides.set("iroriSandbox", serde_json::json!({"noHome": false}));

        let effective = overrides.apply(&defaults).sandbox;
        assert_eq!(
            effective,
            SandboxSettings {
                no_network: true,
                no_home: false,
            }
        );

        let resolved = launch_sandbox(
            &Runner::Gog,
            InstallPlatform::Windows,
            true,
            effective,
            None,
            defaults.sandbox,
            None,
        );
        assert_eq!(resolved, effective);

        // On Windows, `{no_network: true, no_home: false}` routes to the normal
        // user with per-app WFP rather than `irori-sandbox`.
        assert_eq!(
            windows_launch_route(true, Some(resolved)),
            WindowsSandboxMode::NormalUserAppFirewall
        );
        assert!(!windows_launch_route(true, Some(resolved)).uses_sandbox_account());

        // With `no_home: true`, Windows still routes through `irori-sandbox`.
        assert_eq!(
            windows_launch_route(true, Some(defaults.sandbox)),
            WindowsSandboxMode::RestrictedAccount {
                block_network: true,
            }
        );
        assert_eq!(
            windows_launch_route(
                true,
                Some(SandboxSettings {
                    no_network: false,
                    no_home: true,
                })
            ),
            WindowsSandboxMode::RestrictedAccount {
                block_network: false,
            }
        );
        assert!(
            windows_launch_route(
                true,
                Some(SandboxSettings {
                    no_network: false,
                    no_home: true,
                })
            )
            .clears_app_firewall_on_launch()
        );
        assert!(windows_launch_route(true, None).clears_app_firewall_on_launch());
        assert!(!windows_launch_route(true, Some(resolved)).clears_app_firewall_on_launch());
        assert!(
            !windows_launch_route(true, Some(defaults.sandbox)).clears_app_firewall_on_launch()
        );
        assert_eq!(
            windows_launch_route(false, Some(resolved)),
            WindowsSandboxMode::Disabled
        );
    }

    fn exit(code: i32) -> ExitStatus {
        #[cfg(unix)]
        {
            std::os::unix::process::ExitStatusExt::from_raw(code << 8)
        }
        #[cfg(windows)]
        {
            std::os::windows::process::ExitStatusExt::from_raw(code as u32)
        }
    }

    #[test]
    fn counts_only_unasked_quick_errors_as_failed_starts() {
        assert!(failed_start(Some(exit(1)), 2, false));
        assert!(failed_start(None, 30, false), "lost track of the process");
        assert!(!failed_start(Some(exit(0)), 1, false), "launchers exit 0");
        assert!(
            !failed_start(Some(exit(1)), 600, false),
            "played, then failed"
        );
        assert!(!failed_start(Some(exit(1)), 2, true), "the user stopped it");
        assert!(!failed_start(None, 2, true));
    }

    #[test]
    fn propagate_env_remove_appends_unique_keys_in_order() {
        let mut cmd = CommandSpec::new("/usr/bin/game").env_remove("MANGOHUD_CONFIG");
        propagate_env_remove(
            &mut cmd,
            &[
                "MANGOHUD_CONFIG".to_string(),
                "DISABLE_MANGOHUD".to_string(),
                "MTL_HUD_ALIGNMENT".to_string(),
                "DISABLE_MANGOHUD".to_string(),
            ],
        );
        assert_eq!(
            cmd.env_remove,
            vec!["MANGOHUD_CONFIG", "DISABLE_MANGOHUD", "MTL_HUD_ALIGNMENT"]
        );
    }

    #[test]
    fn detects_windows_elevation_required_error() {
        let err = anyhow::Error::new(std::io::Error::from_raw_os_error(ERROR_ELEVATION_REQUIRED))
            .context("failed to start setup.exe");
        assert!(is_elevation_required(&err));

        let other = anyhow::Error::new(std::io::Error::from_raw_os_error(2))
            .context("failed to start setup.exe");
        assert!(!is_elevation_required(&other));
        assert!(!is_elevation_required(&anyhow::anyhow!("plain error")));
    }

    #[test]
    fn formats_shell_execute_parameters_with_quoted_and_raw_args() {
        let spec = CommandSpec::new(r"C:\dl\setup.exe")
            .args(["/S", r"C:\My Folder\pkg.msi"])
            .raw_arg(r"/D=C:\Games\My Game");
        assert_eq!(
            format_shell_execute_parameters(&spec),
            r#"/S "C:\My Folder\pkg.msi" /D=C:\Games\My Game"#
        );

        let msi = CommandSpec::new("msiexec").args([
            "/i",
            r"C:\My Folder\game.msi",
            "/qn",
            "/norestart",
            r"INSTALLDIR=C:\Games\My Game",
            "",
        ]);
        assert_eq!(
            format_shell_execute_parameters(&msi),
            r#"/i "C:\My Folder\game.msi" /qn /norestart "INSTALLDIR=C:\Games\My Game" """#
        );
    }

    #[test]
    fn elevation_log_note_lists_env_names_without_values() {
        let plain = CommandSpec::new(r"C:\Games\game.exe");
        let plain_note = elevation_log_note(&plain);
        assert!(plain_note.contains("Win32 error 740"));
        assert!(!plain_note.contains("skipped variables"));

        let with_env = CommandSpec::new(r"C:\Games\game.exe")
            .env("AMAZON_GAMES_FUEL_ENTITLEMENT_ID", "super-secret-value")
            .env("CUSTOM_FLAG", "1")
            .env_remove("MANGOHUD")
            .env_remove("CUSTOM_FLAG");
        let env_note = elevation_log_note(&with_env);
        assert!(env_note.contains("AMAZON_GAMES_FUEL_ENTITLEMENT_ID"));
        assert!(env_note.contains("CUSTOM_FLAG"));
        assert!(env_note.contains("MANGOHUD"));
        assert!(!env_note.contains("super-secret-value"));
    }

    #[test]
    fn shell_execute_show_cmd_maps_console_window() {
        assert_eq!(shell_execute_show_cmd(ConsoleWindow::Hidden), 0);
        assert_eq!(shell_execute_show_cmd(ConsoleWindow::Shown), 1);
        assert_eq!(shell_execute_show_cmd(ConsoleWindow::Auto), 1);
    }

    #[test]
    fn formats_elevated_taskkill_parameters_deduping_and_skipping_zero() {
        assert_eq!(format_taskkill_parameters(&[], true), None);
        assert_eq!(format_taskkill_parameters(&[0, 0], true), None);
        assert_eq!(
            format_taskkill_parameters(&[1234, 0, 5678, 1234], true).as_deref(),
            Some("/T /F /PID 1234 /PID 5678")
        );
        assert_eq!(
            format_taskkill_parameters(&[42], false).as_deref(),
            Some("/T /PID 42")
        );
    }
}

#[test]
fn carrying_a_game_over_moves_its_sessions_with_its_playtime() {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let rom = GameId::new(irori_core::Runner::Emulation, "carry-rom");
    let pc = GameId::new(irori_core::Runner::Sideload, "carry-pc");
    let other = GameId::new(irori_core::Runner::Gog, "carry-other");
    let session = |id: &GameId, started: &str| crate::sessions::Session {
        game: id.key(),
        started: started.into(),
        seconds: 600,
        ..Default::default()
    };
    for s in [
        session(&rom, "2026-12-01T10:00:00Z"),
        session(&other, "2026-12-01T12:00:00Z"),
        session(&rom, "2026-12-02T10:00:00Z"),
    ] {
        crate::sessions::append(&s).unwrap();
    }
    b.userdata.record_session(&rom, 1200);

    b.carry_over_game(&rom, &pc).unwrap();

    let games = |id: &GameId| {
        crate::sessions::read_all()
            .into_iter()
            .filter(|s| s.game == id.key())
            .count()
    };
    assert_eq!((games(&rom), games(&pc), games(&other)), (0, 2, 1));
    let user = b.userdata.snapshot();
    assert!(!user.playtime.contains_key(&rom.key()));
    assert_eq!(
        user.playtime.get(&pc.key()).map(|p| p.total_minutes),
        Some(20)
    );
}

#[cfg(unix)]
#[test]
fn launch_promotes_to_playing_immediately_and_reverts_on_startup_crash() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    let id = GameId::new(irori_core::Runner::Gog, "auto-play-immediate");
    let game = Arc::new(irori_core::GameInfo {
        runner: Some(irori_core::Runner::Gog),
        app_name: "auto-play-immediate".into(),
        title: "Auto Play Immediate".into(),
        ..Default::default()
    });
    b.userdata
        .set_play_status(&id, Some(crate::PlayStatus::PlanToPlay));

    let start_running = |b: &Backend| {
        b.running.lock().insert(
            id.clone(),
            RunningGame {
                pid: 0,
                started: Instant::now(),
                stopping: false,
                watch: None,
                sandbox: None,
                sandbox_job: None,
                process_job: None,
                stop_tokens: Vec::new(),
                watch_folder: None,
                elevated: false,
                handoff: None,
                wine_prefix: None,
                background: Default::default(),
                auto_play_revert: None,
            },
        );
        super::watch_start::DeferredPlayStart {
            backend: b.clone(),
            id: id.clone(),
            game: game.clone(),
            discord: None,
            discord_active: Arc::new(AtomicBool::new(false)),
            started_timing: Arc::new(parking_lot::Mutex::new((
                Instant::now(),
                irori_core::util::now_rfc3339(),
            ))),
            max_recent_games: 10,
            guard: None,
        }
        .activate(false);
    };

    // 1. Activate immediately sets PlayStatus::Playing; startup crash reverts to PlanToPlay.
    start_running(&b);
    assert_eq!(
        b.userdata.snapshot().play_status(&id.key()),
        Some(crate::PlayStatus::Playing)
    );
    b.runtime().block_on(b.finish_session(SessionEnd {
        id: id.clone(),
        game: Some(game.clone()),
        store: None,
        settings: Default::default(),
        started: Instant::now(),
        started_at: irori_core::util::now_rfc3339(),
        exit: Some(Some(std::process::ExitStatus::from_raw(1 << 8))),
        mods: false,
        record_session: true,
        delegated_launch: false,
        log_file: PathBuf::new(),
    }));
    assert_eq!(
        b.userdata.snapshot().play_status(&id.key()),
        Some(crate::PlayStatus::PlanToPlay)
    );

    // 2. Clean exit (even a short session) keeps PlayStatus::Playing.
    start_running(&b);
    assert_eq!(
        b.userdata.snapshot().play_status(&id.key()),
        Some(crate::PlayStatus::Playing)
    );
    b.runtime().block_on(b.finish_session(SessionEnd {
        id: id.clone(),
        game: Some(game),
        store: None,
        settings: Default::default(),
        started: Instant::now(),
        started_at: irori_core::util::now_rfc3339(),
        exit: Some(Some(std::process::ExitStatus::from_raw(0))),
        mods: false,
        record_session: true,
        delegated_launch: false,
        log_file: PathBuf::new(),
    }));
    assert_eq!(
        b.userdata.snapshot().play_status(&id.key()),
        Some(crate::PlayStatus::Playing)
    );
}

#[test]
fn install_with_defaults_allows_ubisoft_and_ea_and_rejects_unsupported_third_party() {
    use irori_core::{
        GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan,
        LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    struct ThirdPartyStore {
        games: Vec<Arc<GameInfo>>,
        info_launcher: parking_lot::Mutex<Option<String>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for ThirdPartyStore {
        fn runner(&self) -> Runner {
            Runner::Legendary
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::Browser {
                url: String::new(),
                capture: String::new(),
                instructions: String::new(),
            }
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(irori_core::ExtraInfo::default())
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            let game = self.game(app_name).expect("game");
            Ok(InstallInfo {
                app_name: app_name.into(),
                title: game.title.clone(),
                platform,
                third_party_managed_app: self
                    .info_launcher
                    .lock()
                    .clone()
                    .or_else(|| game.third_party_managed_app.clone()),
                ..Default::default()
            })
        }
        async fn install(
            &self,
            _: &str,
            _: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    crate::tests::isolate_paths();
    let ubi = Arc::new(GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "ubi-fc2".into(),
        title: "Far Cry 2".into(),
        installable: true,
        is_ubisoft_managed: true,
        third_party_managed_app: Some("Ubisoft Connect".into()),
        ..Default::default()
    });
    let ea = Arc::new(GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "ea-sw".into(),
        title: "Star Wars".into(),
        installable: true,
        is_ea_managed: true,
        third_party_managed_app: Some("EA app".into()),
        ..Default::default()
    });
    let other = Arc::new(GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "other-tp".into(),
        title: "Other Third Party".into(),
        installable: true,
        third_party_managed_app: Some("Rockstar Games Launcher".into()),
        ..Default::default()
    });
    let info_only_other = Arc::new(GameInfo {
        runner: Some(Runner::Legendary),
        app_name: "info-only-tp".into(),
        title: "Info Only Third Party".into(),
        installable: true,
        ..Default::default()
    });
    let store = Arc::new(ThirdPartyStore {
        games: vec![ubi, ea, other, info_only_other],
        info_launcher: parking_lot::Mutex::new(None),
    });
    let store_ref = Arc::clone(&store);
    let b = Backend::start_headless(move |_, _| vec![store_ref as DynStore]).unwrap();
    b.rebuild_library();

    // Pause the download queue so enqueued items remain observable without racing.
    b.pause_downloads();

    b.runtime()
        .block_on(b.install_with_defaults(&GameId::new(Runner::Legendary, "ubi-fc2")))
        .expect("Ubisoft Connect Epic title must be allowed");
    b.runtime()
        .block_on(b.install_with_defaults(&GameId::new(Runner::Legendary, "ea-sw")))
        .expect("EA app Epic title must be allowed");

    let err = b
        .runtime()
        .block_on(b.install_with_defaults(&GameId::new(Runner::Legendary, "other-tp")))
        .unwrap_err();
    assert!(
        err.to_string().contains("Rockstar Games Launcher"),
        "unexpected error: {err:#}"
    );

    *store.info_launcher.lock() = Some("Custom Launcher".into());
    let info_err = b
        .runtime()
        .block_on(b.install_with_defaults(&GameId::new(Runner::Legendary, "info-only-tp")))
        .unwrap_err();
    assert!(
        info_err.to_string().contains("Custom Launcher"),
        "unexpected error: {info_err:#}"
    );

    let queued: Vec<String> = b
        .downloads()
        .active
        .into_iter()
        .map(|i| i.id.app_name.to_string())
        .collect();
    assert!(queued.contains(&"ubi-fc2".to_string()));
    assert!(queued.contains(&"ea-sw".to_string()));
    assert!(!queued.contains(&"other-tp".to_string()));
    assert!(!queued.contains(&"info-only-tp".to_string()));
    b.cancel_download(&GameId::new(Runner::Legendary, "ubi-fc2"), false);
    b.cancel_download(&GameId::new(Runner::Legendary, "ea-sw"), false);
}

#[test]
fn install_with_defaults_prefers_store_default_install_dir() {
    use irori_core::{
        GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchPlan,
        LoginFlow, Outcome, RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
    };
    use irori_settings_schema::{DynStore, LaunchRequest, OpContext};

    struct DefaultDirStore {
        games: Vec<Arc<GameInfo>>,
        default_dir: parking_lot::Mutex<Option<PathBuf>>,
        seen_paths: parking_lot::Mutex<Vec<PathBuf>>,
    }

    #[async_trait]
    impl Store<irori_settings_schema::GameSettings> for DefaultDirStore {
        fn runner(&self) -> Runner {
            Runner::Steam
        }
        fn manages_installs(&self) -> bool {
            true
        }
        async fn init(&self) -> anyhow::Result<()> {
            Ok(())
        }
        fn user(&self) -> Option<UserInfo> {
            None
        }
        fn login_flow(&self) -> LoginFlow {
            LoginFlow::None
        }
        async fn login(&self, _: &str) -> anyhow::Result<UserInfo> {
            anyhow::bail!("unused")
        }
        async fn logout(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn refresh(&self, _: bool) -> anyhow::Result<()> {
            Ok(())
        }
        fn games(&self) -> Vec<Arc<GameInfo>> {
            self.games.clone()
        }
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
            self.games.iter().find(|g| g.app_name == app_name).cloned()
        }
        async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
            Ok(irori_core::ExtraInfo::default())
        }
        async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
            Ok(())
        }
        async fn install_info(
            &self,
            app_name: &str,
            platform: InstallPlatform,
            _: &InstallInfoQuery,
        ) -> anyhow::Result<InstallInfo> {
            Ok(InstallInfo {
                app_name: app_name.into(),
                title: "ASTRONEER".into(),
                platform,
                default_install_dir: self.default_dir.lock().clone(),
                ..Default::default()
            })
        }
        async fn install(
            &self,
            _: &str,
            req: &InstallRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            self.seen_paths.lock().push(req.path.clone());
            Ok(Outcome::Done)
        }
        async fn update(
            &self,
            _: &str,
            _: &UpdateRequest,
            _: OpContext,
        ) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn repair(&self, _: &str, _: OpContext) -> anyhow::Result<Outcome> {
            Ok(Outcome::Done)
        }
        async fn uninstall(&self, _: &str, _: RemoveArgs) -> anyhow::Result<()> {
            Ok(())
        }
        async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
            Ok(())
        }
        async fn launch(
            &self,
            _: &str,
            _: &LaunchRequest,
            _: OpContext,
        ) -> anyhow::Result<LaunchPlan> {
            anyhow::bail!("unused")
        }
    }

    crate::tests::isolate_paths();
    let tmp = tempfile::tempdir().unwrap();
    let steam_lib = tmp.path().join("SteamLibrary");
    let game = Arc::new(GameInfo {
        runner: Some(Runner::Steam),
        app_name: "361420".into(),
        title: "ASTRONEER".into(),
        installable: true,
        platforms: vec![InstallPlatform::Windows],
        ..Default::default()
    });
    let store = Arc::new(DefaultDirStore {
        games: vec![game],
        default_dir: parking_lot::Mutex::new(Some(steam_lib.clone())),
        seen_paths: parking_lot::Mutex::new(Vec::new()),
    });
    let store_ref = Arc::clone(&store);
    let b = Backend::start_headless(move |_, _| vec![store_ref as DynStore]).unwrap();
    b.rebuild_library();
    b.resume_downloads();

    let id = GameId::new(Runner::Steam, "361420");
    b.runtime()
        .block_on(b.install_with_defaults(&id))
        .expect("install_with_defaults should succeed");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.seen_paths.lock().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(store.seen_paths.lock().as_slice(), &[steam_lib]);

    // When default_install_dir is None, fall back to app.install_folder(&runner).
    *store.default_dir.lock() = None;
    store.seen_paths.lock().clear();
    let expected_fallback =
        irori_core::paths::expand_home(&b.settings.app().install_folder(&Runner::Steam));
    b.runtime()
        .block_on(b.install_with_defaults(&id))
        .expect("fallback install_with_defaults should succeed");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.seen_paths.lock().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(store.seen_paths.lock().as_slice(), &[expected_fallback]);
}

#[test]
fn old_confirmation_cannot_end_a_relaunched_game() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let id = GameId::new(irori_core::Runner::Steam, "old-confirmation");
    let started = std::time::Instant::now();
    b.running.lock().insert(
        id.clone(),
        super::RunningGame {
            pid: 0,
            started,
            stopping: false,
            watch: None,
            sandbox: None,
            sandbox_job: None,
            process_job: None,
            stop_tokens: Vec::new(),
            watch_folder: None,
            elevated: false,
            handoff: None,
            wine_prefix: None,
            background: Default::default(),
            auto_play_revert: None,
        },
    );
    let old = started - std::time::Duration::from_secs(1);
    for restart in [true, false] {
        assert!(
            b.runtime()
                .block_on(b.finish_confirmed_game(&id, old, restart))
                .is_err()
        );
        assert_eq!(b.session_started(&id), Some(started));
    }
    b.running.lock().remove(&id);
}

#[test]
fn stop_session_cancels_companion_tokens_and_terminates_process_tree() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let id = GameId::new(irori_core::Runner::Sideload, "stop-process-tree");
    let companion_token = CancellationToken::new();

    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let spec = if cfg!(windows) {
        let pid_str = pid_file.to_string_lossy().replace('\'', "''");
        irori_core_io::process::CommandSpec::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; \
                     Set-Content -Path '{pid_str}' -Value $p.Id -NoNewline; \
                     Start-Sleep -Seconds 60"
                ),
            ])
            .console(irori_core_io::process::ConsoleWindow::Hidden)
    } else {
        irori_core_io::process::CommandSpec::new("sh").args([
            "-c",
            &format!("sleep 60 & echo $! > '{}'; wait", pid_file.display()),
        ])
    };

    let mut child = backend
        .runtime()
        .block_on(async { irori_core_io::process::spawn(&spec, None) })
        .unwrap();
    let root_pid = child.id().unwrap();
    let process_job = irori_core_io::process::ProcessJob::attach_child(&child);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let child_pid: u32 = loop {
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
        {
            break pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "spawned child did not write pid file"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };

    backend.running.lock().insert(
        id.clone(),
        super::RunningGame {
            pid: root_pid,
            started: std::time::Instant::now(),
            stopping: false,
            watch: None,
            sandbox: None,
            sandbox_job: None,
            process_job,
            stop_tokens: vec![companion_token.clone()],
            watch_folder: None,
            elevated: false,
            handoff: Some(crate::follow::Handoff::new(root_pid)),
            wine_prefix: None,
            background: Default::default(),
            auto_play_revert: None,
        },
    );

    let b_watch = backend.clone();
    let id_watch = id.clone();
    let reaper = backend.spawn(async move {
        let _ = child.wait().await;
        b_watch.running.lock().remove(&id_watch);
    });

    backend.runtime().block_on(backend.stop(&id)).unwrap();
    assert!(
        companion_token.is_cancelled(),
        "Stop must immediately cancel companion stop_tokens"
    );
    backend
        .runtime()
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(5), reaper).await })
        .unwrap()
        .unwrap();
    assert!(!backend.is_running(&id));

    let end_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while irori_core_io::process::has_live_descendants(child_pid)
        && std::time::Instant::now() < end_deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        !irori_core_io::process::has_live_descendants(child_pid),
        "spawned child {child_pid} must not survive Backend::stop"
    );
}
