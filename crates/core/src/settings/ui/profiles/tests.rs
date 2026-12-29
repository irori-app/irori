use super::*;

#[test]
fn profile_restores_visuals_but_keeps_accessibility_and_private_settings() {
    let mut ui = UiPrefs::default();
    ui.pack_slots.primary_pack = Some("org.example".into());
    ui.pack_slots.glyph_pack = Some(PackSlotsPrefs::BUILTIN.into());
    ui.pack_layout.game_page = true;
    ui.density = Density::Compact;
    ui.library_background_picture = "/personal/photo.png".into();
    let preset = ThemeProfile::capture("Mesa".into(), &ui);
    assert_eq!(
        preset.referenced_packs().collect::<Vec<_>>(),
        ["org.example"]
    );
    assert!(!serde_json::to_string(&preset).unwrap().contains("personal"));
    ui.pack_slots.clear();
    ui.pack_layout.game_page = false;
    ui.density = Density::Spacious;
    ui.reduce_motion = true;
    ui.viewer_mode = true;
    ui.library_background_picture = "/another/file".into();
    preset.restore(&mut ui);
    assert!(ui.reduce_motion && ui.viewer_mode);
    assert_eq!(ui.library_background_picture, "/another/file");
    assert_eq!(ThemeProfile::capture("Mesa".into(), &ui), preset);
}

#[test]
fn profiles_survive_bad_siblings_and_legacy_settings_stay_compact() {
    let mut ui = UiPrefs::default();
    let mut json = serde_json::to_value(&ui).unwrap();
    assert!(json.get("themeProfiles").is_none());
    let p = ThemeProfile::capture("Portátil".into(), &ui);
    json["themeProfiles"] = serde_json::json!([false,{"name":"unknown"},p,p]);
    ui = serde_json::from_value(json).unwrap();
    assert_eq!(ui.theme_profiles, vec![p]);
    assert!(!ThemeProfile::valid_name(" \n"));
    assert!(!ThemeProfile::valid_name(&"á".repeat(41)));
}
