use super::*;
use irori_core::Runner;

fn game() -> GameInfo {
    GameInfo {
        app_name: "app".into(),
        title: "My: Game".into(),
        install: Some(irori_core::InstalledInfo {
            install_path: "/games/my".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn knows_shared_prefixes() {
    let root = irori_core::paths::expand_home("~/Games/Prefixes");
    let mut app = AppSettings {
        default_wine_prefix_dir: "~/Games/Prefixes".into(),
        ..Default::default()
    };
    assert!(prefix_is_shared(&app, &game(), &root));
    assert!(!prefix_is_shared(&app, &game(), &root.join("My Game")));
    app.game.wine_prefix = "/data/shared".into();
    assert!(prefix_is_shared(&app, &game(), Path::new("/data/shared")));
    app.game.wine_prefix.clear();
    assert!(
        !prefix_is_shared(&app, &game(), Path::new("")),
        "no setting, no match"
    );
}

#[test]
fn prefixes() {
    let app = AppSettings {
        default_wine_prefix_dir: "/p".into(),
        ..Default::default()
    };
    let mut gs = GameSettings::default();
    assert_eq!(
        prefix_path(&app, &gs, &game()),
        PathBuf::from("/p/My_ Game")
    );
    gs.wine_prefix = "/x/y".into();
    assert_eq!(prefix_path(&app, &gs, &game()), PathBuf::from("/x/y"));
}

/// Heroic #6001: a game imported from the Epic Games Launcher's prefix
/// plays there unless the user chose a prefix, and that prefix (EGL's
/// own) is never deleted with the game.
#[test]
fn games_from_another_launcher_use_its_prefix() {
    let mut app = AppSettings {
        default_wine_prefix_dir: "/p".into(),
        ..Default::default()
    };
    let mut imported = game();
    if let Some(install) = imported.install.as_mut() {
        install.store_prefix = Some("/egl".into());
    }
    let mut gs = GameSettings::default();
    assert_eq!(default_prefix(&app, &imported), PathBuf::from("/egl"));
    assert_eq!(prefix_path(&app, &gs, &imported), PathBuf::from("/egl"));
    assert!(prefix_is_shared(&app, &imported, Path::new("/egl")));
    assert!(!prefix_is_shared(&app, &game(), Path::new("/egl")));
    app.egs_linked_path = " /egl ".into();
    assert!(prefix_is_shared(&app, &game(), Path::new("/egl")));
    gs.wine_prefix = "/mine".into();
    assert_eq!(prefix_path(&app, &gs, &imported), PathBuf::from("/mine"));
}

#[test]
fn lists_the_prefixes_in_the_prefixes_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("zeta")).unwrap();
    std::fs::write(root.join("zeta/system.reg"), "").unwrap();
    std::fs::create_dir_all(root.join("Alpha/pfx")).unwrap();
    std::fs::write(root.join("Alpha/pfx/system.reg"), "").unwrap();
    // Not prefixes: an empty folder and a file.
    std::fs::create_dir_all(root.join("empty")).unwrap();
    std::fs::write(root.join("notes.txt"), "").unwrap();
    assert_eq!(
        prefixes_in(root),
        vec![root.join("Alpha"), root.join("zeta")]
    );
    assert!(prefixes_in(&root.join("missing")).is_empty());

    let app = AppSettings {
        default_wine_prefix_dir: " /p ".into(),
        ..Default::default()
    };
    assert_eq!(prefixes_root(&app), PathBuf::from("/p"));
    let app = AppSettings {
        default_install_path: "/games".into(),
        default_wine_prefix_dir: String::new(),
        ..Default::default()
    };
    assert_eq!(prefixes_root(&app), PathBuf::from("/games/Prefixes"));
}

#[test]
fn enclosing_wine_prefix_detects_flat_proton_and_umu_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Flat Wine prefix.
    let wine = root.join("wine");
    let wine_exe = wine.join("drive_c/Program Files/App/app.exe");
    std::fs::create_dir_all(wine_exe.parent().unwrap()).unwrap();
    std::fs::write(wine.join("system.reg"), "").unwrap();
    std::fs::write(&wine_exe, b"MZ").unwrap();
    assert_eq!(enclosing_wine_prefix(&wine_exe), Some(wine.clone()));

    // Direct Proton prefix (`<dir>/pfx/drive_c/...` with Proton metadata).
    let proton = root.join("proton");
    let proton_exe = proton.join("pfx/drive_c/Program Files/App/app.exe");
    std::fs::create_dir_all(proton_exe.parent().unwrap()).unwrap();
    std::fs::write(proton.join("pfx/system.reg"), "").unwrap();
    std::fs::write(proton.join("version"), "9.0").unwrap();
    std::fs::write(&proton_exe, b"MZ").unwrap();
    assert_eq!(enclosing_wine_prefix(&proton_exe), Some(proton.clone()));

    // Flat Wine prefix literally named `pfx` (no Proton metadata in grandparent).
    let literal_pfx = root.join("holder/pfx");
    let literal_exe = literal_pfx.join("drive_c/game.exe");
    std::fs::create_dir_all(literal_exe.parent().unwrap()).unwrap();
    std::fs::write(literal_pfx.join("system.reg"), "").unwrap();
    std::fs::write(&literal_exe, b"MZ").unwrap();
    assert_eq!(
        enclosing_wine_prefix(&literal_exe),
        Some(literal_pfx.clone())
    );

    // Plain folder containing `drive_c` without `system.reg` is not a prefix.
    let not_prefix = root.join("plain");
    let plain_exe = not_prefix.join("drive_c/game.exe");
    std::fs::create_dir_all(plain_exe.parent().unwrap()).unwrap();
    std::fs::write(&plain_exe, b"MZ").unwrap();
    assert_eq!(enclosing_wine_prefix(&plain_exe), None);

    // umu symlink (`<dir>/pfx -> <dir>`).
    #[cfg(unix)]
    {
        let umu = root.join("umu");
        std::fs::create_dir_all(umu.join("drive_c")).unwrap();
        std::fs::write(umu.join("system.reg"), "").unwrap();
        std::fs::write(umu.join("drive_c/game.exe"), b"MZ").unwrap();
        std::os::unix::fs::symlink(&umu, umu.join("pfx")).unwrap();
        assert_eq!(
            enclosing_wine_prefix(&umu.join("pfx/drive_c/game.exe")),
            Some(umu.clone())
        );
    }
}

#[test]
fn a_deleted_prefix_is_not_suggested_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppSettings {
        default_wine_prefix_dir: dir.path().display().to_string(),
        ..Default::default()
    };
    let mut gs = GameSettings {
        wine_prefix: dir.path().join("old").display().to_string(),
        ..Default::default()
    };
    assert_eq!(
        install_prefix(&app, &gs, &game()),
        dir.path().join("My_ Game")
    );
    std::fs::create_dir(dir.path().join("old")).unwrap();
    assert_eq!(install_prefix(&app, &gs, &game()), dir.path().join("old"));
    gs.wine_prefix.clear();
    assert_eq!(
        install_prefix(&app, &gs, &game()),
        dir.path().join("My_ Game")
    );
}

#[test]
fn crossover_bottles_can_live_elsewhere() {
    let mut app = AppSettings::default();
    assert!(
        locations::crossover_bottles_dir(&app)
            .ends_with("Library/Application Support/CrossOver/Bottles")
    );
    app.crossover_bottles_path = " /Volumes/Games/Bottles ".into();
    assert_eq!(
        locations::crossover_bottles_dir(&app),
        PathBuf::from("/Volumes/Games/Bottles")
    );
    if cfg!(target_os = "macos") {
        let gs = GameSettings {
            wine_version: WineInstallation {
                bin: "/Applications/CrossOver.app/wine".into(),
                name: "CrossOver".into(),
                kind: WineKind::Crossover,
                ..Default::default()
            },
            wine_crossover_bottle: "Steam".into(),
            ..Default::default()
        };
        assert_eq!(
            prefix_path(&app, &gs, &game()),
            PathBuf::from("/Volumes/Games/Bottles/Steam")
        );
    }
}

#[tokio::test]
async fn native_launch_environment() {
    let id = GameId::new(Runner::Gog, "app");
    let g = game();
    let gs = GameSettings {
        wrapper_options: vec![irori_settings_schema::Wrapper {
            exe: "env".into(),
            args: "-u X".into(),
        }],
        environment_options: vec![irori_settings_schema::EnvVar {
            key: "A".into(),
            value: "1".into(),
        }],
        ..Default::default()
    };
    let target = Target {
        id: &id,
        game: &g,
        platform: irori_core::HostPlatform::current().native(),
    };
    let mut app = AppSettings::default();
    app.overlay.enabled = false;
    let le = prepare_launch(&app, &gs, target, &OpContext::detached())
        .await
        .unwrap();
    assert!(le.wine.is_none());
    assert_eq!(le.wrappers, vec![vec!["env", "-u", "X"]]);
    assert_eq!(le.env["A"], "1");
    assert_eq!(le.env["HEROIC_APP_RUNNER"], "gog");
    if cfg!(target_os = "linux") {
        assert_eq!(le.env["STEAM_COMPAT_INSTALL_PATH"], "/games/my");
    }
    assert!(!le.env.contains_key("WINEPREFIX"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn gamescope_with_mangohud_and_overlay_standby_creates_live_session() {
    use std::sync::OnceLock;

    if find_on_path("gamescope").is_none() || find_on_path("mangohud").is_none() {
        return;
    }
    static ISOLATED_HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    let home = ISOLATED_HOME.get_or_init(|| {
        let root = tempfile::tempdir().unwrap();
        irori_core::Paths::init(irori_core::Paths::under(root.path()));
        root
    });
    let _ = home.path();
    let id = GameId::new(Runner::Gog, "gs-mango-live");
    let g = game();
    let mut app = AppSettings::default();
    app.overlay.enabled = true;
    app.hud.mode = irori_settings_schema::GlobalHudMode::Off;
    app.hud.mangohud.fps_limit = Some(60);
    let gs = GameSettings {
        gamescope: irori_settings_schema::GamescopeSettings {
            enabled: Some(true),
            window_type: "fullscreen".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let target = Target {
        id: &id,
        game: &g,
        platform: irori_core::InstallPlatform::Linux,
    };
    let le = prepare_launch(&app, &gs, target, &OpContext::detached())
        .await
        .unwrap();
    let flat: Vec<&str> = le.wrappers.iter().flatten().map(String::as_str).collect();
    assert!(
        flat.contains(&"--mangoapp"),
        "gamescope must include --mangoapp for live overlay/FPS cap: {flat:?}"
    );
    assert!(
        le.env.contains_key("MANGOHUD_CONFIGFILE"),
        "session MANGOHUD_CONFIGFILE must be exported inside gamescope"
    );
    assert!(
        le.env_remove.iter().any(|k| k == "MANGOHUD"),
        "gamescope --mangoapp standby must strip host MANGOHUD so libMangoHud.so is not double-loaded: {:?}",
        le.env_remove
    );
    let state = mangohud::read_session(&id).expect("live session file written");
    assert!(!state.visible, "HUD off starts hidden (no_display)");
    assert!(flat.windows(2).any(|w| w == ["-r", "60"]));
    assert_eq!(state.fps_limit, None);
    assert!(!state.limits);
    mangohud::remove_session(&id);
}

#[tokio::test]
async fn the_preview_shows_what_the_launch_gets() {
    let id = GameId::new(Runner::Gog, "app");
    let g = game();
    let gs = GameSettings {
        wrapper_options: vec![irori_settings_schema::Wrapper {
            exe: "env".into(),
            args: "-u X".into(),
        }],
        environment_options: vec![irori_settings_schema::EnvVar {
            key: "TOKEN".into(),
            value: "s3cret".into(),
        }],
        ..Default::default()
    };
    let target = Target {
        id: &id,
        game: &g,
        platform: irori_core::HostPlatform::current().native(),
    };
    let app = AppSettings::default();
    let launch = prepare_launch(&app, &gs, target, &OpContext::detached())
        .await
        .unwrap();
    let preview = preview_launch(&app, &gs, target).await.unwrap();
    let launch_env: Vec<(String, String)> = launch.env.into_iter().collect();
    assert_eq!(preview.env, launch_env);
    assert_eq!(preview.wrappers, launch.wrappers);
    assert!(preview.runner.is_empty() && preview.prefix.is_none());
    assert!(!preview.sandboxed);

    let mut sandboxed_gs = gs.clone();
    sandboxed_gs.sandbox = irori_settings_schema::SandboxSettings {
        no_network: true,
        no_home: true,
    };
    let preview_sb = preview_launch(&app, &sandboxed_gs, target).await.unwrap();
    let expected = sandbox::applies_to(&id.runner);
    assert_eq!(preview_sb.sandboxed, expected);
    if expected {
        let expected_wrapper = sandbox::preview_wrapper_on(irori_core::HostPlatform::current());
        assert!(
            preview_sb.wrappers.contains(&expected_wrapper),
            "expected sandbox wrapper {expected_wrapper:?} in {:?}",
            preview_sb.wrappers
        );
    }
}

// On Windows every build starts without Wine; the script is a Unix one.
#[cfg(unix)]
#[tokio::test]
async fn the_preview_of_a_build_started_without_wine_matches_its_launch() {
    // A Windows build whose program is a native script starts it
    // directly: no Wine layer in either.
    let dir = std::env::temp_dir().join(format!("irori-no-wine-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("start.sh"), b"#!/bin/sh\nexec true\n").unwrap();
    let id = GameId::new(Runner::Sideload, "native");
    let g = GameInfo {
        app_name: "native".into(),
        title: "Native".into(),
        install: Some(irori_core::InstalledInfo {
            install_path: dir.to_string_lossy().into_owned(),
            executable: "start.sh".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Windows,
    };
    let app = AppSettings::default();
    let gs = GameSettings::default();
    let launch = prepare_launch(&app, &gs, target, &OpContext::detached())
        .await
        .unwrap();
    let preview = preview_launch(&app, &gs, target).await.unwrap();
    assert!(launch.without_wine && launch.wine.is_none());
    assert!(preview.without_wine && preview.runner.is_empty());
    assert_eq!(preview.env, launch.env.into_iter().collect::<Vec<_>>());
    assert_eq!(preview.wrappers, launch.wrappers);
    irori_core_io::fs_guard::remove_dir_all(&dir).unwrap();
}

#[test]
fn metalfx_is_planned_as_it_is_applied() {
    let wine = WineInstallation {
        bin: "/nowhere/bin/wine".into(),
        ..Default::default()
    };
    assert_eq!(metalfx::planned(&wine, false), metalfx::Applied::default());
    let asked = metalfx::planned(&wine, true);
    assert!(asked.switch.is_none() && asked.unavailable.is_some());
}

fn facts(wine: Option<WineContext>) -> LaunchFacts {
    LaunchFacts {
        host: HostEnv::from_pairs([("HOME", "/home/me")]),
        settings: GameSettings {
            environment_options: vec![
                irori_settings_schema::EnvVar {
                    key: "SHARED".into(),
                    value: "user".into(),
                },
                irori_settings_schema::EnvVar {
                    key: "WINEDLLOVERRIDES".into(),
                    value: "dinput8=n,b".into(),
                },
            ],
            ..Default::default()
        },
        limit: None,
        mango: MangoUse::default(),
        hud_plan: Default::default(),
        parts: WrapperParts::default(),
        graphics: [("SHARED".to_string(), "graphics".to_string())].into(),
        fixes: [
            ("SHARED".to_string(), "fix".to_string()),
            ("FIXED".to_string(), "1".to_string()),
        ]
        .into(),
        runtime: None,
        wine,
        umu_game_id: Some("umu-123".into()),
        without_wine: false,
        appimage: None,
        dxmt: dxmt::Applied::default(),
        metalfx: metalfx::Applied::default(),
        vkbasalt_config: None,
        vkbasalt_layer_dir: None,
        auto_proxy_dlls: Vec::new(),
    }
}

#[test]
fn composes_variables_in_the_launch_s_order() {
    let id = GameId::new(Runner::Gog, "app");
    let g = game();
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Linux,
    };
    let app = AppSettings::default();
    // Fixes come after the graphics options and the user's variables.
    let native = compose_env(&app, target, &facts(None));
    assert_eq!(native["SHARED"], "fix");
    assert_eq!(native["FIXED"], "1");
    assert_eq!(native["HEROIC_APP_RUNNER"], "gog");
    assert!(!native.contains_key("WINEPREFIX"));

    let wine = |uses_umu| {
        WineContext::new(
            WineInstallation {
                bin: "/w/proton".into(),
                name: "Proton".into(),
                kind: WineKind::Proton,
                ..Default::default()
            },
            PathBuf::from("/prefixes/app"),
            uses_umu,
            PathBuf::from("/usr/bin/umu-run"),
        )
    };
    let windows = Target {
        platform: InstallPlatform::Windows,
        ..target
    };
    let direct = compose_env(&app, windows, &facts(Some(wine(false))));
    assert_eq!(direct["FIXED"], "1");
    // The database's GAMEID only goes to umu.
    assert_ne!(direct.get("GAMEID").map(String::as_str), Some("umu-123"));
    let umu = compose_env(&app, windows, &facts(Some(wine(true))));
    assert_eq!(umu["GAMEID"], "umu-123");

    // DLSS through MetalFX + DXMT: WINEDLLPATH_DXMT is set, DXMT's graphics
    // DLLs are forced to builtin, and MetalFX's NVIDIA DLLs override after.
    let mut mac = facts(Some(wine(false)));
    mac.dxmt.dll_dir = Some("/tools/dxmt/dxmt-v0.60-builtin".into());
    mac.metalfx.switch = Some("DXMT_ENABLE_NVEXT");
    let m = compose_env(&app, windows, &mac);
    assert_eq!(m["WINEDLLPATH_DXMT"], "/tools/dxmt/dxmt-v0.60-builtin");
    assert!(!m.contains_key("WINEDLLPATH_PREPEND") && !m.contains_key("WINEDLLPATH"));
    assert_eq!(m["DXMT_ENABLE_NVEXT"], "1");
    let ov = &m["WINEDLLOVERRIDES"];
    let want = "d3d11=b dxgi=b winemetal=b nvngx=n,b nvapi64=n,b dinput8=n,b";
    assert!(want.split(' ').all(|s| ov.contains(s)), "{ov}");

    // An AppImage FUSE can't mount unpacks itself, unless the game's
    // variables say otherwise.
    let mut appimage = facts(None);
    appimage.appimage = Some(("APPIMAGE_EXTRACT_AND_RUN".into(), "1".into()));
    assert_eq!(
        compose_env(&app, target, &appimage)["APPIMAGE_EXTRACT_AND_RUN"],
        "1"
    );
    appimage
        .settings
        .environment_options
        .push(irori_settings_schema::EnvVar {
            key: "APPIMAGE_EXTRACT_AND_RUN".into(),
            value: "0".into(),
        });
    assert_eq!(
        compose_env(&app, target, &appimage)["APPIMAGE_EXTRACT_AND_RUN"],
        "0"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn missing_gamemode_is_skipped() {
    if which::which("gamemoderun").is_ok() {
        return;
    }
    let gs = GameSettings {
        use_game_mode: true,
        ..Default::default()
    };
    let parts = wrapper_parts(
        &gs,
        &hud::launch_env::HudLaunchPlan::default(),
        false,
        &HostEnv::default(),
        None,
    )
    .await
    .expect("missing gamemoderun must not block launch");
    assert_eq!(parts.gamemode, None);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn missing_gamescope_fails() {
    if which::which("gamescope").is_ok() {
        return;
    }
    let gs = GameSettings {
        gamescope: irori_settings_schema::GamescopeSettings {
            enabled: Some(true),
            ..Default::default()
        },
        ..Default::default()
    };
    let err = wrapper_parts(
        &gs,
        &hud::launch_env::HudLaunchPlan::default(),
        false,
        &HostEnv::default(),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("gamescope"));
}

#[tokio::test]
async fn native_launch_applies_disabled_hud_env_and_removals() {
    let id = GameId::new(Runner::Gog, "app");
    let g = game();
    let mut gs = GameSettings::default();
    gs.game_hud.mode = irori_settings_schema::GameHudMode::Disabled;
    gs.environment_options.push(irori_settings_schema::EnvVar {
        key: "MANGOHUD_CONFIG".into(),
        value: "fps".into(),
    });
    let target = Target {
        id: &id,
        game: &g,
        platform: irori_core::HostPlatform::current().native(),
    };
    let le = prepare_launch(&AppSettings::default(), &gs, target, &OpContext::detached())
        .await
        .unwrap();
    if cfg!(target_os = "linux") {
        assert_eq!(le.env["DISABLE_MANGOHUD"], "1");
        assert_eq!(le.env["MANGOHUD"], "0");
        assert!(!le.env.contains_key("MANGOHUD_CONFIG"));
        assert!(le.env_remove.contains(&"MANGOHUD_CONFIG".into()));
        assert!(le.env_remove.contains(&"MANGOHUD_CONFIGFILE".into()));
        assert!(le.env_remove.contains(&"MANGOHUD_PRESETSFILE".into()));
    } else if cfg!(target_os = "macos") {
        assert_eq!(le.env["MTL_HUD_ENABLED"], "0");
        assert!(le.env_remove.contains(&"MTL_HUD_ALIGNMENT".into()));
    }
}

#[test]
fn settings_lookup_uses_recorded_prefix() {
    let gs = GameSettings {
        launcher_args: "unique-for-test".into(),
        ..Default::default()
    };
    assert!(resolve_for_settings(&gs).is_none());
    let wine = WineInstallation {
        bin: "/w/bin/wine".into(),
        ..Default::default()
    };
    ACTIVE
        .lock()
        .insert(fingerprint(&gs), (wine.clone(), "/pfx/a".into()));
    let (w, p) = resolve_for_settings(&gs).unwrap();
    assert_eq!(w, wine);
    assert_eq!(p, PathBuf::from("/pfx/a"));
}

#[test]
fn build_prefix_command_adds_external_paths_to_steam_compat_mounts() {
    let id = GameId::new(Runner::Zoom, "ubersoldier");
    let g = GameInfo {
        app_name: "ubersoldier".into(),
        title: "UberSoldier".into(),
        ..Default::default()
    };
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Windows,
    };
    let proton = WineInstallation {
        bin: "/opt/proton/proton".into(),
        name: "GE-Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    let wc = WineContext::new(
        proton,
        PathBuf::from("/home/u/Games/Prefixes/UberSoldier"),
        true,
        PathBuf::from("/usr/bin/umu-run"),
    );
    let argv = vec![
        "/mnt/games/.zoom-download/1/setup_ubersoldier.exe".into(),
        "/VERYSILENT".into(),
        r"/DIR=Z:\mnt\games\UberSoldier".into(),
        r"/LOADINF=Z:\mnt\games\.zoom-download\1\zoom_installer.inf".into(),
        r"/LOG=Z:\mnt\games\.zoom-download\1\installer.log".into(),
        r"/EXTRA=Z:\home\u\Games\InsideHome".into(),
    ];
    let cmd = build_prefix_command_with_home(target, argv, true, &wc, Some(Path::new("/home/u")));
    assert_eq!(cmd.run_step, Some("Running installer"));
    assert_eq!(
        cmd.env.get("STEAM_COMPAT_MOUNTS").map(String::as_str),
        Some("/mnt/games/.zoom-download/1:/mnt/games/UberSoldier")
    );
    let detached = build_prefix_command_with_home(
        target,
        vec!["winecfg".into()],
        false,
        &wc,
        Some(Path::new("/home/u")),
    );
    assert_eq!(detached.run_step, None);

    // Paths inside $HOME do not need STEAM_COMPAT_MOUNTS.
    let home_only = vec![
        "/home/u/Games/.zoom-download/1/setup.exe".into(),
        r"/DIR=Z:\home\u\Games\UberSoldier".into(),
    ];
    let cmd_home =
        build_prefix_command_with_home(target, home_only, true, &wc, Some(Path::new("/home/u")));
    assert!(!cmd_home.env.contains_key("STEAM_COMPAT_MOUNTS"));

    // Plain Wine without umu does not set STEAM_COMPAT_MOUNTS.
    let plain_wine = WineContext::new(
        WineInstallation {
            bin: "/usr/bin/wine".into(),
            name: "Wine".into(),
            kind: WineKind::Wine,
            ..Default::default()
        },
        PathBuf::from("/home/u/Games/Prefixes/UberSoldier"),
        false,
        PathBuf::new(),
    );
    let cmd_wine = build_prefix_command_with_home(
        target,
        vec![
            "/mnt/games/setup.exe".into(),
            r"/DIR=Z:\mnt\games\Out".into(),
        ],
        true,
        &plain_wine,
        Some(Path::new("/home/u")),
    );
    assert!(!cmd_wine.env.contains_key("STEAM_COMPAT_MOUNTS"));
}

#[test]
fn build_prefix_command_uses_resolved_umu_game_id_and_preserves_user_override() {
    let game = GameInfo {
        runner: Some(Runner::Itch),
        app_name: "grimoire".into(),
        title: "Grimoire".into(),
        ..Default::default()
    };
    let id = GameId::new(Runner::Itch, "grimoire");
    let target = Target {
        id: &id,
        game: &game,
        platform: InstallPlatform::Windows,
    };
    let wc = WineContext::new(
        WineInstallation {
            bin: "/p/GE/proton".into(),
            name: "GE-Proton".into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        PathBuf::from("/prefixes/grimoire"),
        true,
        PathBuf::from("/usr/bin/umu-run"),
    )
    .with_umu_identity(Some("umu-650670".into()), Some("itchio".into()));

    let cmd = build_prefix_command_with_home(
        target,
        vec!["/tmp/setup.exe".into()],
        true,
        &wc,
        Some(Path::new("/home/u")),
    );
    assert_eq!(
        cmd.env.get("GAMEID").map(String::as_str),
        Some("umu-650670")
    );
    assert_eq!(cmd.env.get("STORE").map(String::as_str), Some("itchio"));

    let host = env::HostEnv::default();
    let spec = prefix::wine_spec(
        &AppSettings::default(),
        &GameSettings::default(),
        &wc,
        &cmd,
        &host,
    );
    assert_eq!(
        spec.env.get("GAMEID").map(String::as_str),
        Some("umu-650670")
    );
    assert_eq!(spec.env.get("STORE").map(String::as_str), Some("itchio"));

    let mut custom = GameSettings::default();
    custom
        .environment_options
        .push(irori_settings_schema::EnvVar {
            key: "GAMEID".into(),
            value: "umu-0".into(),
        });
    let overridden = prefix::wine_spec(&AppSettings::default(), &custom, &wc, &cmd, &host);
    assert_eq!(
        overridden.env.get("GAMEID").map(String::as_str),
        Some("umu-0")
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn mangohud_user_config_skips_config_files_unless_irori_overrides_timing() {
    let dir = tempfile::tempdir().unwrap();
    let paths = irori_core::Paths::under(dir.path());
    let mut app = AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::MangoHudUserConfig;
    let id = GameId::new(Runner::Gog, "mh-user-cfg");
    let g = game();
    let mut gs = GameSettings::default();
    gs.environment_options.push(irori_settings_schema::EnvVar {
        key: "MANGOHUD_CONFIG".into(),
        value: "read_cfg,fps".into(),
    });

    // Plan writes no Irori-managed config files and preserves MANGOHUD_CONFIG.
    let plan = prepare_hud_plan_for_paths(
        &paths,
        &app,
        &gs,
        Some(&id),
        InstallPlatform::Linux,
        false,
        true,
    )
    .await
    .unwrap();
    assert!(plan.external_config);
    assert_eq!(plan.env_set.get("MANGOHUD").map(String::as_str), Some("1"));
    assert!(!plan.env_set.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!plan.env_set.contains_key("MANGOHUD_PRESETSFILE"));
    assert!(!plan.env_remove.iter().any(|k| k == "MANGOHUD_CONFIG"));
    assert!(!paths.mangohud_config_file("global").exists());
    assert!(!paths.mangohud_presets_file("global").exists());

    // Gamescope uses --mangoapp and still writes no config files.
    let gs_plan = prepare_hud_plan_for_paths(
        &paths,
        &app,
        &gs,
        Some(&id),
        InstallPlatform::Linux,
        true,
        true,
    )
    .await
    .unwrap();
    assert!(gs_plan.external_config);
    assert!(gs_plan.use_mangoapp);
    assert!(!gs_plan.env_set.contains_key("MANGOHUD"));
    assert!(!gs_plan.env_set.contains_key("MANGOHUD_CONFIGFILE"));

    // Preview launch without FPS cap or VSync skips session file generation completely.
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Linux,
    };
    let preview = preview_launch(&app, &gs, target).await.unwrap();
    let preview_env: std::collections::BTreeMap<&str, &str> = preview
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(preview_env.get("MANGOHUD").copied(), Some("1"));
    assert!(!preview_env.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!preview_env.contains_key("MANGOHUD_PRESETSFILE"));
    assert_eq!(
        preview_env.get("MANGOHUD_CONFIG").copied(),
        Some("read_cfg,fps")
    );

    // With an Irori FPS cap via MangoHud, session file generation kicks in so the limiter applies.
    let capped = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        ..Default::default()
    };
    let capped_preview = preview_launch(&app, &capped, target).await.unwrap();
    let capped_env: std::collections::BTreeMap<&str, &str> = capped_preview
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(capped_env.get("MANGOHUD").copied(), Some("1"));
    assert!(
        capped_env.contains_key("MANGOHUD_CONFIGFILE"),
        "expected session file when MangoHud applies Irori FPS limit"
    );
    assert!(!capped_env.contains_key("MANGOHUD_PRESETSFILE"));
}

#[cfg(target_os = "linux")]
#[test]
fn frame_limits_keeps_mangohud_in_standalone_gamescope_without_nesting_gamescope() {
    let mut gs = GameSettings {
        enable_dxvk_fps_limit: true,
        dxvk_fps_cap: "60".into(),
        fps_limiter: irori_settings_schema::FpsLimiter::Auto,
        ..Default::default()
    };
    gs.gamescope.enabled = Some(true);
    let mut plan = hud::launch_env::HudLaunchPlan::default();
    plan.env_set.insert("MANGOHUD".into(), "1".into());

    let app = AppSettings::default();
    // SteamOS Game Mode owns both gamescope and mangoapp.
    let (_, deck_limit, deck_mango) =
        frame_limits(&app, &gs, InstallPlatform::Linux, true, true, &plan);
    assert!(deck_limit.is_none());
    assert!(!deck_mango.loads);

    // Irori standalone session on gamescope avoids nested gamescope, while
    // keeping Irori's own MangoHud HUD and limiter active.
    let (standalone_gs, standalone_limit, standalone_mango) =
        frame_limits(&app, &gs, InstallPlatform::Linux, false, true, &plan);
    assert_eq!(
        standalone_limit.map(|l| l.limiter),
        Some(frame_limit::Limiter::MangoHud)
    );
    assert!(standalone_mango.loads && standalone_mango.shown);
    assert!(!standalone_gs.gamescope.enable_limiter);

    // Regular desktop or KWin/Sway session can still pick per-game gamescope
    // when requested (Auto prefers MangoHud for live FPS cap updates).
    let mut gs_explicit = gs.clone();
    gs_explicit.fps_limiter = irori_settings_schema::FpsLimiter::Gamescope;
    let (_, standalone_explicit, _) = frame_limits(
        &app,
        &gs_explicit,
        InstallPlatform::Linux,
        false,
        true,
        &plan,
    );
    assert_eq!(
        standalone_explicit.map(|l| l.limiter),
        Some(frame_limit::Limiter::MangoHud)
    );
    let (_, normal_limit, _) = frame_limits(
        &app,
        &gs_explicit,
        InstallPlatform::Linux,
        false,
        false,
        &plan,
    );
    assert_eq!(
        normal_limit.map(|l| l.limiter),
        Some(frame_limit::Limiter::Gamescope)
    );
}

#[test]
fn compose_env_emits_vkbasalt_config_and_mako_layer_dir() {
    let id = GameId::new(Runner::Gog, "diablo4");
    let g = game();
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Linux,
    };
    let mut f = facts(None);
    f.vkbasalt_config = Some(PathBuf::from("/data/vkbasalt/gog_diablo4.conf"));
    f.vkbasalt_layer_dir = Some(PathBuf::from(
        "/home/u/.local/share/mako-render/vulkan/vkbasalt.d",
    ));
    let vars = compose_env(&AppSettings::default(), target, &f);
    assert_eq!(vars["ENABLE_VKBASALT"], "1");
    assert_eq!(
        vars["VKBASALT_CONFIG_FILE"],
        "/data/vkbasalt/gog_diablo4.conf"
    );
    assert_eq!(
        vars["VK_ADD_IMPLICIT_LAYER_PATH"],
        "/home/u/.local/share/mako-render/vulkan/vkbasalt.d"
    );
}

#[test]
fn mako_mangohud_vkbasalt_conflict_disables_vkbasalt_and_marks_env_remove() {
    let mut settings = GameSettings::default();
    settings.lsfg.enabled = true;
    settings.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    settings.vkbasalt.enabled = true;
    settings.vkbasalt.cas = 50;
    settings
        .environment_options
        .push(irori_settings_schema::EnvVar {
            key: "ENABLE_VKBASALT".into(),
            value: "1".into(),
        });
    settings
        .environment_options
        .push(irori_settings_schema::EnvVar {
            key: "VKBASALT_CONFIG_FILE".into(),
            value: "/tmp/custom.conf".into(),
        });
    settings
        .environment_options
        .push(irori_settings_schema::EnvVar {
            key: "OTHER_VAR".into(),
            value: "keep".into(),
        });

    let mut hud_plan = hud::launch_env::HudLaunchPlan::default();
    hud_plan.env_set.insert("MANGOHUD".into(), "1".into());
    let mango = MangoUse {
        loads: true,
        shown: true,
        limit_only: false,
        uses_session_file: true,
    };
    let host = HostEnv::default();

    assert!(launch_prep::resolve_mako_vkbasalt_conflict(
        &mut settings,
        mango,
        &mut hud_plan,
        &host,
    ));
    assert!(
        hud_plan.env_remove.iter().any(|k| k == "ENABLE_VKBASALT"),
        "conflict resolution must mark ENABLE_VKBASALT for removal"
    );
    assert!(
        hud_plan
            .env_remove
            .iter()
            .any(|k| k == "VKBASALT_CONFIG_FILE"),
        "conflict resolution must mark VKBASALT_CONFIG_FILE for removal"
    );
    assert!(
        settings
            .environment_options
            .iter()
            .all(|v| v.key != "ENABLE_VKBASALT" && v.key != "VKBASALT_CONFIG_FILE"),
        "conflict resolution must strip user vkBasalt env overrides"
    );
    assert!(
        settings
            .environment_options
            .iter()
            .any(|v| v.key == "OTHER_VAR" && v.value == "keep")
    );

    // Composed launch env has MangoHud but no vkBasalt variables when disabled.
    let id = GameId::new(Runner::Gog, "mako_conflict");
    let g = game();
    let target = Target {
        id: &id,
        game: &g,
        platform: InstallPlatform::Linux,
    };
    let mut f = facts(None);
    f.settings = settings;
    f.mango = mango;
    f.hud_plan = hud_plan;
    f.vkbasalt_config = None;
    f.vkbasalt_layer_dir = None;
    let vars = compose_env(&AppSettings::default(), target, &f);
    assert_eq!(vars.get("MANGOHUD").map(String::as_str), Some("1"));
    assert!(!vars.contains_key("ENABLE_VKBASALT"));
    assert!(!vars.contains_key("VKBASALT_CONFIG_FILE"));
}

#[test]
fn mako_vkbasalt_without_mangohud_and_lsfg_with_both_do_not_conflict() {
    let host = HostEnv::default();

    // MAKO + vkBasalt with MangoHud explicitly disabled -> no conflict.
    let mut mako_no_hud = GameSettings::default();
    mako_no_hud.lsfg.enabled = true;
    mako_no_hud.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    mako_no_hud.vkbasalt.enabled = true;
    mako_no_hud.vkbasalt.cas = 40;
    let mut disabled_plan = hud::launch_env::HudLaunchPlan::default();
    disabled_plan
        .env_set
        .insert("DISABLE_MANGOHUD".into(), "1".into());
    disabled_plan.env_set.insert("MANGOHUD".into(), "0".into());
    assert!(!launch_prep::resolve_mako_vkbasalt_conflict(
        &mut mako_no_hud,
        MangoUse::default(),
        &mut disabled_plan,
        &host,
    ));
    assert!(
        !disabled_plan
            .env_remove
            .iter()
            .any(|k| k == "ENABLE_VKBASALT")
    );

    // lsfg-vk + MangoHud + vkBasalt -> no conflict (MAKO-specific restriction).
    let mut lsfg = GameSettings::default();
    lsfg.lsfg.enabled = true;
    lsfg.lsfg.layer = irori_settings_schema::LAYER_LSFG_VK.into();
    lsfg.vkbasalt.enabled = true;
    lsfg.vkbasalt.cas = 40;
    let mut hud_plan = hud::launch_env::HudLaunchPlan::default();
    hud_plan.env_set.insert("MANGOHUD".into(), "1".into());
    let mango = MangoUse {
        loads: true,
        shown: true,
        limit_only: false,
        uses_session_file: true,
    };
    assert!(!launch_prep::resolve_mako_vkbasalt_conflict(
        &mut lsfg,
        mango,
        &mut hud_plan,
        &host,
    ));

    // MAKO + MangoHud without vkBasalt -> no conflict.
    let mut mako_no_shaders = GameSettings::default();
    mako_no_shaders.lsfg.enabled = true;
    mako_no_shaders.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    assert!(!launch_prep::resolve_mako_vkbasalt_conflict(
        &mut mako_no_shaders,
        mango,
        &mut hud_plan,
        &host,
    ));
}
