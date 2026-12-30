use super::*;

#[test]
fn missing_keys_read_as_the_defaults() {
    let prefs: ControllerPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs, ControllerPrefs::default());
    assert!(prefs.hide_pointer);
    assert!(prefs.desktop_navigation);
    let prefs: ControllerPrefs =
        serde_json::from_str(r#"{"hidePointer":false,"desktopNavigation":false}"#).unwrap();
    assert!(!prefs.hide_pointer);
    assert!(!prefs.desktop_navigation);
    let json = serde_json::to_value(&prefs).unwrap();
    assert_eq!(json["desktopNavigation"], false);
    let back: ControllerPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back, prefs);
}

#[test]
fn choices_round_trip_and_unknown_ones_read_as_automatic() {
    let prefs = ControllerPrefs {
        confirm_button: ConfirmButton::East,
        glyphs: GlyphStyle::PlayStation,
        buttons: [("west".to_owned(), "menu".to_owned())].into(),
        ..ControllerPrefs::default()
    };
    let json = serde_json::to_value(&prefs).unwrap();
    assert_eq!(json["confirmButton"], "east");
    assert_eq!(json["glyphs"], "play_station");
    assert_eq!(json["buttons"]["west"], "menu");
    let back: ControllerPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back, prefs);
    let newer: ControllerPrefs =
        serde_json::from_str(r#"{"confirmButton":"left","glyphs":"steam"}"#).unwrap();
    assert_eq!(newer.confirm_button, ConfirmButton::Auto);
    assert_eq!(newer.glyphs, GlyphStyle::Auto);
}

#[test]
fn calibrations_round_trip_and_omit_when_empty() {
    let empty = ControllerPrefs::default();
    let empty_json = serde_json::to_value(&empty).unwrap();
    assert!(empty_json.get("calibrations").is_none());
    assert!(empty_json.get("sdlProfiles").is_none());

    let mut map = BTreeMap::new();
    map.insert("south".to_owned(), "east".to_owned());
    map.insert("left_trigger".to_owned(), "left_trigger".to_owned());
    let mut prefs = ControllerPrefs::default();
    prefs.calibrations.insert("045e:0b12".to_owned(), map);

    let json = serde_json::to_value(&prefs).unwrap();
    assert_eq!(json["calibrations"]["045e:0b12"]["south"], "east");
    let back: ControllerPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back, prefs);
}

#[test]
fn sdl_gamecontrollerconfig_swaps_remapped_buttons_and_builds_steam_snippet() {
    let mut prefs = ControllerPrefs::default();
    let profile = SdlControllerProfile {
        guid: "030000004c050000e60c000011810000".into(),
        name: "PS5, Controller".into(),
        base_mapping: "a:b0,b:b1,x:b3,y:b2,leftshoulder:b4,rightshoulder:b5,leftx:a0,lefty:a1"
            .into(),
    };
    prefs.sdl_profiles.insert("054c:0ce6".into(), profile);

    // Identity calibration emits nothing.
    let mut identity = BTreeMap::new();
    identity.insert("south".into(), "south".into());
    prefs.calibrations.insert("054c:0ce6".into(), identity);
    assert_eq!(prefs.sdl_gamecontrollerconfig(), None);

    // Swapping South <-> East rewrites a:b1 and b:b0 while keeping x/y/axes intact.
    let mut swap = BTreeMap::new();
    swap.insert("south".into(), "east".into());
    swap.insert("east".into(), "south".into());
    prefs.calibrations.insert("054c:0ce6".into(), swap);

    let line = prefs
        .sdl_gamecontrollerconfig_for("054c:0ce6")
        .expect("generated SDL mapping");
    assert!(line.starts_with("030000004c050000e60c000011810000,PS5 Controller,"));
    assert!(
        line.contains("a:b1,"),
        "logical A gets physical East (b1): {line}"
    );
    assert!(
        line.contains("b:b0,"),
        "logical B gets physical South (b0): {line}"
    );
    assert!(line.contains("x:b3,"), "unremapped X kept: {line}");
    assert!(line.contains("leftx:a0,"), "axes preserved: {line}");

    let steam = prefs
        .steam_launch_options(Some("054c:0ce6"))
        .expect("steam snippet");
    assert!(steam.starts_with("SDL_GAMECONTROLLERCONFIG=\""));
    assert!(steam.ends_with("\" %command%"));

    // Merging preserves user's own custom SDL_GAMECONTROLLERCONFIG without duplicating.
    let mut env = BTreeMap::new();
    env.insert("SDL_GAMECONTROLLERCONFIG".into(), "custom_line".into());
    merge_sdl_gamecontrollerconfig(&mut env, &line);
    assert_eq!(
        env["SDL_GAMECONTROLLERCONFIG"],
        format!("custom_line\n{line}")
    );
    merge_sdl_gamecontrollerconfig(&mut env, &line);
    assert_eq!(
        env["SDL_GAMECONTROLLERCONFIG"],
        format!("custom_line\n{line}")
    );
}

#[test]
fn game_remap_toggle_profiles_and_per_game_overrides() {
    let mut prefs = ControllerPrefs::default();
    let sdl = SdlControllerProfile {
        guid: "030000005e040000120b000001050000".into(),
        name: "Xbox Controller".into(),
        base_mapping: "a:b0,b:b1,x:b2,y:b3,leftshoulder:b4,rightshoulder:b5".into(),
    };
    prefs.sdl_profiles.insert("045e:0b12".into(), sdl);

    // Put A<->B swap in Default profile.
    let mut default_swap = BTreeMap::new();
    default_swap.insert("south".into(), "east".into());
    default_swap.insert("east".into(), "south".into());
    prefs.calibrations.insert("045e:0b12".into(), default_swap);

    // Create a named profile ("Bumper Jumper") with A<->LB swap.
    let fps_id = prefs.create_game_profile("Bumper Jumper", None);
    assert_eq!(prefs.active_game_profile_id(), fps_id);
    let mut fps_swap = BTreeMap::new();
    fps_swap.insert("south".into(), "left_shoulder".into());
    fps_swap.insert("left_shoulder".into(), "south".into());
    prefs
        .remaps_for_profile_mut(&fps_id)
        .unwrap()
        .insert("045e:0b12".into(), fps_swap);

    // Global enabled + active profile = Bumper Jumper -> emits a:b4, leftshoulder:b0.
    let active_cfg = prefs.sdl_gamecontrollerconfig().unwrap();
    assert!(active_cfg.contains("a:b4,") && active_cfg.contains("leftshoulder:b0,"));

    // Per-game override "off" suppresses injection even while global is on.
    assert_eq!(
        prefs.sdl_gamecontrollerconfig_for_override(Some(GAME_PROFILE_OFF)),
        None
    );

    // Disabling global remap pauses injection for games without override...
    prefs.game_remap_enabled = false;
    assert_eq!(prefs.sdl_gamecontrollerconfig(), None);
    assert_eq!(prefs.sdl_gamecontrollerconfig_for("045e:0b12"), None);
    // ...while a per-game override explicitly picking Default or Bumper Jumper still applies!
    let forced_default = prefs
        .sdl_gamecontrollerconfig_for_override(Some(DEFAULT_GAME_PROFILE_ID))
        .unwrap();
    assert!(forced_default.contains("a:b1,") && forced_default.contains("b:b0,"));
    let forced_fps = prefs
        .sdl_gamecontrollerconfig_for_override(Some(&fps_id))
        .unwrap();
    assert!(forced_fps.contains("a:b4,"));

    // Steam snippet stays available for manual per-game copy even when global is off.
    assert!(prefs.steam_launch_options(Some("045e:0b12")).is_some());

    // Renaming and deleting custom profile falls back cleanly to default.
    assert!(prefs.rename_game_profile(&fps_id, "FPS Jump"));
    assert_eq!(prefs.game_profile(&fps_id).unwrap().name, "FPS Jump");
    assert!(prefs.delete_game_profile(&fps_id));
    assert_eq!(prefs.active_game_profile_id(), DEFAULT_GAME_PROFILE_ID);
}

#[test]
fn profile_file_sync_and_combined_steam_launch_options() {
    let dir = tempfile::tempdir().unwrap();
    let paths = irori_core::Paths::under(dir.path());
    let mut prefs = ControllerPrefs::default();
    prefs.sdl_profiles.insert(
        "045e:0b12".into(),
        SdlControllerProfile {
            guid: "030000005e040000120b000001050000".into(),
            name: "Xbox Controller".into(),
            base_mapping: "a:b0,b:b1,x:b2,y:b3".into(),
        },
    );
    let id = prefs.create_game_profile("Teste", None);
    let mut swap = BTreeMap::new();
    swap.insert("south".into(), "east".into());
    swap.insert("east".into(), "south".into());
    prefs
        .remaps_for_profile_mut(&id)
        .unwrap()
        .insert("045e:0b12".into(), swap);

    prefs.sync_profile_files(&paths);
    let file = paths.controller_profile_file(&id);
    let body = std::fs::read_to_string(&file).unwrap();
    assert!(body.contains("# Irori controller remap profile: Teste"));
    assert!(body.contains("a:b1,"));
    assert!(body.contains("b:b0,"));

    let prefix = steam_env_prefix_for_profile_file(&file);
    assert!(prefix.starts_with("SDL_GAMECONTROLLERCONFIG_FILE=\""));

    // Alone -> ends with %command%.
    let solo = combine_steam_launch_options(Some(&prefix), None).unwrap();
    assert_eq!(solo, format!("{prefix} %command%"));

    // Combined with MangoHud -> single %command% at the end with both active.
    let hud = "MANGOHUD_CONFIGFILE=\"/tmp/global.conf\" MANGOHUD_PRESETSFILE=\"/tmp/global_presets.conf\" mangohud --dlsym %command%";
    let both = combine_steam_launch_options(Some(&prefix), Some(hud)).unwrap();
    assert_eq!(both, format!("{prefix} {hud}"));
    assert_eq!(both.matches("%command%").count(), 1);
}

#[test]
fn presets_seed_remaps_and_count_non_identity_entries() {
    let mut prefs = ControllerPrefs::default();
    let key = "045e:0b12".to_owned();
    prefs.sdl_profiles.insert(
        key.clone(),
        SdlControllerProfile {
            guid: "030000005e040000120b000001050000".into(),
            name: "Xbox Controller".into(),
            base_mapping: "a:b0,b:b1,x:b2,y:b3,leftshoulder:b4,rightshoulder:b5".into(),
        },
    );

    let std_id = prefs.create_game_profile_with_preset(
        GameRemapPreset::Standard.default_name(),
        std::slice::from_ref(&key),
        GameRemapPreset::Standard,
    );
    assert_eq!(prefs.remap_count_for_profile(&std_id, Some(&key)), 0);
    assert_eq!(
        prefs.sdl_gamecontrollerconfig_for_profile(&std_id, Some(&key)),
        None
    );

    let nin_id = prefs.create_game_profile_with_preset(
        GameRemapPreset::NintendoSwap.default_name(),
        std::slice::from_ref(&key),
        GameRemapPreset::NintendoSwap,
    );
    assert_eq!(prefs.remap_count_for_profile(&nin_id, Some(&key)), 4);
    let nin_sdl = prefs
        .sdl_gamecontrollerconfig_for_profile(&nin_id, Some(&key))
        .unwrap();
    assert!(nin_sdl.contains("a:b1,") && nin_sdl.contains("b:b0,"));
    assert!(nin_sdl.contains("x:b3,") && nin_sdl.contains("y:b2,"));

    let souls_id = prefs.create_game_profile_with_preset(
        GameRemapPreset::Souls.default_name(),
        &[],
        GameRemapPreset::Souls,
    );
    assert_eq!(prefs.remap_count_for_profile(&souls_id, None), 2);
    let souls_sdl = prefs
        .sdl_gamecontrollerconfig_for_profile(&souls_id, Some(&key))
        .unwrap();
    assert!(souls_sdl.contains("b:b4,") && souls_sdl.contains("leftshoulder:b1,"));

    let bj_id = prefs.create_game_profile_with_preset(
        GameRemapPreset::BumperJumper.default_name(),
        std::slice::from_ref(&key),
        GameRemapPreset::BumperJumper,
    );
    assert_eq!(prefs.remap_count_for_profile(&bj_id, Some(&key)), 2);
    let bj_sdl = prefs
        .sdl_gamecontrollerconfig_for_profile(&bj_id, Some(&key))
        .unwrap();
    assert!(bj_sdl.contains("a:b4,") && bj_sdl.contains("leftshoulder:b0,"));

    // GameSettings serde round-trip for iroriScControllerProfile and iroriVirtualXboxPad.
    let mut gs = crate::settings::GameSettings::default();
    assert!(serde_json::to_value(&gs).unwrap()["iroriScControllerProfile"].is_null());
    assert!(serde_json::to_value(&gs).unwrap()["iroriVirtualXboxPad"].is_null());
    gs.sc_controller_profile = Some("Desktop".into());
    gs.virtual_xbox_pad = Some(true);
    let val = serde_json::to_value(&gs).unwrap();
    assert_eq!(val["iroriScControllerProfile"], "Desktop");
    assert_eq!(val["iroriVirtualXboxPad"], true);
    let back: crate::settings::GameSettings = serde_json::from_value(val).unwrap();
    assert_eq!(back.sc_controller_profile.as_deref(), Some("Desktop"));
    assert_eq!(back.virtual_xbox_pad, Some(true));

    // Global ControllerPrefs virtual_xbox_pad default & override precedence.
    let mut ctrl = ControllerPrefs::default();
    assert!(!ctrl.virtual_xbox_pad);
    assert!(!ctrl.effective_virtual_xbox_pad(None));
    assert!(ctrl.effective_virtual_xbox_pad(Some(true)));
    ctrl.virtual_xbox_pad = true;
    assert!(ctrl.effective_virtual_xbox_pad(None));
    assert!(!ctrl.effective_virtual_xbox_pad(Some(false)));
    let json = serde_json::to_value(&ctrl).unwrap();
    assert_eq!(json["virtualXboxPad"], true);
    assert_eq!(json["dsuServerEnabled"], false);
    assert_eq!(json["dsuPort"], DEFAULT_DSU_PORT);
    let roundtrip: ControllerPrefs = serde_json::from_value(json).unwrap();
    assert!(roundtrip.virtual_xbox_pad);
    assert!(!roundtrip.dsu_server_enabled);
    assert_eq!(roundtrip.dsu_port, DEFAULT_DSU_PORT);

    // DSU port validation clamps privileged ports (< 1024) back to default.
    assert_eq!(clamp_dsu_port(0), DEFAULT_DSU_PORT);
    assert_eq!(clamp_dsu_port(80), DEFAULT_DSU_PORT);
    assert_eq!(clamp_dsu_port(1023), DEFAULT_DSU_PORT);
    assert_eq!(clamp_dsu_port(1024), 1024);
    assert_eq!(clamp_dsu_port(26761), 26761);
    assert_eq!(clamp_dsu_port(65535), 65535);
    let mut dsu_ctrl = ControllerPrefs {
        dsu_server_enabled: true,
        dsu_port: 500,
        ..Default::default()
    };
    assert_eq!(dsu_ctrl.effective_dsu_port(), DEFAULT_DSU_PORT);
    dsu_ctrl.dsu_port = 26765;
    assert_eq!(dsu_ctrl.effective_dsu_port(), 26765);
}
