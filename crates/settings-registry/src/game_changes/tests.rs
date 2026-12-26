use super::*;
use serde_json::json;

#[test]
fn empty_overrides_report_zero_sections_and_total() {
    let defaults = GameSettings::default();
    let overrides = GameSettingsOverrides::default();
    let idx = GameChangedIndex::compute(&defaults, &overrides);
    assert_eq!(idx.total_count(), 0);
    for s in GameSection::ALL {
        assert!(!idx.has_section(s), "unexpected changed section {s:?}");
    }
}

#[test]
fn maps_form_fields_gamescope_and_dedicated_panels_accurately() {
    let defaults = GameSettings::default();
    let mut overrides = GameSettingsOverrides::default();
    overrides.set("showFps", json!(true));
    overrides.set("launcherArgs", json!("--skip"));
    overrides.set("gamescope", json!({ "enableHdr": true }));
    overrides.set("iroriGameHud", json!({ "mode": "custom" }));
    overrides.set("iroriLsfg", json!({ "enabled": true }));
    overrides.set("iroriOptiscaler", json!({ "forceReflex": 2 }));
    overrides.set("iroriVkBasalt", json!({ "enabled": true }));
    overrides.set("iroriReplay", json!({ "enabled": true }));
    overrides.set(
        "iroriLaunchPrograms",
        json!([{ "path": "/bin/true", "args": "", "delaySeconds": 0 }]),
    );

    let idx = GameChangedIndex::compute(&defaults, &overrides);
    assert_eq!(
        idx.total_count(),
        effective_overrides(&defaults, &overrides).len()
    );
    assert!(idx.has_section(GameSection::Launch));
    assert!(idx.has_section(GameSection::DisplayPerformance));
    assert!(idx.has_subtab(GameSection::DisplayPerformance, "gamescope"));
    assert!(idx.has_section(GameSection::PerformanceHud));
    assert!(idx.has_section(GameSection::FrameGen));
    assert!(idx.has_section(GameSection::OptiScaler));
    assert!(idx.has_section(GameSection::ShadersHdr));
    assert!(idx.has_section(GameSection::Replay));
    // On-disk panels must never be flagged.
    assert!(!idx.has_section(GameSection::Mods));
    assert!(!idx.has_section(GameSection::HexPatches));
    assert!(!idx.has_section(GameSection::Artwork));
    assert!(!idx.has_section(GameSection::Changed));
}

#[test]
fn wine_and_display_gpu_overrides_map_to_expected_subtabs() {
    let defaults = GameSettings::default();
    let mut overrides = GameSettingsOverrides::default();
    overrides.set("enableEsync", json!(!defaults.enable_esync));
    overrides.set("enableDXVKFpsLimit", json!(true));

    let idx = GameChangedIndex::compute(&defaults, &overrides);
    assert_eq!(idx.total_count(), 2);
    assert!(idx.has_section(GameSection::Wine));
    assert!(idx.has_subtab(GameSection::Wine, "compatibility"));
    assert!(!idx.has_subtab(GameSection::Wine, "tools"));
    assert!(idx.has_section(GameSection::PerformanceHud));
    let pair =
        GameChangedIndex::from_override_keys(&["enableDXVKFpsLimit".into(), "DXVKFpsCap".into()]);
    assert_eq!(pair.total_count(), 1);
    assert!(pair.has_section(GameSection::PerformanceHud));
}

#[test]
fn upscaler_overrides_belong_to_display_gpu_game_section() {
    let mut overrides = GameSettingsOverrides::default();
    overrides.set("iroriFsr4Upgrade", json!(true));
    overrides.set("enableFSR", json!(true));
    let idx = GameChangedIndex::compute(&GameSettings::default(), &overrides);
    assert!(idx.has_section(GameSection::DisplayPerformance));
    assert!(idx.has_subtab(GameSection::DisplayPerformance, "display-gpu"));
    assert!(!idx.has_section(GameSection::Upscaling));
}
