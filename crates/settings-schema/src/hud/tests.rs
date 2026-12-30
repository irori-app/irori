use super::*;

#[test]
fn sanitize_game_id_replaces_colons_slashes_and_spaces() {
    assert_eq!(sanitize_game_id_for_filename("epic:123"), "epic_123");
    assert_eq!(sanitize_game_id_for_filename("gog/456"), "gog_456");
    assert_eq!(
        sanitize_game_id_for_filename("sideload:foo/bar baz"),
        "sideload_foo_bar_baz"
    );
    assert_eq!(sanitize_game_id_for_filename(""), "game");
}

#[test]
fn sanitize_hud_label_strips_delimiters() {
    assert_eq!(
        sanitize_hud_label("RX 9070 XT #1=fast,ok;+yes\r\n"),
        "RX 9070 XT 1fastokyes"
    );
}

#[test]
fn truncate_hud_label_caps_long_labels_with_ascii_ellipsis() {
    assert_eq!(truncate_hud_label(""), "");
    assert_eq!(truncate_hud_label("RX 9070 XT"), "RX 9070 XT");
    assert_eq!(truncate_hud_label("RTX 4070 Ti"), "RTX 4070 Ti");
    assert_eq!(truncate_hud_label("R7 7800X3D"), "R7 7800X3D");
    assert_eq!(truncate_hud_label("RX 6600/6600 XT/6600M"), "RX 6600...");
    assert_eq!(truncate_hud_label("RX 9070/9070 XT/9070 GRE"), "RX 9070...");
    assert_eq!(truncate_hud_label("RX 6600 - TEST TEST TEST"), "RX 6600...");
    assert_eq!(truncate_hud_label("RTX 4070 Super"), "RTX 4070...");
    assert_eq!(truncate_hud_label("Placa Vídeo Dedicada"), "Placa Ví...");
    assert_eq!(truncate_hud_label("////////////"), "////////...");
    assert!(truncate_hud_label("RX 6600/6600 XT/6600M").chars().count() <= MAX_HUD_LABEL_CHARS);
}

#[test]
fn sanitize_hex6_strips_hash_and_alpha() {
    assert_eq!(sanitize_hex6("#2e9762ff", "FFFFFF"), "2E9762");
    assert_eq!(sanitize_hex6("bad", "123456"), "123456");
}

#[test]
fn empty_json_deserializes_with_defaults() {
    let global: GlobalHudSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(global.mode, GlobalHudMode::Off);
    assert_eq!(global.mangohud.toggle_hud, DEFAULT_TOGGLE_HUD);
    assert_eq!(global.mangohud.toggle_preset, DEFAULT_TOGGLE_PRESET);
    assert_eq!(global.metal.alignment, MetalHudAlignment::TopRight);

    let game: GameHudSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(game.mode, GameHudMode::InheritGlobal);
    assert!(game.custom_mangohud.is_none());
    assert!(game.custom_metal.is_none());
}

#[test]
fn preset_cycle_rotates_active_preset_first_and_tracks_custom() {
    let mut profile = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    profile.toggle_preset = "Shift_L+F9".into();
    assert!(!profile.has_custom_preset());
    assert_eq!(
        profile.preset_cycle(),
        vec![
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
            HudPreset::MinimalFps,
            HudPreset::HorizontalCompact,
        ]
    );

    profile.gpu_fan = true;
    profile.mark_custom();
    assert!(profile.has_custom_preset());
    assert_eq!(
        profile.preset_cycle(),
        vec![
            HudPreset::Custom,
            HudPreset::MinimalFps,
            HudPreset::HorizontalCompact,
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
        ]
    );

    // Switching back to a built-in preset keeps toggle_preset and saved_custom in the cycle.
    profile.apply_preset(HudPreset::HorizontalCompact);
    assert_eq!(profile.toggle_preset, "Shift_L+F9");
    assert!(profile.has_custom_preset());
    assert_eq!(
        profile.preset_cycle(),
        vec![
            HudPreset::HorizontalCompact,
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
            HudPreset::Custom,
            HudPreset::MinimalFps,
        ]
    );
}

#[test]
fn custom_mode_clones_global_profile_when_none() {
    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    global.mangohud.fps_limit = Some(120);
    global.metal.alignment = MetalHudAlignment::BottomLeft;

    let mut game = GameHudSettings {
        mode: GameHudMode::Custom,
        ..Default::default()
    };
    game.ensure_custom_from(&global);
    assert_eq!(game.custom_mangohud.as_ref().unwrap().fps_limit, Some(120));
    assert_eq!(
        game.custom_metal.as_ref().unwrap().alignment,
        MetalHudAlignment::BottomLeft
    );
}

#[test]
fn legacy_system_default_values_load_as_on_and_custom() {
    let global: GlobalHudSettings = serde_json::from_str(r#"{"mode":"systemDefault"}"#).unwrap();
    assert_eq!(global.mode, GlobalHudMode::IroriProfile);
    let game: GameHudSettings = serde_json::from_str(r#"{"mode":"systemDefault"}"#).unwrap();
    assert_eq!(game.mode, GameHudMode::Custom);
}

#[test]
fn legacy_toggle_with_global_off_resolves_to_irori_profile() {
    let global = GlobalHudSettings::default();
    let game = GameHudSettings::default();
    let resolved = resolve_effective_hud(&global, &game, true, false, HudBackend::MangoHud);
    assert_eq!(
        resolved,
        ResolvedHud::MangoHudProfile(Box::new(global.mangohud.clone()))
    );
    let resolved = resolve_effective_hud(&global, &game, false, false, HudBackend::MangoHud);
    assert_eq!(resolved, ResolvedHud::Off);
    let resolved = resolve_effective_hud(&global, &game, false, true, HudBackend::MetalHud);
    assert_eq!(resolved, ResolvedHud::MetalHud(global.metal.clone()));
}

#[test]
fn custom_selection_survives_preset_switch_and_json_round_trip() {
    let mut profile = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    profile.gpu_fan = true;
    profile.ram = false;
    profile.hud_compact = true;
    profile.mark_custom();
    assert_eq!(profile.preset, HudPreset::Custom);
    assert_eq!(profile.orientation, HudOrientation::Vertical);
    let expected_vertical = profile.custom_snapshot();

    // Editing from a horizontal preset targets CustomHorizontal independently.
    profile.apply_preset(HudPreset::HorizontalCompact);
    profile.gpu_power = true;
    profile.mark_custom();
    assert_eq!(profile.preset, HudPreset::CustomHorizontal);
    assert_eq!(profile.orientation, HudOrientation::Horizontal);
    let expected_horizontal = profile.custom_snapshot();

    profile.apply_preset(HudPreset::BalancedGaming);
    assert!(!profile.gpu_fan);
    assert!(profile.ram);
    assert_eq!(profile.orientation, HudOrientation::Vertical);

    let json = serde_json::to_string(&profile).unwrap();
    assert!(json.contains("savedCustom"));
    assert!(json.contains("savedCustomHorizontal"));
    let mut restored: MangoHudProfile = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, profile);

    restored.apply_preset(HudPreset::Custom);
    assert_eq!(restored.preset, HudPreset::Custom);
    assert_eq!(restored.custom_snapshot(), expected_vertical);
    assert!(restored.gpu_fan);
    assert!(!restored.ram);
    assert_eq!(restored.orientation, HudOrientation::Vertical);
    assert!(restored.hud_compact);

    restored.apply_preset(HudPreset::CustomHorizontal);
    assert_eq!(restored.preset, HudPreset::CustomHorizontal);
    assert_eq!(restored.custom_snapshot(), expected_horizontal);
    assert!(restored.gpu_power);
    assert_eq!(restored.orientation, HudOrientation::Horizontal);
}

#[test]
fn set_orientation_switches_between_custom_slots_without_clobbering() {
    let mut profile = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    profile.gpu_fan = true;
    profile.mark_custom();
    assert_eq!(profile.preset, HudPreset::Custom);
    assert!(profile.saved_custom_horizontal.is_none());

    // Switching to Horizontal when CustomHorizontal is empty copies current metrics.
    profile.set_orientation(HudOrientation::Horizontal);
    assert_eq!(profile.preset, HudPreset::CustomHorizontal);
    assert_eq!(profile.orientation, HudOrientation::Horizontal);
    assert!(profile.gpu_fan);

    // Customize horizontal metrics differently.
    profile.gpu_fan = false;
    profile.cpu_power = true;
    profile.mark_custom();

    // Switching back to Vertical restores Custom without losing CustomHorizontal.
    profile.set_orientation(HudOrientation::Vertical);
    assert_eq!(profile.preset, HudPreset::Custom);
    assert_eq!(profile.orientation, HudOrientation::Vertical);
    assert!(profile.gpu_fan);
    assert!(!profile.cpu_power);

    // Switching to Horizontal restores the saved CustomHorizontal snapshot intact.
    profile.set_orientation(HudOrientation::Horizontal);
    assert_eq!(profile.preset, HudPreset::CustomHorizontal);
    assert_eq!(profile.orientation, HudOrientation::Horizontal);
    assert!(!profile.gpu_fan);
    assert!(profile.cpu_power);
}

#[test]
fn preset_cycle_includes_both_custom_slots_and_rotates_active() {
    let mut profile = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    profile.gpu_power = true;
    profile.mark_custom();
    assert!(!profile.has_custom_preset());
    assert!(profile.has_custom_horizontal_preset());
    assert_eq!(
        profile.preset_cycle(),
        vec![
            HudPreset::CustomHorizontal,
            HudPreset::MinimalFps,
            HudPreset::HorizontalCompact,
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
        ]
    );

    // Also define vertical Custom so both 5 and 6 enter the cycle.
    profile.apply_preset(HudPreset::BalancedGaming);
    profile.gpu_fan = true;
    profile.mark_custom();
    assert!(profile.has_custom_preset());
    assert!(profile.has_custom_horizontal_preset());
    assert_eq!(
        profile.preset_cycle(),
        vec![
            HudPreset::Custom,
            HudPreset::CustomHorizontal,
            HudPreset::MinimalFps,
            HudPreset::HorizontalCompact,
            HudPreset::BalancedGaming,
            HudPreset::FullDiagnostics,
        ]
    );
}

#[test]
fn global_custom_slots_propagate_to_per_game_custom_and_fallback_legacy_saved_custom() {
    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    let mut vert = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    vert.gpu_fan = true;
    vert.mark_custom();
    let mut horiz = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    horiz.cpu_power = true;
    horiz.mark_custom();
    global.custom_preset = vert.saved_custom.clone();
    global.custom_horizontal_preset = horiz.saved_custom_horizontal.clone();

    let mut game_profile = MangoHudProfile::from_preset(HudPreset::CustomHorizontal);
    game_profile.fps_limit = Some(90);
    game_profile.saved_custom = None;
    game_profile.saved_custom_horizontal = None;
    let game = GameHudSettings {
        mode: GameHudMode::Custom,
        custom_mangohud: Some(game_profile),
        custom_metal: None,
        ..Default::default()
    };

    let ResolvedHud::MangoHudProfile(resolved) =
        resolve_effective_hud(&global, &game, false, false, HudBackend::MangoHud)
    else {
        panic!("expected MangoHudProfile");
    };
    assert_eq!(resolved.fps_limit, Some(90));
    assert_eq!(resolved.preset, HudPreset::CustomHorizontal);
    assert!(resolved.cpu_power);
    assert!(resolved.has_custom_preset());
    assert!(resolved.has_custom_horizontal_preset());
    assert!(resolved.saved_custom.as_ref().unwrap().gpu_fan);

    // Legacy profile without GlobalHudSettings.custom_preset falls back to mangohud.saved_custom.
    let mut legacy_global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    legacy_global.mangohud.gpu_fan = true;
    legacy_global.mangohud.mark_custom();
    legacy_global
        .mangohud
        .apply_preset(HudPreset::BalancedGaming);
    assert!(legacy_global.custom_preset.is_none());
    assert!(legacy_global.effective_custom_preset().unwrap().gpu_fan);
}

#[test]
fn profile_without_saved_custom_omits_the_field() {
    let profile = MangoHudProfile::default();
    let json = serde_json::to_string(&profile).unwrap();
    assert!(!json.contains("savedCustom"));
    assert!(!json.contains("savedCustomHorizontal"));
    let mut profile = profile;
    let before = profile.custom_snapshot();
    profile.apply_preset(HudPreset::Custom);
    assert_eq!(profile.custom_snapshot(), before);
}

#[test]
fn legacy_opengl_wrapper_false_json_defaults_to_wrapper_enabled() {
    let legacy: MangoHudProfile =
        serde_json::from_str(r#"{"openglLegacyWrapper":false,"mangohudDlsym":true}"#).unwrap();
    assert!(!legacy.disable_opengl_wrapper);
    assert!(legacy.uses_opengl_wrapper());
    assert!(legacy.mangohud_dlsym);

    let opted_out: MangoHudProfile =
        serde_json::from_str(r#"{"disableOpenglWrapper":true,"mangohudDlsym":false}"#).unwrap();
    assert!(opted_out.disable_opengl_wrapper);
    assert!(!opted_out.uses_opengl_wrapper());
    assert!(!opted_out.mangohud_dlsym);
}

#[test]
fn fps_color_thresholds_default_clamp_and_respect_per_game_scope() {
    let legacy: MangoHudProfile = serde_json::from_str("{}").unwrap();
    assert_eq!(
        legacy.effective_fps_color_thresholds(),
        (DEFAULT_FPS_COLOR_LOW, DEFAULT_FPS_COLOR_HIGH)
    );

    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    global.mangohud.fps_color_change = true;
    global.mangohud.set_fps_color_thresholds(60, 120);
    assert_eq!(global.mangohud.effective_fps_color_thresholds(), (60, 120));

    // InheritGlobal picks up global custom thresholds.
    let inherited = GameHudSettings::default();
    let ResolvedHud::MangoHudProfile(resolved_inherited) =
        resolve_effective_hud(&global, &inherited, false, false, HudBackend::MangoHud)
    else {
        panic!("expected MangoHudProfile");
    };
    assert_eq!(
        resolved_inherited.effective_fps_color_thresholds(),
        (60, 120)
    );

    // Per-game Custom starts from global and stays isolated on edits.
    let mut per_game = GameHudSettings {
        mode: GameHudMode::Custom,
        ..Default::default()
    };
    per_game.ensure_custom_from(&global);
    assert_eq!(
        per_game
            .custom_mangohud
            .as_ref()
            .unwrap()
            .effective_fps_color_thresholds(),
        (60, 120)
    );
    per_game
        .custom_mangohud
        .as_mut()
        .unwrap()
        .set_fps_color_thresholds(90, 90);
    assert_eq!(
        per_game
            .custom_mangohud
            .as_ref()
            .unwrap()
            .effective_fps_color_thresholds(),
        (90, 91)
    );
    // Global remains untouched.
    assert_eq!(global.mangohud.effective_fps_color_thresholds(), (60, 120));
}

#[test]
fn mangohud_user_config_mode_round_trips_and_resolves() {
    let global = GlobalHudSettings {
        mode: GlobalHudMode::MangoHudUserConfig,
        ..Default::default()
    };
    let json = serde_json::to_string(&global).unwrap();
    assert!(json.contains("\"mangoHudUserConfig\""), "json: {json}");
    let decoded: GlobalHudSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.mode, GlobalHudMode::MangoHudUserConfig);

    // Legacy `systemDefault` alias still loads as `IroriProfile`.
    let legacy: GlobalHudSettings = serde_json::from_str(r#"{"mode":"systemDefault"}"#).unwrap();
    assert_eq!(legacy.mode, GlobalHudMode::IroriProfile);

    let inherit = GameHudSettings::default();
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, false, HudBackend::MangoHud),
        ResolvedHud::MangoHudUserConfig
    );
    assert_eq!(
        resolve_effective_hud(&global, &inherit, true, false, HudBackend::MangoHud),
        ResolvedHud::MangoHudUserConfig
    );

    // Per-game overrides still win over global MangoHudUserConfig.
    let disabled = GameHudSettings {
        mode: GameHudMode::Disabled,
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&global, &disabled, false, false, HudBackend::MangoHud),
        ResolvedHud::Disabled
    );
    let custom = GameHudSettings {
        mode: GameHudMode::Custom,
        ..Default::default()
    };
    assert!(matches!(
        resolve_effective_hud(&global, &custom, false, false, HudBackend::MangoHud),
        ResolvedHud::MangoHudProfile(_)
    ));

    // Non-Linux backends treat MangoHudUserConfig as Off (honoring legacy show_fps on Metal).
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, false, HudBackend::MetalHud),
        ResolvedHud::Off
    );
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, true, HudBackend::MetalHud),
        ResolvedHud::MetalHud(global.metal.clone())
    );
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, false, HudBackend::Unsupported),
        ResolvedHud::Off
    );

    // Per-game MangoHudUserConfig round-trips and overrides Off or IroriProfile global mode.
    let per_game_user_cfg = GameHudSettings {
        mode: GameHudMode::MangoHudUserConfig,
        ..Default::default()
    };
    let game_json = serde_json::to_string(&per_game_user_cfg).unwrap();
    assert!(
        game_json.contains("\"mangoHudUserConfig\""),
        "json: {game_json}"
    );
    let game_decoded: GameHudSettings = serde_json::from_str(&game_json).unwrap();
    assert_eq!(game_decoded.mode, GameHudMode::MangoHudUserConfig);

    let global_off = GlobalHudSettings::default();
    let global_irori = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(
            &global_off,
            &per_game_user_cfg,
            false,
            false,
            HudBackend::MangoHud
        ),
        ResolvedHud::MangoHudUserConfig
    );
    assert_eq!(
        resolve_effective_hud(
            &global_irori,
            &per_game_user_cfg,
            false,
            false,
            HudBackend::MangoHud
        ),
        ResolvedHud::MangoHudUserConfig
    );
    assert_eq!(
        resolve_effective_hud(
            &global_irori,
            &per_game_user_cfg,
            false,
            false,
            HudBackend::MetalHud
        ),
        ResolvedHud::Off
    );
    assert_eq!(
        resolve_effective_hud(
            &global_irori,
            &per_game_user_cfg,
            false,
            false,
            HudBackend::Rtss
        ),
        ResolvedHud::Off
    );
}

#[test]
fn resolve_effective_hud_runs_headless_mangohud_for_disabled_game_with_fps_or_vsync() {
    let global = GlobalHudSettings::default();
    let plain_disabled = GameHudSettings {
        mode: GameHudMode::Disabled,
        custom_mangohud: Some(MangoHudProfile::default()),
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&global, &plain_disabled, false, false, HudBackend::MangoHud),
        ResolvedHud::Disabled
    );

    let capped = MangoHudProfile {
        fps_limit: Some(60),
        ..Default::default()
    };
    let disabled_with_cap = GameHudSettings {
        mode: GameHudMode::Disabled,
        custom_mangohud: Some(capped),
        ..Default::default()
    };
    match resolve_effective_hud(
        &global,
        &disabled_with_cap,
        false,
        false,
        HudBackend::MangoHud,
    ) {
        ResolvedHud::MangoHudProfile(p) => {
            assert!(
                p.no_display,
                "HUD must stay hidden when GameHudMode::Disabled"
            );
            assert_eq!(p.fps_limit, Some(60));
        }
        other => panic!("expected headless MangoHudProfile, got {other:?}"),
    }

    let vsynced = MangoHudProfile {
        vsync: HudVsync::Adaptive,
        ..Default::default()
    };
    let disabled_with_vsync = GameHudSettings {
        mode: GameHudMode::Disabled,
        custom_mangohud: Some(vsynced),
        ..Default::default()
    };
    match resolve_effective_hud(
        &global,
        &disabled_with_vsync,
        false,
        false,
        HudBackend::MangoHud,
    ) {
        ResolvedHud::MangoHudProfile(p) => {
            assert!(p.no_display);
            assert_eq!(p.vsync, HudVsync::Adaptive);
        }
        other => panic!("expected headless MangoHudProfile for VSync, got {other:?}"),
    }
}

#[test]
fn resolve_effective_hud_handles_rtss_modes_and_headless_fps_cap() {
    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    global.mangohud.fps_limit = Some(120);

    let inherit = GameHudSettings::default();
    match resolve_effective_hud(&global, &inherit, false, false, HudBackend::Rtss) {
        ResolvedHud::RtssProfile(p) => assert_eq!(p.fps_limit, Some(120)),
        other => panic!("expected RtssProfile, got {other:?}"),
    }

    // Off or MangoHudUserConfig resolves to Off on Windows RTSS.
    let off = GlobalHudSettings {
        mode: GlobalHudMode::MangoHudUserConfig,
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&off, &inherit, true, true, HudBackend::Rtss),
        ResolvedHud::Off
    );

    // Disabled with no FPS cap returns Disabled.
    let plain_disabled = GameHudSettings {
        mode: GameHudMode::Disabled,
        custom_mangohud: Some(MangoHudProfile::default()),
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&global, &plain_disabled, false, false, HudBackend::Rtss),
        ResolvedHud::Disabled
    );

    // Disabled with per-game FPS cap resolves to headless RtssProfile.
    let disabled_capped = GameHudSettings {
        mode: GameHudMode::Disabled,
        custom_mangohud: Some(MangoHudProfile {
            fps_limit: Some(60),
            ..Default::default()
        }),
        ..Default::default()
    };
    match resolve_effective_hud(&global, &disabled_capped, false, false, HudBackend::Rtss) {
        ResolvedHud::RtssProfile(p) => {
            assert!(p.no_display);
            assert_eq!(p.fps_limit, Some(60));
        }
        other => panic!("expected headless RtssProfile, got {other:?}"),
    }

    // Custom mode hydrates global custom snapshots cleanly.
    let mut custom = GameHudSettings {
        mode: GameHudMode::Custom,
        custom_mangohud: Some(MangoHudProfile::from_preset(HudPreset::MinimalFps)),
        ..Default::default()
    };
    custom.ensure_custom_from(&global);
    match resolve_effective_hud(&global, &custom, false, false, HudBackend::Rtss) {
        ResolvedHud::RtssProfile(p) => assert_eq!(p.preset, HudPreset::MinimalFps),
        other => panic!("expected custom RtssProfile, got {other:?}"),
    }
}

#[test]
fn built_in_presets_match_expected_metric_sets() {
    let min = MangoHudProfile::from_preset(HudPreset::MinimalFps);
    assert!(min.fps && min.frametime);
    assert!(!min.is_minimal_fps_only());
    assert!(min.is_minimal_fps_frametime());
    assert!(!min.gpu_stats && !min.cpu_stats && !min.ram && !min.vram);
    assert_eq!(min.orientation, HudOrientation::Vertical);
    assert!(min.hud_compact);

    let mut min_no_ft = min.clone();
    min_no_ft.frametime = false;
    assert!(min_no_ft.is_minimal_fps_only());
    assert!(!min_no_ft.is_minimal_fps_frametime());

    let mut custom_same = min.clone();
    custom_same.mark_custom();
    assert!(!custom_same.is_minimal_fps_frametime());

    let bar = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    assert!(bar.gpu_stats && bar.gpu_junction_temp && !bar.gpu_temp);
    assert!(bar.vram && bar.cpu_stats && bar.cpu_temp && bar.ram);
    assert!(bar.fps && bar.frametime);
    assert_eq!(bar.orientation, HudOrientation::Horizontal);
    assert!(bar.hud_compact);

    let bal = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    assert!(bal.gpu_stats && bal.gpu_junction_temp && !bal.gpu_temp && bal.gpu_power);
    assert!(bal.vram && bal.cpu_stats && bal.cpu_temp && bal.ram);
    assert!(bal.fps && bal.fps_1_low && bal.frametime && bal.frame_timing);
    assert_eq!(bal.orientation, HudOrientation::Vertical);
    assert!(!bal.hud_compact);

    let full = MangoHudProfile::from_preset(HudPreset::FullDiagnostics);
    assert!(!full.refresh_rate && !full.fps_0_1_low && !full.resolution);
    assert!(!full.core_load && !full.histogram);
}

#[test]
fn switching_order_modes_and_reloading_preserves_each_order() {
    let mut p = MangoHudProfile::default();
    p.move_reading(1, 0);
    let groups = p.ordered_readings();
    assert_eq!(groups, [1, 5, 0, 4, 2, 3]);
    p.ungrouped = true;
    p.move_reading(4, 1);
    let single = p.ordered_readings();
    assert_eq!(single, [4, 1, 5, 0, 2, 3]);
    p.ungrouped = false;
    let mut saved: MangoHudProfile =
        serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
    assert_eq!(saved.ordered_readings(), groups);
    saved.ungrouped = true;
    assert_eq!(saved.ordered_readings(), single);
}

#[test]
fn empty_json_deserializes_app_and_game_settings_with_hud_defaults() {
    let app: crate::AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.hud.mode, crate::GlobalHudMode::Off);
    assert_eq!(app.hud.mangohud.toggle_hud, crate::hud::DEFAULT_TOGGLE_HUD);
    assert_eq!(app.hud.metal.alignment, crate::MetalHudAlignment::TopRight);

    let game: crate::GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(game.game_hud.mode, crate::GameHudMode::InheritGlobal);
    assert!(game.game_hud.custom_mangohud.is_none());
    assert!(game.game_hud.custom_metal.is_none());
}

#[test]
fn resolve_effective_hud_covers_inheritance_cloning_and_legacy_fallbacks() {
    use crate::hud::resolve_effective_hud;
    use crate::{
        GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, HudBackend,
        MetalHudAlignment, MetalHudSettings, ResolvedHud,
    };

    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    global.mangohud.fps_limit = Some(90);
    global.metal.alignment = MetalHudAlignment::BottomRight;

    // Inherit global profile on Linux & macOS
    let inherit = GameHudSettings::default();
    match resolve_effective_hud(&global, &inherit, false, false, HudBackend::MangoHud) {
        ResolvedHud::MangoHudProfile(p) => assert_eq!(p.fps_limit, Some(90)),
        other => panic!("expected profile, got {other:?}"),
    }
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, false, HudBackend::MetalHud),
        ResolvedHud::MetalHud(MetalHudSettings {
            alignment: MetalHudAlignment::BottomRight
        })
    );

    // Disabled overrides global active profile
    let disabled = GameHudSettings {
        mode: GameHudMode::Disabled,
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&global, &disabled, true, true, HudBackend::MangoHud),
        ResolvedHud::Disabled
    );
    assert_eq!(
        resolve_effective_hud(&global, &disabled, true, true, HudBackend::MetalHud),
        ResolvedHud::Disabled
    );

    // Custom mode clones global when custom profiles are None
    let mut custom = GameHudSettings {
        mode: GameHudMode::Custom,
        ..Default::default()
    };
    custom.ensure_custom_from(&global);
    assert_eq!(custom.custom_mangohud.as_ref().unwrap().fps_limit, Some(90));
    assert_eq!(
        custom.custom_metal.as_ref().unwrap().alignment,
        MetalHudAlignment::BottomRight
    );

    // Legacy fallbacks when global mode is Off and game inherits global
    let off_global = GlobalHudSettings::default();
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, true, false, HudBackend::MangoHud),
        ResolvedHud::MangoHudProfile(Box::new(off_global.mangohud.clone()))
    );
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, false, true, HudBackend::MetalHud),
        ResolvedHud::MetalHud(MetalHudSettings::default())
    );
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, false, false, HudBackend::MangoHud),
        ResolvedHud::Off
    );
    assert_eq!(
        resolve_effective_hud(&global, &inherit, true, true, HudBackend::Unsupported),
        ResolvedHud::Off
    );
}
