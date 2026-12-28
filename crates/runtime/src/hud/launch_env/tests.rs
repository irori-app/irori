use irori_settings_schema::{MangoHudProfile, MetalHudAlignment, MetalHudSettings};

use super::*;

#[test]
fn off_deck_mode_and_unsupported_emit_empty_plan() {
    let profile = ResolvedHud::MangoHudProfile(Box::default());
    for (backend, resolved, deck) in [
        (HudBackend::MangoHud, &ResolvedHud::Off, false),
        (HudBackend::MangoHud, &profile, true),
        (HudBackend::Unsupported, &profile, false),
    ] {
        let plan = build_hud_launch_plan(&HudLaunchInput {
            backend,
            resolved,
            config_file: Some(Path::new("/data/mangohud/global.conf")),
            presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
            mangohud_dir: Some(Path::new("/data/mangohud")),
            mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
            gamescope_enabled: false,
            deck_game_mode: deck,
        });
        assert_eq!(plan, HudLaunchPlan::default());
    }
}

#[test]
fn linux_disabled_vs_profile_precedence() {
    let disabled = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &ResolvedHud::Disabled,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(disabled.env_set["DISABLE_MANGOHUD"], "1");
    assert_eq!(disabled.env_set["MANGOHUD"], "0");
    assert!(disabled.env_remove.contains(&"MANGOHUD_CONFIGFILE".into()));
    assert!(disabled.env_remove.contains(&"MANGOHUD_PRESETSFILE".into()));
    assert!(disabled.env_remove.contains(&"MANGOHUD_CONFIG".into()));
    assert!(disabled.env_remove.contains(&"MANGOHUD_DLSYM".into()));

    // Default profile wraps with `mangohud --dlsym` whenever the binary is available.
    let resolved_profile = ResolvedHud::MangoHudProfile(Box::default());
    let active = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved_profile,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(active.env_set["MANGOHUD"], "1");
    assert_eq!(
        active.env_set["MANGOHUD_CONFIGFILE"],
        "/data/mangohud/global.conf"
    );
    assert_eq!(
        active.env_set["MANGOHUD_PRESETSFILE"],
        "/data/mangohud/global_presets.conf"
    );
    assert_eq!(active.env_set["MANGOHUD_DLSYM"], "1");
    assert!(active.env_remove.contains(&"MANGOHUD_CONFIG".into()));
    assert!(active.env_remove.contains(&"DISABLE_MANGOHUD".into()));
    assert_eq!(
        active.opengl_wrapper,
        Some(vec!["/usr/bin/mangohud".into(), "--dlsym".into()])
    );
    assert_eq!(
        active.sandbox_ro_binds,
        vec![
            PathBuf::from("/data/mangohud/global.conf"),
            PathBuf::from("/data/mangohud/global_presets.conf"),
            PathBuf::from("/data/mangohud"),
        ]
    );

    // Disabling dlsym keeps the wrapper, omits `--dlsym`, and sets `MANGOHUD_DLSYM=0`.
    let no_dlsym = ResolvedHud::MangoHudProfile(Box::new(MangoHudProfile {
        mangohud_dlsym: false,
        ..Default::default()
    }));
    let no_dlsym_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &no_dlsym,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(
        no_dlsym_plan.opengl_wrapper,
        Some(vec!["/usr/bin/mangohud".into()])
    );
    assert_eq!(no_dlsym_plan.env_set["MANGOHUD_DLSYM"], "0");

    // Opting out of the OpenGL wrapper falls back to Vulkan-only (`MANGOHUD=1`).
    let vulkan_only = ResolvedHud::MangoHudProfile(Box::new(MangoHudProfile {
        disable_opengl_wrapper: true,
        ..Default::default()
    }));
    let vulkan_only_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &vulkan_only,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(vulkan_only_plan.env_set["MANGOHUD"], "1");
    assert!(vulkan_only_plan.opengl_wrapper.is_none());
    assert!(!vulkan_only_plan.env_set.contains_key("MANGOHUD_DLSYM"));
    assert!(
        vulkan_only_plan
            .env_remove
            .contains(&"MANGOHUD_DLSYM".into())
    );

    // Missing wrapper binary also degrades cleanly to Vulkan-only (`MANGOHUD=1`).
    let no_bin_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved_profile,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(no_bin_plan.env_set["MANGOHUD"], "1");
    assert!(no_bin_plan.opengl_wrapper.is_none());
    assert!(no_bin_plan.env_remove.contains(&"MANGOHUD_DLSYM".into()));

    // Custom wrapper binary outside `/usr` and `/opt` gets added to sandbox read-only binds.
    let custom_bin_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved_profile,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: Some(Path::new("/home/u/.local/bin/mangohud")),
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert!(
        custom_bin_plan
            .sandbox_ro_binds
            .contains(&PathBuf::from("/home/u/.local/bin/mangohud"))
    );
}

#[test]
fn gamescope_uses_mangoapp_and_prevents_double_hud() {
    let resolved = ResolvedHud::MangoHudProfile(Box::default());
    let plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: true,
        deck_game_mode: false,
    });
    assert!(plan.use_mangoapp);
    assert!(!plan.env_set.contains_key("MANGOHUD"));
    assert!(plan.env_remove.contains(&"MANGOHUD".into()));
    assert!(plan.env_remove.contains(&"MANGOHUD_CONFIG".into()));
    assert!(plan.env_remove.contains(&"MANGOHUD_DLSYM".into()));
    assert!(plan.env_remove.contains(&"DISABLE_MANGOHUD".into()));
    assert_eq!(
        plan.env_set["MANGOHUD_CONFIGFILE"],
        "/data/mangohud/global.conf"
    );
    assert_eq!(
        plan.env_set["MANGOHUD_PRESETSFILE"],
        "/data/mangohud/global_presets.conf"
    );
    assert!(plan.opengl_wrapper.is_none());
}

#[test]
fn macos_metal_hud_alignment_is_hyphen_free() {
    let resolved = ResolvedHud::MetalHud(MetalHudSettings {
        alignment: MetalHudAlignment::BottomLeft,
    });
    let plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MetalHud,
        resolved: &resolved,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(plan.env_set["MTL_HUD_ENABLED"], "1");
    assert_eq!(plan.env_set["MTL_HUD_ALIGNMENT"], "bottomleft");
    assert!(!plan.env_set["MTL_HUD_ALIGNMENT"].contains('-'));

    let disabled = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MetalHud,
        resolved: &ResolvedHud::Disabled,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert_eq!(disabled.env_set["MTL_HUD_ENABLED"], "0");
    assert!(disabled.env_remove.contains(&"MTL_HUD_ALIGNMENT".into()));
}

#[test]
fn flatpak_run_injects_before_app_id_and_formats_inline_commas() {
    let resolved = ResolvedHud::MangoHudProfile(Box::default());
    let plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &resolved,
        config_file: Some(Path::new("/data/mangohud/global.conf")),
        presets_file: Some(Path::new("/data/mangohud/global_presets.conf")),
        mangohud_dir: Some(Path::new("/data/mangohud")),
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });

    let mut spec = CommandSpec::new("flatpak").args([
        "run",
        "--filesystem=/roms",
        "org.libretro.RetroArch",
        "--fullscreen",
        "/roms/game.sfc",
    ]);
    assert!(apply_hud_to_flatpak_command(
        &mut spec,
        &plan,
        Some(Path::new("/data/mangohud"))
    ));

    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let run_idx = args.iter().position(|a| a == "run").unwrap();
    let app_idx = args
        .iter()
        .position(|a| a == "org.libretro.RetroArch")
        .unwrap();
    let fs_idx = args
        .iter()
        .position(|a| a == "--filesystem=/data/mangohud:ro")
        .unwrap();
    let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
    let cfg_idx = args
        .iter()
        .position(|a| a == "--env=MANGOHUD_CONFIGFILE=/data/mangohud/global.conf")
        .unwrap();
    let presets_idx = args
        .iter()
        .position(|a| a == "--env=MANGOHUD_PRESETSFILE=/data/mangohud/global_presets.conf")
        .unwrap();
    let unset_idx = args
        .iter()
        .position(|a| a == "--unset-env=DISABLE_MANGOHUD")
        .unwrap();

    assert!(run_idx < fs_idx && fs_idx < app_idx);
    assert!(run_idx < env_idx && env_idx < app_idx);
    assert!(run_idx < cfg_idx && cfg_idx < app_idx);
    assert!(run_idx < presets_idx && presets_idx < app_idx);
    assert!(run_idx < unset_idx && unset_idx < app_idx);

    // Inline config converts multi-value commas to `+`.
    let inline = format_mangohud_inline_config(
        "legacy_layout=false\nfps_value=30,60\nfps_color=B22222,FDFD09,39F900\nfps\n",
    );
    assert_eq!(
        inline,
        "legacy_layout=false,fps_value=30+60,fps_color=B22222+FDFD09+39F900,fps"
    );

    let mut inline_plan = HudLaunchPlan::default();
    inline_plan.env_set.insert(
        "MANGOHUD_CONFIG".into(),
        "legacy_layout=false\nfps_value=30,60\n".into(),
    );
    let mut spec2 = CommandSpec::new("flatpak").args(["run", "org.example.App"]);
    assert!(apply_hud_to_flatpak_command(&mut spec2, &inline_plan, None));
    assert!(
        spec2
            .args
            .iter()
            .any(|a| a == "--env=MANGOHUD_CONFIG=legacy_layout=false,fps_value=30+60")
    );
}

#[test]
fn steam_launch_snippets_cover_linux_and_macos_modes() {
    let conf = Path::new("/home/u/.local/share/irori/mangohud/steam_123.conf");
    let presets = Path::new("/home/u/.local/share/irori/mangohud/steam_123_presets.conf");
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudProfile(Box::default()),
            conf,
            presets,
            true,
        ),
        Some(
            "MANGOHUD_CONFIGFILE=\"/home/u/.local/share/irori/mangohud/steam_123.conf\" MANGOHUD_PRESETSFILE=\"/home/u/.local/share/irori/mangohud/steam_123_presets.conf\" mangohud --dlsym %command%"
                .into()
        )
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudProfile(Box::new(MangoHudProfile {
                mangohud_dlsym: false,
                ..Default::default()
            })),
            conf,
            presets,
            true,
        ),
        Some(
            "MANGOHUD_DLSYM=0 MANGOHUD_CONFIGFILE=\"/home/u/.local/share/irori/mangohud/steam_123.conf\" MANGOHUD_PRESETSFILE=\"/home/u/.local/share/irori/mangohud/steam_123_presets.conf\" mangohud %command%"
                .into()
        )
    );
    // Without the wrapper binary or when opted out, falls back to Vulkan-only `MANGOHUD=1`.
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudProfile(Box::default()),
            conf,
            presets,
            false,
        ),
        Some(
            "MANGOHUD=1 MANGOHUD_CONFIGFILE=\"/home/u/.local/share/irori/mangohud/steam_123.conf\" MANGOHUD_PRESETSFILE=\"/home/u/.local/share/irori/mangohud/steam_123_presets.conf\" %command%"
                .into()
        )
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudProfile(Box::new(MangoHudProfile {
                disable_opengl_wrapper: true,
                ..Default::default()
            })),
            conf,
            presets,
            true,
        ),
        Some(
            "MANGOHUD=1 MANGOHUD_CONFIGFILE=\"/home/u/.local/share/irori/mangohud/steam_123.conf\" MANGOHUD_PRESETSFILE=\"/home/u/.local/share/irori/mangohud/steam_123_presets.conf\" %command%"
                .into()
        )
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::Disabled,
            conf,
            presets,
            true,
        ),
        Some("DISABLE_MANGOHUD=1 MANGOHUD=0 %command%".into())
    );
    assert_eq!(
        steam_launch_snippet(HudBackend::MangoHud, &ResolvedHud::Off, conf, presets, true),
        None
    );

    assert_eq!(
        steam_launch_snippet(
            HudBackend::MetalHud,
            &ResolvedHud::MetalHud(MetalHudSettings {
                alignment: MetalHudAlignment::TopRight
            }),
            conf,
            presets,
            false,
        ),
        Some("MTL_HUD_ENABLED=1 MTL_HUD_ALIGNMENT=topright %command%".into())
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MetalHud,
            &ResolvedHud::Disabled,
            conf,
            presets,
            false,
        ),
        Some("MTL_HUD_ENABLED=0 %command%".into())
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::Unsupported,
            &ResolvedHud::Disabled,
            conf,
            presets,
            false,
        ),
        None
    );
}

#[test]
fn strip_hud_env_vars_removes_only_hud_keys() {
    let mut env = BTreeMap::from([
        ("MANGOHUD".into(), "1".into()),
        ("MANGOHUD_CONFIGFILE".into(), "/x.conf".into()),
        ("MANGOHUD_PRESETSFILE".into(), "/x_presets.conf".into()),
        ("MANGOHUD_DLSYM".into(), "1".into()),
        ("DISABLE_MANGOHUD".into(), "1".into()),
        ("MTL_HUD_ENABLED".into(), "1".into()),
        ("MTL_HUD_ALIGNMENT".into(), "topright".into()),
        ("WINEPREFIX".into(), "/pfx".into()),
        ("MTL_CAPTURE_ENABLED".into(), "1".into()),
    ]);
    strip_hud_env_vars(&mut env);
    assert_eq!(env.len(), 2);
    assert_eq!(env["WINEPREFIX"], "/pfx");
    assert_eq!(env["MTL_CAPTURE_ENABLED"], "1");
}

#[test]
fn apply_hud_plan_to_spec_reconciles_set_and_remove_keys() {
    let conf = Path::new("/data/mangohud/global.conf");
    let presets = Path::new("/data/mangohud/global_presets.conf");
    let active_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &ResolvedHud::MangoHudProfile(Box::default()),
        config_file: Some(conf),
        presets_file: Some(presets),
        mangohud_dir: conf.parent(),
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });

    let mut spec = CommandSpec::new("/usr/bin/wine")
        .env("MANGOHUD_CONFIG", "fps_only=1")
        .env("DISABLE_MANGOHUD", "1")
        .env_removes(["MANGOHUD", "MANGOHUD_CONFIG"]);
    apply_hud_plan_to_spec(&mut spec, &active_plan);

    assert_eq!(spec.env.get("MANGOHUD").map(String::as_str), Some("1"));
    assert_eq!(
        spec.env.get("MANGOHUD_CONFIGFILE").map(String::as_str),
        Some("/data/mangohud/global.conf")
    );
    assert_eq!(
        spec.env.get("MANGOHUD_PRESETSFILE").map(String::as_str),
        Some("/data/mangohud/global_presets.conf")
    );
    assert!(!spec.env.contains_key("MANGOHUD_CONFIG"));
    assert!(!spec.env.contains_key("DISABLE_MANGOHUD"));
    assert!(!spec.env_remove.iter().any(|k| k == "MANGOHUD"));
    assert_eq!(
        spec.env_remove
            .iter()
            .filter(|k| *k == "MANGOHUD_CONFIG")
            .count(),
        1
    );
    assert!(spec.env_remove.iter().any(|k| k == "DISABLE_MANGOHUD"));

    let disabled_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &ResolvedHud::Disabled,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    apply_hud_plan_to_spec(&mut spec, &disabled_plan);
    assert_eq!(
        spec.env.get("DISABLE_MANGOHUD").map(String::as_str),
        Some("1")
    );
    assert_eq!(spec.env.get("MANGOHUD").map(String::as_str), Some("0"));
    assert!(!spec.env.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!spec.env.contains_key("MANGOHUD_PRESETSFILE"));
    assert!(spec.env_remove.iter().any(|k| k == "MANGOHUD_CONFIGFILE"));
    assert!(spec.env_remove.iter().any(|k| k == "MANGOHUD_PRESETSFILE"));
    assert!(spec.env_remove.iter().any(|k| k == "MANGOHUD_CONFIG"));
    assert!(spec.env_remove.iter().any(|k| k == "MANGOHUD_DLSYM"));
}

#[test]
fn apply_hud_plan_to_spec_handles_metal_hud() {
    let active_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MetalHud,
        resolved: &ResolvedHud::MetalHud(MetalHudSettings {
            alignment: MetalHudAlignment::BottomLeft,
        }),
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    let mut spec = CommandSpec::new("/Applications/Game.app/Contents/MacOS/Game")
        .env_removes(["MTL_HUD_ENABLED", "MTL_HUD_ALIGNMENT"]);
    apply_hud_plan_to_spec(&mut spec, &active_plan);
    assert_eq!(
        spec.env.get("MTL_HUD_ENABLED").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        spec.env.get("MTL_HUD_ALIGNMENT").map(String::as_str),
        Some("bottomleft")
    );
    assert!(spec.env_remove.is_empty());

    let disabled_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MetalHud,
        resolved: &ResolvedHud::Disabled,
        config_file: None,
        presets_file: None,
        mangohud_dir: None,
        mangohud_bin_path: None,
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    apply_hud_plan_to_spec(&mut spec, &disabled_plan);
    assert_eq!(
        spec.env.get("MTL_HUD_ENABLED").map(String::as_str),
        Some("0")
    );
    assert!(!spec.env.contains_key("MTL_HUD_ALIGNMENT"));
    assert!(spec.env_remove.iter().any(|k| k == "MTL_HUD_ALIGNMENT"));
}

#[test]
fn mangohud_user_config_enables_hud_without_config_or_presets_vars() {
    let user_dir = Path::new("/home/user/.config/MangoHud");
    let plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &ResolvedHud::MangoHudUserConfig,
        config_file: None,
        presets_file: None,
        mangohud_dir: Some(user_dir),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: false,
        deck_game_mode: false,
    });
    assert!(plan.external_config);
    assert_eq!(plan.env_set.get("MANGOHUD").map(String::as_str), Some("1"));
    assert_eq!(
        plan.env_set.get("MANGOHUD_DLSYM").map(String::as_str),
        Some("1")
    );
    assert!(!plan.env_set.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!plan.env_set.contains_key("MANGOHUD_PRESETSFILE"));
    assert!(!plan.env_set.contains_key("MANGOHUD_CONFIG"));
    assert!(!plan.env_remove.iter().any(|k| k == "MANGOHUD_CONFIG"));
    assert!(plan.env_remove.iter().any(|k| k == "DISABLE_MANGOHUD"));
    assert_eq!(
        plan.opengl_wrapper,
        Some(vec!["/usr/bin/mangohud".into(), "--dlsym".into()])
    );
    assert_eq!(plan.sandbox_ro_binds, vec![user_dir.to_path_buf()]);

    let gs_plan = build_hud_launch_plan(&HudLaunchInput {
        backend: HudBackend::MangoHud,
        resolved: &ResolvedHud::MangoHudUserConfig,
        config_file: None,
        presets_file: None,
        mangohud_dir: Some(user_dir),
        mangohud_bin_path: Some(Path::new("/usr/bin/mangohud")),
        gamescope_enabled: true,
        deck_game_mode: false,
    });
    assert!(gs_plan.external_config);
    assert!(gs_plan.use_mangoapp);
    assert!(!gs_plan.env_set.contains_key("MANGOHUD"));
    assert!(!gs_plan.env_set.contains_key("MANGOHUD_CONFIGFILE"));
    assert!(!gs_plan.env_remove.iter().any(|k| k == "MANGOHUD_CONFIG"));
    assert!(gs_plan.env_remove.iter().any(|k| k == "MANGOHUD"));
    assert!(gs_plan.opengl_wrapper.is_none());

    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudUserConfig,
            Path::new("/ignored/global.conf"),
            Path::new("/ignored/global_presets.conf"),
            true,
        )
        .as_deref(),
        Some("mangohud --dlsym %command%")
    );
    assert_eq!(
        steam_launch_snippet(
            HudBackend::MangoHud,
            &ResolvedHud::MangoHudUserConfig,
            Path::new("/ignored/global.conf"),
            Path::new("/ignored/global_presets.conf"),
            false,
        )
        .as_deref(),
        Some("MANGOHUD=1 %command%")
    );

    let mut flatpak_spec = CommandSpec::new("flatpak").args(["run", "org.app.Game"]);
    assert!(apply_hud_to_flatpak_command(&mut flatpak_spec, &plan, None));
    let args: Vec<String> = flatpak_spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&"--filesystem=xdg-config/MangoHud:ro".to_string()));
    assert!(args.contains(&"--env=MANGOHUD=1".to_string()));
    assert!(!args.iter().any(|a| a.contains("MANGOHUD_CONFIGFILE")));
}

#[test]
fn user_mangohud_config_path_follows_env_precedence() {
    let with_override = HostEnv::from_pairs([
        ("HOME", "/home/alice"),
        ("XDG_CONFIG_HOME", "/home/alice/.cfg"),
        ("MANGOHUD_CONFIGFILE", "/custom/mh.conf"),
    ]);
    assert_eq!(
        user_mangohud_config_path(&with_override),
        Some(PathBuf::from("/custom/mh.conf"))
    );
    assert_eq!(
        user_mangohud_config_dir(&with_override),
        Some(PathBuf::from("/custom"))
    );

    let with_xdg = HostEnv::from_pairs([
        ("HOME", "/home/alice"),
        ("XDG_CONFIG_HOME", "/home/alice/.cfg"),
    ]);
    assert_eq!(
        user_mangohud_config_path(&with_xdg),
        Some(PathBuf::from("/home/alice/.cfg/MangoHud/MangoHud.conf"))
    );

    let with_home = HostEnv::from_pairs([("HOME", "/home/alice")]);
    assert_eq!(
        user_mangohud_config_path(&with_home),
        Some(PathBuf::from("/home/alice/.config/MangoHud/MangoHud.conf"))
    );
}
