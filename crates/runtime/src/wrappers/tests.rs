use super::*;
use irori_core_io::gamescope_caps::{
    parse_gamescope_version, parse_gamescope_version_output as parse_gamescope_output,
};
use irori_settings_schema::Wrapper;

#[test]
fn gamescope_version_ignores_the_compiler() {
    let output = "[gamescope] [Info] console: gamescope version 3.17.1 (gcc 16.2.0)\n";
    assert_eq!(parse_gamescope_version(output), Some("3.17.1"));
    assert_eq!(
        parse_gamescope_version("gamescope version 3.16.24"),
        Some("3.16.24")
    );
    assert_eq!(
        parse_gamescope_version("gamescope version 3.17.1-rc1 (clang 20.1.0)"),
        Some("3.17.1-rc1")
    );
}

#[test]
fn gamescope_version_handles_colored_logs_after_a_warning() {
    let output = "warning: preload failed\n\
        [gamescope] [\x1b[0;34mInfo\x1b[0m]  \x1b[0;37mconsole:\x1b[0m \
        gamescope version 3.17.1 (gcc 16.2.0)\n";
    assert_eq!(parse_gamescope_version(output), Some("3.17.1"));
}

#[test]
fn gamescope_version_stops_at_the_end_of_the_line() {
    let output = "gamescope version \n[gamescope] [Warn] fallback\n";
    assert_eq!(parse_gamescope_version(output), None);
    assert_eq!(parse_gamescope_version("gamescope version\n"), None);
}

#[test]
fn gamescope_version_rejects_compiler_details_without_a_version() {
    let output = "gamescope version  (gcc 16.2.0)";
    assert_eq!(parse_gamescope_version(output), None);
}

#[test]
fn gamescope_version_preserves_the_short_output_fallback() {
    assert_eq!(parse_gamescope_version("gamescope 3.17.1"), Some("3.17.1"));
    assert_eq!(parse_gamescope_version("3.17.1"), Some("3.17.1"));
    assert_eq!(parse_gamescope_version("  \n"), None);
    assert_eq!(
        parse_gamescope_version("vulkan: failed to open device\n"),
        None
    );
}

#[test]
fn parse_gamescope_output_combines_nonempty_stdout_with_stderr() {
    let stdout = "MESA-INTEL: warning: performance query unavailable\n";
    let stderr = "[gamescope] [Info] console: gamescope version 3.17.1 (gcc 16.2.0)\n";
    assert_eq!(
        parse_gamescope_output(stdout, stderr),
        Some("3.17.1".into())
    );
    assert_eq!(parse_gamescope_output("", stderr), Some("3.17.1".into()));
    assert_eq!(
        parse_gamescope_output("gamescope 3.16.2\n", ""),
        Some("3.16.2".into())
    );
    assert_eq!(
        parse_gamescope_output("warning: unknown", "error: no display"),
        None
    );
}

#[test]
fn any_gamescope_option_enables_it() {
    let mut gs = GamescopeSettings::default();
    assert!(!gamescope_enabled(&gs));
    gs.additional_options = "  ".into();
    assert!(!gamescope_enabled(&gs));
    gs.additional_options = "--hdr-enabled".into();
    assert!(gamescope_enabled(&gs));
    assert_eq!(gamescope_args(&gs, false, true), ["--hdr-enabled", "--"]);
    let grab = GamescopeSettings {
        enable_force_grab_cursor: true,
        ..Default::default()
    };
    assert!(gamescope_enabled(&grab));
}

#[test]
fn the_switch_decides_when_it_is_set() {
    let on = GamescopeSettings {
        enabled: Some(true),
        window_type: "borderless".into(),
        game_width: "1920".into(),
        game_height: "1080".into(),
        ..Default::default()
    };
    assert!(gamescope_enabled(&on));
    assert_eq!(
        gamescope_args(&on, false, true),
        ["-w", "1920", "-h", "1080", "-b", "--"]
    );
    let off = GamescopeSettings {
        enabled: Some(false),
        enable_upscaling: true,
        enable_limiter: true,
        ..Default::default()
    };
    assert!(!gamescope_enabled(&off));
}

fn scope() -> GamescopeSettings {
    GamescopeSettings {
        enabled: None,
        enable_upscaling: true,
        enable_limiter: true,
        enable_force_grab_cursor: true,
        enable_hdr: false,
        window_type: "borderless".into(),
        game_width: "1280".into(),
        game_height: "720".into(),
        upscale_width: "2560".into(),
        upscale_height: "".into(),
        upscale_method: "fsr".into(),
        fps_limiter: "60".into(),
        fps_limiter_no_focus: "15".into(),
        additional_options: "--hdr-enabled -e".into(),
        ..Default::default()
    }
}

#[test]
fn gamescope_new_cli() {
    assert_eq!(
        gamescope_args(&scope(), true, true),
        vec![
            "-w",
            "1280",
            "-h",
            "720",
            "-W",
            "2560",
            "-F",
            "fsr",
            "-b",
            "-r",
            "60",
            "--framerate-limit",
            "60",
            "-o",
            "15",
            "--force-grab-cursor",
            "--mangoapp",
            "--hdr-enabled",
            "-e",
            "--"
        ]
    );
}

#[test]
fn gamescope_old_cli_and_methods() {
    let mut gs = scope();
    gs.enable_limiter = false;
    gs.enable_force_grab_cursor = false;
    gs.additional_options.clear();
    gs.window_type = "fullscreen".into();
    assert_eq!(
        gamescope_args(&gs, false, false),
        vec!["-w", "1280", "-h", "720", "-W", "2560", "-U", "-f", "--"]
    );
    for (method, new, old) in [
        ("nis", vec!["-F", "nis"], vec!["-Y"]),
        ("integer", vec!["-S", "integer"], vec!["-i"]),
        ("stretch", vec!["-S", "stretch"], vec![]),
    ] {
        let g = GamescopeSettings {
            enable_upscaling: true,
            upscale_method: method.into(),
            window_type: "windowed".into(),
            ..Default::default()
        };
        let mut n: Vec<&str> = new.clone();
        n.push("--");
        let mut o: Vec<&str> = old.clone();
        o.push("--");
        assert_eq!(gamescope_args(&g, false, true), n);
        assert_eq!(gamescope_args(&g, false, false), o);
    }
}

#[test]
fn parse_wrapper_argv_splits_multiword_exe_and_strips_command_placeholder() {
    assert_eq!(
        parse_wrapper_argv(&Wrapper {
            exe: "game-performance %command%".into(),
            args: String::new(),
        }),
        vec!["game-performance"]
    );
    assert_eq!(
        parse_wrapper_argv(&Wrapper {
            exe: "scb --".into(),
            args: String::new(),
        }),
        vec!["scb", "--"]
    );
    assert_eq!(
        parse_wrapper_argv(&Wrapper {
            exe: "scb".into(),
            args: "-- %command%".into(),
        }),
        vec!["scb", "--"]
    );
    assert_eq!(
        parse_wrapper_argv(&Wrapper {
            exe: "env FOO=1 game-performance".into(),
            args: "%command%".into(),
        }),
        vec!["env", "FOO=1", "game-performance"]
    );
    assert!(
        parse_wrapper_argv(&Wrapper {
            exe: "%command%".into(),
            args: String::new(),
        })
        .is_empty()
    );
}

#[test]
fn is_outer_sandbox_wrapper_matches_allowlist_by_basename() {
    for allowed in [
        "game-performance",
        "/usr/bin/game-performance",
        "scopebuddy",
        "/usr/local/bin/scopebuddy",
        "scb",
        "/usr/bin/scb",
        "gamescope",
        "/usr/bin/gamescope",
        "gamemoderun",
        "/usr/bin/gamemoderun",
    ] {
        assert!(
            is_outer_sandbox_wrapper(allowed),
            "expected outer: {allowed}"
        );
    }
    for inner in [
        "mangohud",
        "/usr/bin/mangohud",
        "obs-gamecapture",
        "env",
        "strace",
        "",
    ] {
        assert!(!is_outer_sandbox_wrapper(inner), "expected inner: {inner}");
    }
}

#[test]
fn wrapper_order() {
    let gs = GameSettings {
        wrapper_options: vec![
            Wrapper {
                exe: "strace".into(),
                args: r#"-f -o "/tmp/a b""#.into(),
            },
            Wrapper {
                exe: " ".into(),
                args: "x".into(),
            },
        ],
        ..Default::default()
    };
    let mut parts = WrapperParts {
        gamescope: vec!["/usr/bin/gamescope".into(), "-f".into(), "--".into()],
        mangohud: vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
        gamemode: Some("/usr/bin/gamemoderun".into()),
        steam_runtime: vec!["/usr/bin/umu-run".into()],
        sandbox: Vec::new(),
        frame_generation: Vec::new(),
    };
    assert_eq!(
        setup_wrappers(&gs, &parts),
        vec![
            vec!["/usr/bin/gamescope", "-f", "--"],
            vec!["strace", "-f", "-o", "/tmp/a b"],
            vec!["/usr/bin/gamemoderun"],
            vec!["/usr/bin/umu-run"],
        ]
    );
    parts.gamescope.clear();
    assert_eq!(
        setup_wrappers(&gs, &parts),
        vec![
            vec!["strace", "-f", "-o", "/tmp/a b"],
            vec!["/usr/bin/mangohud", "--dlsym"],
            vec!["/usr/bin/gamemoderun"],
            vec!["/usr/bin/umu-run"],
        ]
    );
    // MAKO's launcher sits inside the user's wrappers, around MangoHud.
    parts.frame_generation = vec!["/home/u/.local/bin/mako-launch".into()];
    assert_eq!(
        setup_wrappers(&gs, &parts)[1..3],
        [
            vec!["/home/u/.local/bin/mako-launch"],
            vec!["/usr/bin/mangohud", "--dlsym"],
        ]
    );
    assert!(setup_wrappers(&GameSettings::default(), &WrapperParts::default()).is_empty());
}

#[test]
fn skips_mangohud_wrapper_when_user_already_configured_one() {
    for (exe, args, expected) in [
        ("mangohud", "--dlsym", vec!["mangohud", "--dlsym"]),
        (
            "/usr/bin/mangohud",
            "--dlsym",
            vec!["/usr/bin/mangohud", "--dlsym"],
        ),
        ("mangohud --dlsym", "", vec!["mangohud", "--dlsym"]),
    ] {
        let gs = GameSettings {
            wrapper_options: vec![Wrapper {
                exe: exe.into(),
                args: args.into(),
            }],
            ..Default::default()
        };
        let parts = WrapperParts {
            mangohud: vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
            gamemode: Some("/usr/bin/gamemoderun".into()),
            ..Default::default()
        };
        assert_eq!(
            setup_wrappers(&gs, &parts),
            vec![expected, vec!["/usr/bin/gamemoderun"]]
        );
    }
}

#[test]
fn the_sandbox_holds_everything_but_gamescope_and_gamemode() {
    let gs = GameSettings {
        wrapper_options: vec![Wrapper {
            exe: "strace".into(),
            args: "-f".into(),
        }],
        ..Default::default()
    };
    let parts = WrapperParts {
        gamescope: vec!["/usr/bin/gamescope".into(), "--".into()],
        mangohud: vec!["/usr/bin/mangohud".into()],
        gamemode: Some("/usr/bin/gamemoderun".into()),
        steam_runtime: vec!["/usr/bin/umu-run".into()],
        sandbox: vec!["/usr/bin/bwrap".into(), "--unshare-net".into(), "--".into()],
        ..Default::default()
    };
    assert_eq!(
        setup_wrappers(&gs, &parts),
        vec![
            vec!["/usr/bin/gamescope", "--"],
            vec!["/usr/bin/gamemoderun"],
            vec!["/usr/bin/bwrap", "--unshare-net", "--"],
            vec!["strace", "-f"],
            vec!["/usr/bin/umu-run"],
        ]
    );
}

#[test]
fn sandbox_places_allowlisted_host_wrappers_outside_and_others_inside() {
    let gs = GameSettings {
        wrapper_options: vec![
            Wrapper {
                exe: "scb --".into(),
                args: String::new(),
            },
            Wrapper {
                exe: "game-performance %command%".into(),
                args: String::new(),
            },
            Wrapper {
                exe: "obs-gamecapture".into(),
                args: String::new(),
            },
            Wrapper {
                exe: "env".into(),
                args: "FOO=1".into(),
            },
            Wrapper {
                exe: "mangohud".into(),
                args: "--dlsym".into(),
            },
        ],
        ..Default::default()
    };
    let parts = WrapperParts {
        gamemode: Some("/usr/bin/gamemoderun".into()),
        steam_runtime: vec!["/usr/bin/umu-run".into()],
        sandbox: vec!["/usr/bin/bwrap".into(), "--unshare-net".into(), "--".into()],
        ..Default::default()
    };
    assert_eq!(
        setup_wrappers(&gs, &parts),
        vec![
            vec!["scb", "--"],
            vec!["game-performance"],
            vec!["/usr/bin/gamemoderun"],
            vec!["/usr/bin/bwrap", "--unshare-net", "--"],
            vec!["obs-gamecapture"],
            vec!["env", "FOO=1"],
            vec!["mangohud", "--dlsym"],
            vec!["/usr/bin/umu-run"],
        ]
    );
}

#[test]
fn sandbox_preserves_empty_setenv_values() {
    let gs = GameSettings {
        wrapper_options: vec![Wrapper {
            exe: "strace".into(),
            args: r#"-f """#.into(),
        }],
        ..Default::default()
    };
    let parts = WrapperParts {
        sandbox: vec![
            "/usr/bin/bwrap".into(),
            "--clearenv".into(),
            "--setenv".into(),
            "LANG".into(),
            "en_US.UTF-8".into(),
            "--setenv".into(),
            "LANGUAGE".into(),
            "".into(),
            "--setenv".into(),
            "LC_COLLATE".into(),
            "C.UTF-8".into(),
            "--".into(),
        ],
        ..Default::default()
    };
    let chain = setup_wrappers(&gs, &parts);
    assert_eq!(chain[0], parts.sandbox);
    assert_eq!(chain[1], vec!["strace", "-f"]);
    assert!(shell_join(&chain[0]).contains("--setenv LANGUAGE '' --setenv LC_COLLATE"));
}

#[test]
fn joins_like_shlex() {
    let argv = vec![
        "strace".to_string(),
        "-o".into(),
        "/tmp/a b".into(),
        "it's".into(),
        "".into(),
    ];
    assert_eq!(shell_join(&argv), r#"strace -o '/tmp/a b' 'it'"'"'s' ''"#);
}

#[test]
fn gamescope_hdr_toggle_emits_flag_once() {
    let mut gs = GamescopeSettings {
        enable_hdr: true,
        ..Default::default()
    };
    assert!(gs.is_enabled());
    let args = gamescope_args(&gs, false, true);
    assert_eq!(
        args.iter()
            .filter(|a| a.as_str() == "--hdr-enabled")
            .count(),
        1
    );

    gs.additional_options = "--hdr-enabled --adaptive-sync".into();
    let dedup = gamescope_args(&gs, false, true);
    assert_eq!(
        dedup
            .iter()
            .filter(|a| a.as_str() == "--hdr-enabled")
            .count(),
        1
    );
    assert!(dedup.contains(&"--adaptive-sync".to_string()));
}

#[test]
fn gamescope_vrr_sharpness_output_and_wayland_flags_deduplicate() {
    let mut gs = GamescopeSettings {
        enabled: Some(true),
        enable_upscaling: true,
        upscale_method: "fsr".into(),
        sharpness: "25".into(),
        prefer_output: "DP-1".into(),
        enable_adaptive_sync: true,
        expose_wayland: true,
        steam_integration: true,
        ..Default::default()
    };
    let args = gamescope_args(&gs, false, true);
    assert!(args.windows(2).any(|w| w == ["--sharpness", "20"]));
    assert!(args.windows(2).any(|w| w == ["--prefer-output", "DP-1"]));
    assert!(args.contains(&"--adaptive-sync".to_string()));
    assert!(args.contains(&"--expose-wayland".to_string()));
    assert!(args.contains(&"-e".to_string()));

    // Deduplicate if the user already put the same flags in additional_options.
    gs.additional_options = "--adaptive-sync --sharpness 3 -O HDMI-A-1 -e".into();
    let dedup = gamescope_args(&gs, false, true);
    assert_eq!(
        dedup
            .iter()
            .filter(|a| a.as_str() == "--adaptive-sync")
            .count(),
        1
    );
    assert_eq!(
        dedup.iter().filter(|a| a.as_str() == "--sharpness").count(),
        1
    );
    assert!(!dedup.contains(&"--prefer-output".to_string()));
    assert_eq!(dedup.iter().filter(|a| a.as_str() == "-e").count(), 1);
}

#[test]
fn host_gamescope_prefix_and_env_forwarding() {
    use std::path::PathBuf;

    let mut local =
        gamescope_wrapper_prefix(&GamescopeBin::Local(PathBuf::from("/usr/bin/gamescope")));
    local.extend(["-f".into(), "--".into()]);
    let mut vars = crate::env::EnvMap::new();
    vars.insert("WINEPREFIX".into(), "/home/u/pfx".into());
    vars.insert("PROTONPATH".into(), "/home/u/proton".into());
    vars.insert("MANGOHUD_CONFIGFILE".into(), "/tmp/mh.conf".into());
    vars.insert("EMPTY_VAL".into(), String::new());
    let env_remove = vec!["MANGOHUD".into(), "DISABLE_MANGOHUD".into()];

    // Local gamescope is untouched because CommandSpec.env applies directly.
    let before_local = local.clone();
    attach_host_gamescope_env(&mut local, &vars, &env_remove);
    assert_eq!(local, before_local);

    // Host gamescope via flatpak-spawn receives --unset-env and --env before the binary.
    let mut host =
        gamescope_wrapper_prefix(&GamescopeBin::Host(PathBuf::from("/usr/bin/gamescope")));
    host.extend(["-f".into(), "--".into()]);
    attach_host_gamescope_env(&mut host, &vars, &env_remove);
    assert_eq!(
        host,
        vec![
            "flatpak-spawn",
            "--host",
            "--watch-bus",
            "--unset-env=MANGOHUD",
            "--unset-env=DISABLE_MANGOHUD",
            "--env=EMPTY_VAL=",
            "--env=MANGOHUD_CONFIGFILE=/tmp/mh.conf",
            "--env=PROTONPATH=/home/u/proton",
            "--env=WINEPREFIX=/home/u/pfx",
            "/usr/bin/gamescope",
            "-f",
            "--",
        ]
    );
}

#[test]
fn gamescope_version_does_not_present_an_error_as_an_installed_version() {
    assert_eq!(
        parse_gamescope_version("gamescope: unknown option --version"),
        None
    );
    assert_eq!(parse_gamescope_version("gamescope version invalid"), None);
    assert_eq!(
        parse_gamescope_version("warning: unknown\ngamescope 3.11.1"),
        Some("3.11.1")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn preview_selects_installed_cli_and_resolves_shared_hud_limits() {
    let mut app = irori_settings_schema::AppSettings::default();
    app.hud.mode = irori_settings_schema::GlobalHudMode::IroriProfile;
    app.hud.mangohud.fps_limit = Some(72);
    let mut game = GameSettings {
        gamescope: GamescopeSettings {
            enabled: Some(true),
            enable_upscaling: true,
            upscale_method: "nis".into(),
            upscale_width: "1600".into(),
            upscale_height: "900".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut probe = GamescopeProbe {
        installed: true,
        version: Some("3.11.1".into()),
        new_cli: false,
        has_mango: true,
        ..Default::default()
    };
    let (legacy, limit) = gamescope_preview(&app, &game, true, false, Some(&probe));
    assert_eq!(limit.map(|l| l.fps), Some(72));
    assert_eq!(legacy, "gamescope -W 1600 -H 900 -Y -f -r 72 --mangoapp --");
    probe.new_cli = true;
    let (modern, _) = gamescope_preview(&app, &game, true, false, Some(&probe));
    assert_eq!(
        modern,
        "gamescope -W 1600 -H 900 -F nis -f -r 72 --framerate-limit 72 --mangoapp --"
    );
    let (wine, limit) = gamescope_preview(&app, &game, false, false, Some(&probe));
    assert_eq!(
        limit.map(|l| l.limiter),
        Some(crate::frame_limit::Limiter::Dxvk)
    );
    assert!(!wine.contains("--framerate-limit"));
    game.gamescope.enabled = Some(false);
    let (inactive, _) = gamescope_preview(&app, &game, true, false, Some(&probe));
    assert_eq!(inactive, modern);
    assert!(!gamescope_enabled(&game.gamescope));
}

#[cfg(unix)]
#[tokio::test]
async fn gamescope_version_for_caches_positive_results_and_invalidates_on_change() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let count_file = tmp.path().join("invocations");
    let script = tmp.path().join("fake-gamescope");
    let body = format!(
        "#!/bin/sh\nprintf x >> '{}'\necho 'gamescope version 3.17.1'\n",
        count_file.display()
    );
    std::fs::write(&script, &body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let bin = GamescopeBin::Local(script.clone());
    assert_eq!(gamescope_version_for(&bin).await.as_deref(), Some("3.17.1"));
    assert_eq!(gamescope_version_for(&bin).await.as_deref(), Some("3.17.1"));
    assert_eq!(
        std::fs::read_to_string(&count_file).unwrap().len(),
        1,
        "second probe with identical binary metadata must hit cache"
    );

    // Replacing the binary with different size invalidates the cache immediately.
    let updated_body = format!(
        "#!/bin/sh\nprintf x >> '{}'\necho 'gamescope version 3.18.0 (updated)'\n",
        count_file.display()
    );
    std::fs::write(&script, &updated_body).unwrap();
    assert_eq!(gamescope_version_for(&bin).await.as_deref(), Some("3.18.0"));
    assert_eq!(std::fs::read_to_string(&count_file).unwrap().len(), 2);

    // Unrecognized/failing version output is not cached.
    let broken = tmp.path().join("broken-gamescope");
    std::fs::write(&broken, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        gamescope_version_for(&GamescopeBin::Local(broken)).await,
        None
    );
}

#[test]
fn gamescope_args_decouples_refresh_from_fps_cap_and_handles_sgsr_fallback() {
    let gs = GamescopeSettings {
        enabled: Some(true),
        enable_upscaling: true,
        upscale_method: "sgsr".into(),
        sharpness: "7".into(),
        enable_limiter: true,
        fps_limiter: "45".into(),
        refresh_rate: "90".into(),
        ..Default::default()
    };
    let anatase = GamescopeHelpCaps {
        new_cli: true,
        supports_sgsr: true,
        is_anatase: true,
        ..Default::default()
    };
    assert_eq!(
        gamescope_args_with_caps(&gs, false, anatase),
        vec![
            "-F",
            "sgsr",
            "-f",
            "-r",
            "90",
            "--framerate-limit",
            "45",
            "--sharpness",
            "7",
            "--"
        ]
    );

    // Mainline falls back -F sgsr -> -F fsr while keeping --sharpness and decoupled -r.
    let mainline = GamescopeHelpCaps {
        new_cli: true,
        supports_sgsr: false,
        is_anatase: false,
        ..Default::default()
    };
    assert_eq!(
        gamescope_args_with_caps(&gs, false, mainline),
        vec![
            "-F",
            "fsr",
            "-f",
            "-r",
            "90",
            "--framerate-limit",
            "45",
            "--sharpness",
            "7",
            "--"
        ]
    );

    // With frame_gen enabled and no explicit refresh rate, omit -r so 2x interpolation has headroom.
    let fg_gs = GamescopeSettings {
        enabled: Some(true),
        enable_limiter: true,
        fps_limiter: "45".into(),
        enable_frame_gen: true,
        ..Default::default()
    };
    assert_eq!(
        gamescope_args_with_caps(&fg_gs, false, anatase),
        vec!["-f", "--framerate-limit", "45", "--"]
    );
}

#[cfg(unix)]
#[tokio::test]
async fn detect_for_custom_anatase_and_missing_paths() {
    use std::os::unix::fs::PermissionsExt as _;

    let missing = GamescopeProbe::detect_for("/nonexistent/anatase-gamescope").await;
    assert!(!missing.installed);
    assert!(missing.custom_path_missing);

    let tmp = tempfile::tempdir().unwrap();
    let fake = tmp.path().join("gamescope-anatase");
    std::fs::write(
        &fake,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo 'gamescope version 3.16.2-anatase'\nelse\n  echo '-F, --filter upscale filter (linear, nearest, fsr, nis, pixel, sgsr)'\nfi\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let probe = GamescopeProbe::detect_for(fake.to_str().unwrap()).await;
    assert!(probe.installed);
    assert!(!probe.custom_path_missing);
    assert!(probe.new_cli);
    assert!(probe.supports_sgsr);
    assert!(probe.is_anatase);
    assert_eq!(probe.version.as_deref(), Some("3.16.2-anatase"));
    assert_eq!(probe.binary_path.as_deref(), Some(fake.as_path()));
}
