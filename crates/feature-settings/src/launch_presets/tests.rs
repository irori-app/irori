use super::*;
use irori_core::Runner;

#[test]
fn names_builtin_presets_by_id() {
    // Joined, so the catalog test doesn't take the stem for a key.
    let stem = ["settings", "presets", "builtin", "steam_deck_handheld"].join(".");
    assert_eq!(builtin_key("builtin:steam-deck-handheld"), Some(stem));
    assert_eq!(builtin_key("user:12ab"), None);
    assert_eq!(setting_label_key("gamescope"), "settings.group.gamescope");
    assert_eq!(
        setting_label_key("showMangohud"),
        "settings.field.show_mangohud.label"
    );
}

#[test]
fn every_preset_key_and_builtin_has_text() {
    let en: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).unwrap();
    for key in irori_settings_schema::launch_extras::PRESET_KEYS {
        let label = setting_label_key(key);
        assert_ne!(label, "settings.presets.other_setting", "{key}");
        assert!(en.contains_key(label), "{label}");
    }
    for host in [
        irori_core::HostPlatform::Linux,
        irori_core::HostPlatform::Mac,
        irori_core::HostPlatform::Windows,
    ] {
        for preset in irori_settings_schema::launch_extras::builtin_presets(host) {
            let stem = builtin_key(&preset.id).unwrap();
            for part in ["name", "description"] {
                let key = format!("{stem}.{part}");
                assert!(en.contains_key(&key), "{key}");
            }
        }
    }
}

#[test]
fn filters_games_by_title() {
    let games = vec![
        (GameId::new(Runner::Gog, "1"), "Hades".to_string()),
        (GameId::new(Runner::Gog, "2"), "Hades II".to_string()),
        (GameId::new(Runner::Gog, "3"), "Celeste".to_string()),
    ];
    assert_eq!(filter_games(&games, ""), vec![0, 1, 2]);
    assert_eq!(filter_games(&games, " hades "), vec![0, 1]);
    assert!(filter_games(&games, "zelda").is_empty());
}

#[test]
fn older_32_bit_preset_is_flagged_per_game_and_produces_tags() {
    crate::i18n::register();
    let presets =
        irori_settings_schema::launch_extras::builtin_presets(irori_core::HostPlatform::Linux);
    for p in &presets {
        assert_eq!(is_per_game_oriented(p), p.id == "builtin:older-32-bit-game");
        assert!(!preset_tags(p).is_empty(), "{}", p.id);
    }
}

#[test]
fn offers_every_installed_copy_of_an_entry() {
    let copy = |runner, app: &str| {
        let g = irori_core::GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: "Hades".into(),
            is_installed: true,
            ..Default::default()
        };
        std::sync::Arc::new(g.finalize())
    };
    let grouped = irori_services::copies::group(
        vec![copy(Runner::Legendary, "e"), copy(Runner::Gog, "g")],
        &irori_services::UserData::default(),
        true,
        &[],
    );
    let library = irori_services::LibrarySnapshot::new(1, grouped, Default::default());
    assert_eq!(library.games.len(), 1);
    let ids: Vec<GameId> = installed_games(&library)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        ids,
        [
            GameId::new(Runner::Legendary, "e"),
            GameId::new(Runner::Gog, "g")
        ]
    );
}

#[test]
fn hides_nvidia_preset_on_non_nvidia_hosts_for_both_game_and_defaults() {
    let game = FormTarget::Game(GameId::new(Runner::Gog, "witcher"));
    assert!(should_hide_nvidia_preset(&game, Some(false)));
    assert!(should_hide_nvidia_preset(
        &FormTarget::Defaults,
        Some(false)
    ));
    assert!(!should_hide_nvidia_preset(
        &FormTarget::Defaults,
        Some(true)
    ));
    assert!(!should_hide_nvidia_preset(&FormTarget::Defaults, None));
    assert!(!should_hide_nvidia_preset(&FormTarget::App, Some(false)));
}

#[gpui_kit::test]
fn scenario_execution_gpu_filter_32_bit_warning_and_steam_deck_target(
    cx: &mut gpui_kit::TestAppContext,
) {
    use irori_core::HostPlatform;
    use irori_settings_schema::launch_extras::builtin_presets;
    let presets = builtin_presets(HostPlatform::Linux);
    let old = presets
        .iter()
        .find(|p| p.id == "builtin:older-32-bit-game")
        .unwrap()
        .clone();
    let deck = presets
        .iter()
        .find(|p| p.id == "builtin:steam-deck-handheld")
        .unwrap()
        .clone();
    for host in [HostPlatform::Windows, HostPlatform::Mac] {
        assert!(
            !builtin_presets(host)
                .iter()
                .any(|p| p.id == deck.id || p.id == "builtin:low-latency-nvidia")
        );
    }
    // Start with the non-probing target, then inject only the hardware result
    // and OS catalog. This must work without access to any real GPU.
    let (handle, panel) = crate::ui_tests::open(cx, move |w, cx| {
        let mut p = LaunchPresetsPanel::new(FormTarget::App, w, cx);
        p.target = FormTarget::Defaults;
        p.has_nvidia_gpu = Some(true);
        p.presets = presets
            .into_iter()
            .filter(|p| p.id == "builtin:low-latency-nvidia")
            .collect();
        p.choosing = true;
        p
    });
    let mut window = gpui_kit::VisualTestContext::from_window(handle, cx);
    window.run_until_parked();
    assert!(window.debug_bounds("preset-chip-0").is_some());
    let b = window.read(backend);
    let before = b.settings.app().game.clone();
    window.update(|_, cx| {
        panel.update(cx, |p, cx| {
            p.has_nvidia_gpu = Some(false);
            cx.notify();
        })
    });
    window.run_until_parked();
    assert!(window.debug_bounds("preset-chip-0").is_none());
    window.update(|w, cx| panel.update(cx, |p, cx| p.apply(old, w, cx)));
    window.run_until_parked();
    let cancel = window
        .debug_bounds("preset-apply-defaults-cancel")
        .expect("global 32-bit warning");
    window.simulate_click(cancel.center(), Default::default());
    window.run_until_parked();
    assert_eq!(b.settings.app().game, before);
    let target = GameId::new(Runner::Sideload, "preset-only");
    let other = GameId::new(Runner::Sideload, "other-game");
    let before_other = b.settings.overrides(&other);
    b.settings
        .apply_launch_preset(&deck, std::slice::from_ref(&target));
    let game = b.settings.game(&target);
    assert!(game.gamescope.is_enabled() && game.enable_fsync);
    assert_eq!(game.gamescope.upscale_width, "1280");
    assert_eq!(game.gamescope.upscale_height, "800");
    assert_eq!(b.settings.overrides(&other), before_other);
    assert_eq!(b.settings.app().game, before);
}

#[gpui_kit::test]
fn scenario_execution_preset_captures_only_selected_settings(cx: &mut gpui_kit::TestAppContext) {
    let id = GameId::new(Runner::Sideload, "preset-capture");
    let (handle, panel) =
        crate::ui_tests::open(cx, |w, cx| LaunchPresetsPanel::new(FormTarget::App, w, cx));
    cx.update_window(handle, |_, w, cx| {
        let b = backend(cx);
        let scope =
            serde_json::json!({"iroriEnabled":true,"upscaleWidth":"1600","upscaleHeight":"900"});
        for (key, value) in [
            ("enableFsync", serde_json::json!(true)),
            ("gamescope", scope),
            ("DXVKFpsCap", "120".into()),
            ("iroriFpsLimiter", "gamescope".into()),
            ("launcherArgs", "--local".into()),
            ("showMangohud", true.into()),
        ] {
            b.settings.set_game_value(&id, key, Some(value));
        }
        panel.update(cx, |p, cx| {
            p.target = FormTarget::Game(id.clone());
            p.open_naming(w, cx);
            assert!(!p.draft.values.contains_key("launcherArgs"));
            assert!(p.draft.values.contains_key("showMangohud"));
            p.omitted.insert("showMangohud");
            p.naming
                .as_ref()
                .unwrap()
                .update(cx, |s, cx| s.set_value("Example", w, cx));
            p.save(w, cx);
        });
        let saved = b
            .settings
            .app()
            .launch_presets
            .iter()
            .find(|p| p.name == "Example")
            .unwrap()
            .clone();
        assert_eq!(saved.values.len(), 4);
        assert_eq!(saved.values["gamescope"]["upscaleWidth"], "1600");
        assert_eq!(saved.values["enableFsync"], true);
        assert_eq!(saved.values["DXVKFpsCap"], "120");
        assert_eq!(saved.values["iroriFpsLimiter"], "gamescope");
        b.settings.remove_launch_preset(&saved.id);
    })
    .unwrap();
}

#[test]
fn scenario_execution_templates_exclude_every_non_launch_field() {
    let mut raw = serde_json::to_value(irori_settings_schema::GameSettings::default()).unwrap();
    raw["launcherArgs"] = "--private".into();
    raw["winePrefix"] = "/outside".into();
    let all = irori_settings_schema::GameSettingsOverrides(raw.as_object().unwrap().clone());
    let captured = LaunchPreset::capture("user:all".into(), "All".into(), &all);
    assert_eq!(
        captured.keys(),
        irori_settings_schema::launch_extras::PRESET_KEYS
    );
    assert_eq!(captured.values.len(), 18);
    assert!(!captured.values.contains_key("launcherArgs"));
    assert!(!captured.values.contains_key("winePrefix"));
}
