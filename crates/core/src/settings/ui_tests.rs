use serde_json::Value;

use super::UiPrefs;
use crate::settings::AppSettings;

#[test]
fn viewer_mode_defaults_off_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(!ui.viewer_mode, "viewerMode defaults to false");

    let custom = UiPrefs {
        viewer_mode: true,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(json["viewerMode"], Value::Bool(true));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert!(back.viewer_mode);

    let app: AppSettings = serde_json::from_str(r#"{"iroriUi":{"viewerMode":true}}"#).unwrap();
    assert!(app.ui.viewer_mode);
}

#[test]
fn shuffle_sounds_defaults_on_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(ui.shuffle_sounds, "shuffleSounds defaults to true");

    let muted = UiPrefs {
        shuffle_sounds: false,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&muted).unwrap();
    assert_eq!(json["shuffleSounds"], Value::Bool(false));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert!(!back.shuffle_sounds);
}

#[test]
fn highlight_changed_settings_defaults_off_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(
        !ui.highlight_changed_settings,
        "highlightChangedSettings defaults to false"
    );

    let on = UiPrefs {
        highlight_changed_settings: true,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&on).unwrap();
    assert_eq!(json["highlightChangedSettings"], Value::Bool(true));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert!(back.highlight_changed_settings);
}

#[test]
fn library_info_panel_solid_defaults_off_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(
        !ui.library_info_panel_solid,
        "libraryInfoPanelSolid defaults to false"
    );

    let solid = UiPrefs {
        library_info_panel_solid: true,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&solid).unwrap();
    assert_eq!(json["libraryInfoPanelSolid"], Value::Bool(true));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert!(back.library_info_panel_solid);

    let app: AppSettings =
        serde_json::from_str(r#"{"iroriUi":{"libraryInfoPanelSolid":true}}"#).unwrap();
    assert!(app.ui.library_info_panel_solid);
}

#[test]
fn big_picture_direct_appearance_prefs_round_trip() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(ui.big_picture_accent.is_empty());
    assert!(ui.big_picture_backdrop.is_empty());
    assert!(ui.big_picture_shelves.is_none());

    let custom = UiPrefs {
        big_picture_accent: "#ff8a3d".into(),
        big_picture_backdrop: "gradient".into(),
        big_picture_shelves: Some(vec!["continue_playing".into(), "installed".into()]),
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(json["bigPictureAccent"], Value::String("#ff8a3d".into()));
    assert_eq!(json["bigPictureBackdrop"], Value::String("gradient".into()));
    assert_eq!(
        json["bigPictureShelves"],
        serde_json::json!(["continue_playing", "installed"])
    );

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back.big_picture_accent, "#ff8a3d");
    assert_eq!(back.big_picture_backdrop, "gradient");
    assert_eq!(
        back.big_picture_shelves,
        Some(vec!["continue_playing".into(), "installed".into()])
    );
}

#[test]
fn hero_banner_logos_and_backdrop_blur_defaults_and_round_trip() {
    use super::LibraryBackgroundBlur;

    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.library_background_blur, LibraryBackgroundBlur::Standard);
    assert_eq!(ui.hero_banner_strength, 70);
    assert!(ui.show_hero_logos);

    let custom = UiPrefs {
        library_background_blur: LibraryBackgroundBlur::Sharp,
        hero_banner_strength: 100,
        show_hero_logos: false,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(json["libraryBackgroundBlur"], Value::String("sharp".into()));
    assert_eq!(json["heroBannerStrength"], serde_json::json!(100));
    assert_eq!(json["showHeroLogos"], Value::Bool(false));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back.library_background_blur, LibraryBackgroundBlur::Sharp);
    assert_eq!(back.hero_banner_strength, 100);
    assert!(!back.show_hero_logos);

    // Forward-compat: unknown blur preset falls back to Standard.
    let future: UiPrefs =
        serde_json::from_str(r#"{"libraryBackgroundBlur":"ultra_crisp"}"#).unwrap();
    assert_eq!(
        future.library_background_blur,
        LibraryBackgroundBlur::Standard
    );
}
