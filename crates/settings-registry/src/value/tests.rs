use super::*;

#[test]
fn environment_text_reads_lines_and_launch_lines() {
    let rows = vec![
        ("DXVK_HUD".to_string(), "fps".to_string()),
        ("WINEDLLOVERRIDES".to_string(), "dxgi=n,b".to_string()),
    ];
    let text = env_text(&rows);
    assert_eq!(text, "DXVK_HUD=fps\nWINEDLLOVERRIDES=dxgi=n,b");
    assert_eq!(parse_env_text(&text).unwrap().vars, rows);

    let parsed = parse_env_text(
        "# from the wiki\n\nexport A=1\nLABEL=two words\nQUOTED=\"x y\"\nB=2 C=3\nA=4\n",
    )
    .unwrap();
    assert_eq!(
        parsed.vars,
        vec![
            ("LABEL".into(), "two words".into()),
            ("QUOTED".into(), "\"x y\"".into()),
            ("B".into(), "2".into()),
            ("C".into(), "3".into()),
            ("A".into(), "4".into()),
        ]
    );
    assert!(parsed.args.is_empty() && parsed.wrapper.is_none());

    let line = parse_env_text(
        "PROTON_USE_WINED3D=1 DXVK_ASYNC=\"1\" gamemoderun mangohud --dlsym %command% -dx11 \"-name x\"",
    )
    .unwrap();
    assert_eq!(
        line.vars,
        vec![
            ("PROTON_USE_WINED3D".into(), "1".into()),
            ("DXVK_ASYNC".into(), "1".into()),
        ]
    );
    assert!(line.game_mode && line.mangohud);
    assert_eq!(line.wrapper, None);
    assert_eq!(line.args, vec!["-dx11".to_string(), "-name x".to_string()]);

    let scope = parse_env_text("gamescope -W 1920 -f -- %command%").unwrap();
    assert_eq!(
        scope.wrapper,
        Some(("gamescope".into(), "-W 1920 -f --".into()))
    );
    assert!(scope.vars.is_empty() && !scope.game_mode);
}

#[test]
fn environment_text_names_the_line_it_cannot_read() {
    irori_ui::i18n::register(crate::CATALOGS);
    let err = parse_env_text("A=1\njust words").unwrap_err();
    assert!(err.contains('2'), "{err}");
    assert!(parse_env_text("=value").is_err());
    assert!(parse_env_text("TWO WORDS=x").is_err());
    assert_eq!(
        parse_env_text("  \n# only a comment").unwrap(),
        EnvText::default()
    );
}

#[test]
fn gamescope_switch_follows_older_settings() {
    let on: Value = serde_json::json!({"gamescope": {"enableUpscaling": true}});
    assert!(bool_at(&on, "gamescope.iroriEnabled"));
    let off: Value =
        serde_json::json!({"gamescope": {"enableUpscaling": true, "iroriEnabled": false}});
    assert!(!bool_at(&off, "gamescope.iroriEnabled"));
    assert!(bool_at(&off, "gamescope.enableUpscaling"));
}
use irori_settings_schema::AppSettings;

#[test]
fn dotted_paths_read_and_write() {
    let mut v = serde_json::json!({"a": {"b": 1}, "c": true});
    assert_eq!(get_path(&v, "a.b"), Some(&Value::from(1)));
    assert!(set_path(&mut v, "a.b", Value::from(2)));
    assert!(set_path(&mut v, "d.e", Value::from("x")));
    assert_eq!(v["d"]["e"], "x");
    assert!(!set_path(&mut v, "c.x", Value::from(1)));
}

#[test]
fn app_settings_round_trip_through_paths() {
    let s = AppSettings::default();
    let s = with_path(&s, "exitToTray", Value::Bool(true)).unwrap();
    assert!(s.exit_to_tray);
    let s = with_path(&s, "iroriUi.fontSize", Value::from(18.0)).unwrap();
    assert_eq!(s.ui.font_size, 18.0);
    let s = with_path(&s, "gamescope.fpsLimiter", Value::from("60")).unwrap();
    assert_eq!(s.game.gamescope.fps_limiter, "60");
    let s = with_path(&s, "steamRuntime", Value::Bool(false)).unwrap();
    assert_eq!(s.game.steam_runtime, None);
    let s = with_path(&s, "steamRuntime", Value::from("umu-sniper")).unwrap();
    assert_eq!(s.game.steam_runtime.as_deref(), Some("umu-sniper"));
    assert!(with_path(&s, "exitToTray", Value::from("yes")).is_err());
}

#[test]
fn writing_the_default_clears_the_override() {
    let defaults = GameSettings::default();
    let effective = GameSettings {
        show_fps: true,
        ..defaults.clone()
    };
    let plan = plan_game_write(&defaults, &effective, "showFps", Value::Bool(false)).unwrap();
    assert_eq!(plan, None);
    let plan = plan_game_write(&defaults, &defaults, "showFps", Value::Bool(true)).unwrap();
    assert_eq!(plan, Some(Value::Bool(true)));
}

#[test]
fn a_game_list_stores_only_its_own_entries() {
    let defaults = GameSettings {
        environment_options: vec![irori_settings_schema::EnvVar {
            key: "FOO".into(),
            value: "1".into(),
        }],
        ..Default::default()
    };
    let rows = serde_json::json!([
        {"key": "FOO", "value": "1"},
        {"key": "OWN", "value": "2"},
    ]);
    let plan = plan_game_write(&defaults, &defaults, "enviromentOptions", rows).unwrap();
    assert_eq!(
        plan,
        Some(serde_json::json!([{"key": "OWN", "value": "2"}]))
    );
    // Deleting the inherited row writes a removal.
    let plan = plan_game_write(
        &defaults,
        &defaults,
        "enviromentOptions",
        serde_json::json!([]),
    )
    .unwrap();
    assert_eq!(
        plan,
        Some(serde_json::json!([{"key": "FOO", "iroriRemoved": true}]))
    );
}

#[test]
fn nested_write_overrides_the_parent_object() {
    let defaults = GameSettings::default();
    let plan = plan_game_write(
        &defaults,
        &defaults,
        "gamescope.fpsLimiter",
        Value::from("60"),
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan["fpsLimiter"], "60");
    assert_eq!(plan["windowType"], "fullscreen");

    let mut overrides = GameSettingsOverrides::default();
    overrides.set("gamescope", plan);
    let effective = overrides.apply(&defaults);
    assert_eq!(effective.gamescope.fps_limiter, "60");
    // Clearing the nested value again returns to the inherited object.
    let back = plan_game_write(
        &defaults,
        &effective,
        "gamescope.fpsLimiter",
        Value::from(""),
    )
    .unwrap();
    assert_eq!(back, None);
}

#[test]
fn explicit_choices_survive_default_changes() {
    let mut defaults = GameSettings::default();
    let mut o = GameSettingsOverrides::default();
    o.set("showFps", Value::Bool(true));
    o.set("enableEsync", Value::Bool(true));
    assert_eq!(
        effective_overrides(&defaults, &o),
        vec!["showFps".to_string(), "enableEsync".to_string()]
    );
    defaults.show_fps = true;
    assert_eq!(effective_overrides(&defaults, &o).len(), 2);
    let choice = explicit_edit(
        &defaults,
        &defaults,
        &o,
        "gamescope.fpsLimiter",
        Value::from("60"),
    )
    .unwrap()
    .unwrap();
    assert!(choice.get("windowType").is_none());
    o.set("gamescope", choice);
    defaults.gamescope.window_type = "borderless".into();
    let game = o.apply(&defaults);
    assert_eq!(game.gamescope.fps_limiter, "60");
    assert_eq!(game.gamescope.window_type, "borderless");
}

#[test]
fn effective_overrides_excludes_metadata_pins_and_dormant_off_panels() {
    let mut defaults = GameSettings::default();
    let mut o = GameSettingsOverrides::default();
    o.set("iroriGameDbId", Value::from("125633"));
    o.set("iroriIgdbId", Value::from("999"));
    o.set(
        "gamescope",
        serde_json::json!({
            "iroriEnabled": false,
            "upscaleWidth": "3440",
            "upscaleHeight": "1440",
            "fpsLimiterNoFocus": "15"
        }),
    );
    o.set(
        "iroriLsfg",
        serde_json::json!({ "enabled": false, "layer": "mako", "multiplier": 2 }),
    );
    o.set("iroriAfmf", serde_json::json!({ "enabled": false }));
    o.set("iroriVkBasalt", serde_json::json!({ "enabled": false }));
    o.set("iroriReplay", serde_json::json!({ "enabled": false }));
    o.set("iroriSmoothMotion", Value::Bool(false));
    o.set("iroriSmoothMotionGraphicsQueue", Value::Bool(true));
    o.set(
        "iroriGameHud",
        serde_json::json!({ "mode": "inheritGlobal" }),
    );
    o.set("iroriFsr4Upgrade", Value::Bool(true));

    assert_eq!(
        effective_overrides(&defaults, &o),
        vec!["iroriFsr4Upgrade".to_string()],
        "metadata pins and dormant off feature panels must stay hidden from Customizations"
    );

    // Turning Gamescope ON globally makes an explicit per-game OFF override meaningful again.
    defaults.gamescope.enabled = Some(true);
    let keys = effective_overrides(&defaults, &o);
    assert!(keys.contains(&"gamescope".to_string()));
    assert!(!keys.contains(&"iroriGameDbId".to_string()));
}

#[test]
fn diff_keeps_only_changed_keys() {
    let defaults = GameSettings::default();
    let effective = with_path(&defaults, "gamescope.enableUpscaling", Value::Bool(true)).unwrap();
    let o = GameSettingsOverrides::diff(&defaults, &effective);
    assert_eq!(o.0.keys().collect::<Vec<_>>(), vec!["gamescope"]);
}

#[test]
fn text_conversion_validates_kinds() {
    let num = TextKind::Number { min: 5, max: 60 };
    assert_eq!(text_to_value(" 10 ", num), Ok(Value::from(10)));
    assert!(text_to_value("4", num).is_err());
    assert!(text_to_value("ten", num).is_err());
    let digits = TextKind::Digits { max_len: 3 };
    assert_eq!(text_to_value("", digits), Ok(Value::from("")));
    assert_eq!(text_to_value("144", digits), Ok(Value::from("144")));
    assert!(text_to_value("1440", digits).is_err());
    assert!(text_to_value("-1", digits).is_err());
    assert!(text_to_value("0", digits).is_err());
    assert_eq!(value_to_text(Some(&Value::from(7))), "7");
    assert_eq!(value_to_text(None), "");
}

#[test]
fn launcher_args_reject_env_and_command_syntax() {
    assert!(validate_launcher_args("-dx11 -nolauncher").is_ok());
    assert!(validate_launcher_args("--width=1920").is_ok());
    assert!(validate_launcher_args("%command% -dx11").is_err());
    assert!(validate_launcher_args("DXVK_HUD=1").is_err());
}

#[test]
fn discord_ids_are_snowflakes_or_empty() {
    assert!(validate_discord_client_id("").is_ok());
    assert!(validate_discord_client_id(" 1234567890123456789 ").is_ok());
    assert!(validate_discord_client_id("12345").is_err());
    assert!(validate_discord_client_id("12345678901234567x9").is_err());
    assert!(validate_discord_client_id("123456789012345678901").is_err());
}

#[test]
fn session_track_process_requires_empty_or_at_least_three_chars() {
    assert!(validate_session_track_process("").is_ok());
    assert!(validate_session_track_process("   ").is_ok());
    assert!(validate_session_track_process("ab").is_err());
    assert!(validate_session_track_process("  ab ").is_err());
    assert!(validate_session_track_process("java").is_ok());
}

#[test]
fn dll_override_rows_validate_and_normalize() {
    let existing = vec!["dxgi".to_string()];
    assert_eq!(
        validate_dll_override(" nvapi ", "Disabled", &existing, None),
        Ok(("nvapi".into(), "d".into()))
    );
    assert_eq!(
        validate_dll_override("d3d11", "native, builtin", &existing, None),
        Ok(("d3d11".into(), "n,b".into()))
    );
    assert!(validate_dll_override("DXGI.dll", "b", &existing, None).is_err());
    assert!(validate_dll_override("dxgi", "b", &existing, Some(0)).is_ok());
    assert!(validate_dll_override("", "b", &existing, None).is_err());
    assert!(validate_dll_override("a;b", "b", &existing, None).is_err());
    assert!(validate_dll_override("x", "", &existing, None).is_err());
    assert!(validate_dll_override("x", "sometimes", &existing, None).is_err());
}

#[test]
fn env_rows_validate_and_split() {
    let existing = vec!["A".to_string(), "B".to_string()];
    assert_eq!(validate_env_key(" C ", &existing, None), Ok("C".into()));
    assert!(validate_env_key("A", &existing, None).is_err());
    assert_eq!(validate_env_key("A", &existing, Some(0)), Ok("A".into()));
    assert!(validate_env_key("", &existing, None).is_err());
    assert!(validate_env_key("A B", &existing, None).is_err());
    assert_eq!(
        split_assignment("DXVK_HUD=fps", ""),
        ("DXVK_HUD".into(), "fps".into())
    );
    assert_eq!(split_assignment("K", " v "), ("K".into(), "v".into()));
}

#[test]
fn row_edits() {
    let rows = serde_json::json!([{"key": "A"}]);
    let rows = upsert_row(&rows, None, serde_json::json!({"key": "B"}));
    let rows = upsert_row(&rows, Some(0), serde_json::json!({"key": "C"}));
    assert_eq!(rows, serde_json::json!([{"key": "C"}, {"key": "B"}]));
    assert_eq!(remove_row(&rows, 1), serde_json::json!([{"key": "C"}]));
}

#[test]
fn sandbox_leaf_write_preserves_inherited_network_flag() {
    let defaults = GameSettings {
        sandbox: irori_settings_schema::SandboxSettings {
            no_network: true,
            no_home: true,
        },
        ..GameSettings::default()
    };
    let plan = plan_game_write(&defaults, &defaults, "iroriSandbox.noHome", false.into())
        .unwrap()
        .unwrap();
    assert_eq!(plan, serde_json::json!({"noHome": false}));

    let mut overrides = GameSettingsOverrides::default();
    overrides.set("iroriSandbox", plan);
    let eff = overrides.apply(&defaults);
    assert!(eff.sandbox.no_network);
    assert!(!eff.sandbox.no_home);

    // Changing global `noNetwork` off is not frozen by the `noHome` override.
    let mut updated = defaults;
    updated.sandbox.no_network = false;
    assert!(!overrides.apply(&updated).sandbox.no_network);
    assert!(!overrides.apply(&updated).sandbox.no_home);
}
