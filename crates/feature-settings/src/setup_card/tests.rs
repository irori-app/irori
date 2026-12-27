use super::*;
use serde_json::json;

#[test]
fn changes_are_grouped_by_section_and_only_real_changes_count() {
    let defaults = GameSettings::default();
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "enableEsync": !defaults.enable_esync,
        // The same as the defaults: no change.
        "showFps": defaults.show_fps,
        "launcherArgs": "-dx11",
    }))
    .unwrap();
    let sections = changed_sections(&defaults, &overrides, false, false);
    let paths: Vec<(FieldSection, Vec<&str>)> = sections
        .iter()
        .map(|(s, f)| (*s, f.iter().map(|f| f.path).collect()))
        .collect();
    assert!(
        paths.contains(&(FieldSection::Wine, vec!["enableEsync"])),
        "{paths:?}"
    );
    assert!(
        paths.contains(&(FieldSection::Launch, vec!["launcherArgs"])),
        "{paths:?}"
    );
    assert!(!paths.iter().any(|(_, f)| f.contains(&"showFps")));
    // Steam starts its games with its own Wine: only Irori's own count.
    let steam = changed_sections(&defaults, &overrides, true, false);
    assert!(steam.iter().all(|(s, _)| *s != FieldSection::Wine));
    assert!(
        changed_sections(&defaults, &GameSettingsOverrides::default(), false, false).is_empty()
    );

    // With Aurelia launch enabled, per-game Aurelia Steam mode counts as changed.
    let aurelia_ov: GameSettingsOverrides = serde_json::from_value(json!({
        "iroriAureliaSteamMode": "host",
    }))
    .unwrap();
    assert!(changed_sections(&defaults, &aurelia_ov, true, false).is_empty());
    let aurelia_changed = changed_sections(&defaults, &aurelia_ov, true, true);
    assert!(aurelia_changed.iter().any(|(s, f)| {
        *s == FieldSection::Launch && f.iter().any(|spec| spec.path == "iroriAureliaSteamMode")
    }));
}

#[test]
fn panel_overrides_are_counted_once_without_duplicating_frame_gen_fields() {
    let defaults = GameSettings::default();
    let overrides: GameSettingsOverrides = serde_json::from_value(json!({
        "iroriLsfg": { "enabled": true, "multiplier": 3 },
        "iroriSmoothMotion": true,
        "iroriVkBasalt": { "enabled": true, "cas": 40 },
        "iroriGameHud": { "mode": "disabled" },
        "iroriReplay": { "enabled": true },
        "iroriEngine": "retroarch",
    }))
    .unwrap();
    let sections = changed_sections(&defaults, &overrides, false, false);
    assert!(
        !sections
            .iter()
            .flat_map(|(_, fs)| fs.iter())
            .any(|f| f.group == "settings.group.frame_generation"),
        "frame_generation fields must not double-count alongside panel overrides"
    );
    let perf_fields: Vec<&FieldSpec> = sections
        .iter()
        .find(|(s, _)| *s == FieldSection::Performance)
        .map(|(_, fs)| fs.clone())
        .unwrap_or_default();
    assert_eq!(
        fields_route(FieldSection::Performance, &perf_fields),
        "replay"
    );

    let changed = effective_overrides(&defaults, &overrides);
    let panels = changed_panel_overrides(&changed, false);
    let routes: Vec<&str> = panels.iter().map(|p| p.route).collect();
    assert!(routes.contains(&"hud"), "{routes:?}");
    assert!(routes.contains(&"frame-gen"), "{routes:?}");
    assert!(routes.contains(&"vkbasalt"), "{routes:?}");
    assert!(routes.contains(&"changed"), "{routes:?}");
    assert_eq!(panels.len(), 5, "{routes:?}");

    let steam_panels = changed_panel_overrides(&changed, true);
    assert_eq!(steam_panels.len(), 4);
}

#[test]
fn every_game_section_has_a_route() {
    for section in FieldSection::GAME {
        assert!(!section_route(section).is_empty(), "{section:?}");
    }
}
