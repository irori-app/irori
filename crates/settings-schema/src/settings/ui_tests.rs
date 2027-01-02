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

#[test]
fn effective_store_priority_preserves_extension_runners() {
    let ext_a = irori_core::Runner::extension("community.alpha").unwrap();
    let ext_b = irori_core::Runner::extension("community.beta").unwrap();
    let mut ui = UiPrefs::default();
    ui.set_store_priority(vec![ext_a.clone(), irori_core::Runner::Gog, ext_b.clone()]);
    let effective = ui.effective_store_priority();
    assert_eq!(effective[0], ext_a);
    assert_eq!(effective[1], irori_core::Runner::Gog);
    assert_eq!(effective[2], ext_b);
    assert_eq!(ui.primary_store, Some(ext_a.clone()));
    for native in irori_core::Runner::ALL {
        assert!(effective.contains(&native));
    }

    // Legacy primary_store holding an extension runner is also preserved.
    let legacy = UiPrefs {
        primary_store: Some(ext_b.clone()),
        store_priority: vec![irori_core::Runner::Steam],
        ..UiPrefs::default()
    };
    let legacy_effective = legacy.effective_store_priority();
    assert_eq!(legacy_effective[0], ext_b);
    assert_eq!(legacy_effective[1], irori_core::Runner::Steam);
}

#[test]
fn pack_slots_prefs_camel_case_roundtrip_defaults_and_fallbacks() {
    use super::PackSlotsPrefs;

    // Missing `packSlots` in older configs deserializes to empty defaults.
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.pack_slots, PackSlotsPrefs::default());
    assert!(ui.pack_slots.is_empty());
    assert_eq!(ui.pack_slots.effective_desktop_pack(), None);
    assert_eq!(ui.pack_slots.effective_bigpicture_pack(), None);
    assert_eq!(ui.pack_slots.effective_icon_pack(), None);
    assert_eq!(ui.pack_slots.effective_glyph_pack(), None);
    assert_eq!(ui.pack_slots.effective_sound_pack(), None);

    // Explicit camelCase roundtrip across all 6 slots.
    let custom = PackSlotsPrefs {
        primary_pack: Some("community.ember-dusk".into()),
        desktop_pack: Some("community.nord-desk".into()),
        bigpicture_pack: Some("community.deck-glow".into()),
        icon_pack: Some("community.pixel-icons".into()),
        glyph_pack: Some("community.ps5-glyphs".into()),
        sound_pack: Some("community.deck-clicks".into()),
    };
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(
        json["primaryPack"],
        Value::String("community.ember-dusk".into())
    );
    assert_eq!(
        json["desktopPack"],
        Value::String("community.nord-desk".into())
    );
    assert_eq!(
        json["bigpicturePack"],
        Value::String("community.deck-glow".into())
    );
    assert_eq!(
        json["iconPack"],
        Value::String("community.pixel-icons".into())
    );
    assert_eq!(
        json["glyphPack"],
        Value::String("community.ps5-glyphs".into())
    );
    assert_eq!(
        json["soundPack"],
        Value::String("community.deck-clicks".into())
    );
    let back: PackSlotsPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back, custom);
    assert!(!back.is_empty());

    // Specific slot overrides `primary_pack`; missing/blank slot falls back to `primary_pack`.
    let primary_only = PackSlotsPrefs {
        primary_pack: Some("community.ember-dusk".into()),
        desktop_pack: Some("   ".into()),
        ..PackSlotsPrefs::default()
    };
    assert_eq!(
        primary_only.effective_desktop_pack(),
        Some("community.ember-dusk")
    );
    assert_eq!(
        primary_only.effective_bigpicture_pack(),
        Some("community.ember-dusk")
    );
    assert_eq!(
        primary_only.effective_icon_pack(),
        Some("community.ember-dusk")
    );
    assert_eq!(
        primary_only.effective_glyph_pack(),
        Some("community.ember-dusk")
    );
    assert_eq!(
        primary_only.effective_sound_pack(),
        Some("community.ember-dusk")
    );

    // Embedded in `AppSettings` alongside legacy `themeName` / `bigPictureTheme`.
    let app: AppSettings = serde_json::from_str(
        r##"{
            "iroriUi": {
                "themeName": "Catppuccin Mocha",
                "bigPictureTheme": "builtin:irori",
                "accentColor": "#ff6b2c",
                "fontFamily": "Inter",
                "packSlots": {
                    "primaryPack": "community.ember-dusk",
                    "desktopPack": "community.nord-desk"
                }
            }
        }"##,
    )
    .unwrap();
    assert_eq!(app.ui.theme_name, "Catppuccin Mocha");
    assert_eq!(app.ui.big_picture_theme, "builtin:irori");
    assert_eq!(app.ui.accent_color, "#ff6b2c");
    assert_eq!(app.ui.font_family, "Inter");
    assert_eq!(
        app.ui.pack_slots.effective_desktop_pack(),
        Some("community.nord-desk")
    );
    assert_eq!(
        app.ui.pack_slots.effective_bigpicture_pack(),
        Some("community.ember-dusk")
    );

    let mut cleared = app.ui.pack_slots.clone();
    cleared.clear();
    assert!(cleared.is_empty());
}

#[test]
fn show_game_page_compat_badges_defaults_by_os_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.show_game_page_compat_badges, cfg!(target_os = "linux"));

    let toggled = UiPrefs {
        show_game_page_compat_badges: !cfg!(target_os = "linux"),
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&toggled).unwrap();
    assert_eq!(
        json["showGamePageCompatBadges"],
        Value::Bool(!cfg!(target_os = "linux"))
    );
    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(
        back.show_game_page_compat_badges,
        !cfg!(target_os = "linux")
    );
}

#[test]
fn about_section_size_clamps_round_trips_and_falls_back_on_unknown() {
    use super::AboutSize;

    assert_eq!(AboutSize::Compact.clamp_rem(), Some(6.0));
    assert_eq!(AboutSize::Default.clamp_rem(), Some(10.0));
    assert_eq!(AboutSize::Tall.clamp_rem(), Some(16.0));
    assert_eq!(AboutSize::Full.clamp_rem(), None);

    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.about_section_size, AboutSize::Default);

    for (variant, raw) in [
        (AboutSize::Compact, "compact"),
        (AboutSize::Default, "default"),
        (AboutSize::Tall, "tall"),
        (AboutSize::Full, "full"),
    ] {
        let custom = UiPrefs {
            about_section_size: variant,
            ..UiPrefs::default()
        };
        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["aboutSectionSize"], Value::String(raw.into()));
        let back: UiPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(back.about_section_size, variant);
    }

    let future: UiPrefs = serde_json::from_str(r#"{"aboutSectionSize":"extra_tall_v9"}"#).unwrap();
    assert_eq!(future.about_section_size, AboutSize::Default);
}

#[test]
fn per_game_hidden_detail_rows_override_round_trips_and_preserves_empty_override() {
    use crate::settings::{
        DetailRow, GameSettings, GameSettingsOverrides, HIDDEN_DETAIL_ROWS_KEY, toggled_detail_rows,
    };

    let defaults = GameSettings::default();
    assert_eq!(defaults.hidden_detail_rows, None);

    let mut overrides = GameSettingsOverrides::default();
    assert_eq!(overrides.hidden_detail_rows(), None);

    // Explicit empty override `Some(vec![])` is distinct from `None` (inherit global).
    overrides.set_hidden_detail_rows(Some(Vec::new()));
    assert_eq!(overrides.hidden_detail_rows(), Some(Vec::new()));
    assert_eq!(
        overrides.apply(&defaults).hidden_detail_rows,
        Some(Vec::new())
    );
    let diff = GameSettingsOverrides::diff(&defaults, &overrides.apply(&defaults));
    assert!(diff.is_overridden(HIDDEN_DETAIL_ROWS_KEY));

    // Per-game hidden list hides requested rows while preserving unknown future ids.
    let rows = toggled_detail_rows(&["future_row_id".to_string()], DetailRow::Publisher, false);
    overrides.set_hidden_detail_rows(Some(rows.clone()));
    assert_eq!(overrides.hidden_detail_rows(), Some(rows.clone()));
    let applied = overrides.apply(&defaults);
    assert_eq!(applied.hidden_detail_rows, Some(rows));
    assert!(!DetailRow::Publisher.shown_in(applied.hidden_detail_rows.as_deref().unwrap()));

    // Resetting returns to `None` (inherit global defaults).
    overrides.set_hidden_detail_rows(None);
    assert_eq!(overrides.hidden_detail_rows(), None);
    assert_eq!(overrides.apply(&defaults).hidden_detail_rows, None);
}

#[test]
fn animated_artwork_defaults_off_round_trips_and_falls_back_on_unknown() {
    use super::AnimatedArtworkMode;

    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.animated_artwork, AnimatedArtworkMode::Off);
    assert!(!AnimatedArtworkMode::Off.animates(false));
    assert!(!AnimatedArtworkMode::Off.animates(true));
    assert!(!AnimatedArtworkMode::HoverOrSelection.animates(false));
    assert!(AnimatedArtworkMode::HoverOrSelection.animates(true));
    assert!(AnimatedArtworkMode::Always.animates(false));
    assert!(AnimatedArtworkMode::Always.animates(true));

    for (mode, expected) in [
        (AnimatedArtworkMode::Off, "off"),
        (AnimatedArtworkMode::HoverOrSelection, "hover_or_selection"),
        (AnimatedArtworkMode::Always, "always"),
    ] {
        let custom = UiPrefs {
            animated_artwork: mode,
            ..UiPrefs::default()
        };
        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["animatedArtwork"], Value::String(expected.into()));
        let back: UiPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(back.animated_artwork, mode);
    }

    let alias: AppSettings =
        serde_json::from_str(r#"{"iroriUi":{"animatedArtwork":"hover_or_focus"}}"#).unwrap();
    assert_eq!(
        alias.ui.animated_artwork,
        AnimatedArtworkMode::HoverOrSelection
    );

    let future: AppSettings =
        serde_json::from_str(r#"{"iroriUi":{"animatedArtwork":"future_mode"}}"#).unwrap();
    assert_eq!(future.ui.animated_artwork, AnimatedArtworkMode::Off);
}

#[test]
fn emulated_physical_media_defaults_off_and_round_trips() {
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert!(
        !ui.emulated_physical_media,
        "emulatedPhysicalMedia defaults to false"
    );

    let on = UiPrefs {
        emulated_physical_media: true,
        ..UiPrefs::default()
    };
    let json = serde_json::to_value(&on).unwrap();
    assert_eq!(json["emulatedPhysicalMedia"], Value::Bool(true));

    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert!(back.emulated_physical_media);

    let app: AppSettings =
        serde_json::from_str(r#"{"iroriUi":{"emulatedPhysicalMedia":true}}"#).unwrap();
    assert!(app.ui.emulated_physical_media);
}

#[test]
fn drawer_hidden_sections_defaults_none_round_trips_and_resolves_synced_vs_custom() {
    use crate::settings::{DetailRow, DrawerSection, toggled_drawer_sections};

    let mut ids: Vec<&str> = DrawerSection::ALL.iter().map(|s| s.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), DrawerSection::ALL.len());

    // Default is None (synced) and omitted from JSON.
    let ui: UiPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(ui.drawer_hidden_sections, None);
    let default_json = serde_json::to_value(&ui).unwrap();
    assert!(
        default_json.get("drawerHiddenSections").is_none(),
        "default None must be omitted from JSON"
    );

    // Synced mode inherits show_game_page_compat_badges and effective DetailRow hides.
    let synced_ui = UiPrefs {
        show_game_page_compat_badges: false,
        hidden_detail_rows: vec![
            DetailRow::HowLongToBeat.id().into(),
            DetailRow::Links.id().into(),
        ],
        drawer_hidden_sections: None,
        ..UiPrefs::default()
    };
    assert!(
        !synced_ui.drawer_section_shown(DrawerSection::CompatBadges, &synced_ui.hidden_detail_rows)
    );
    assert!(
        !synced_ui
            .drawer_section_shown(DrawerSection::HowLongToBeat, &synced_ui.hidden_detail_rows)
    );
    assert!(!synced_ui.drawer_section_shown(DrawerSection::Links, &synced_ui.hidden_detail_rows));
    assert!(synced_ui.drawer_section_shown(DrawerSection::Stats, &synced_ui.hidden_detail_rows));
    assert!(
        synced_ui.drawer_section_shown(DrawerSection::Achievements, &synced_ui.hidden_detail_rows)
    );
    // Per-game empty override shows HLTB in synced drawer even when global hides it.
    assert!(synced_ui.drawer_section_shown(DrawerSection::HowLongToBeat, &[]));

    // Snapshotting synced state preserves OS compat default and existing Game Page hides.
    let snap = DrawerSection::snapshot_hidden(&synced_ui, &synced_ui.hidden_detail_rows);
    assert!(snap.contains(&"compat_badges".to_string()));
    assert!(snap.contains(&"hltb".to_string()));
    assert!(snap.contains(&"links".to_string()));
    assert!(!snap.contains(&"screenshots".to_string()));

    // Unknown future ids survive toggling untouched.
    let mut custom = vec!["future_drawer_widget_v9".to_string()];
    custom = toggled_drawer_sections(&custom, DrawerSection::Screenshots, false);
    assert!(!DrawerSection::Screenshots.shown_in(&custom));
    assert!(custom.contains(&"future_drawer_widget_v9".to_string()));
    custom = toggled_drawer_sections(&custom, DrawerSection::Screenshots, true);
    assert_eq!(custom, vec!["future_drawer_widget_v9".to_string()]);

    // Explicit empty custom override `Some(vec![])` keeps everything visible in Drawer
    // even when Game Page hides HLTB and compat badges, and round-trips distinctly from None.
    let custom_all_on = UiPrefs {
        show_game_page_compat_badges: false,
        hidden_detail_rows: vec!["hltb".into()],
        drawer_hidden_sections: Some(Vec::new()),
        ..UiPrefs::default()
    };
    assert!(custom_all_on.drawer_section_shown(
        DrawerSection::HowLongToBeat,
        &custom_all_on.hidden_detail_rows
    ));
    assert!(custom_all_on.drawer_section_shown(
        DrawerSection::CompatBadges,
        &custom_all_on.hidden_detail_rows
    ));
    let json = serde_json::to_value(&custom_all_on).unwrap();
    assert_eq!(json["drawerHiddenSections"], serde_json::json!([]));
    let back: UiPrefs = serde_json::from_value(json).unwrap();
    assert_eq!(back.drawer_hidden_sections, Some(Vec::new()));
}
