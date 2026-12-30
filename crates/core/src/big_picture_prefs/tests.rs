use super::*;

#[test]
fn reads_leniently_and_keeps_the_volume_in_range() {
    let prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs, BigPicturePrefs::default());
    let prefs: BigPicturePrefs =
        serde_json::from_str(r#"{"sounds":"classic","soundVolume":400}"#).unwrap();
    assert_eq!(prefs.sounds, NavSounds::Classic);
    assert_eq!(prefs.sound_gain(), 1.0);
    let prefs: BigPicturePrefs = serde_json::from_str(r#"{"sounds":"chiptune"}"#).unwrap();
    assert_eq!(prefs.sounds, NavSounds::Off);
    assert_eq!(serde_json::to_value(NavSounds::Soft).unwrap(), "soft");
    assert_eq!(prefs.idle_after(), None, "off unless chosen");
    let prefs: BigPicturePrefs =
        serde_json::from_str(r#"{"idleMinutes":5,"idleScreen":"dim"}"#).unwrap();
    assert_eq!(
        prefs.idle_after(),
        Some(std::time::Duration::from_secs(300))
    );
    assert_eq!(prefs.idle_screen, IdleScreen::Dim);
    let prefs: BigPicturePrefs = serde_json::from_str(r#"{"idleScreen":"aquarium"}"#).unwrap();
    assert_eq!(prefs.idle_screen, IdleScreen::Slideshow);
    assert!(prefs.mute_background_game);
    assert_eq!(prefs.background_fps_cap, 10);
    assert!(prefs.pause_playtime_when_minimized);

    let custom: BigPicturePrefs = serde_json::from_str(
        r#"{"muteBackgroundGame":false,"backgroundFpsCap":15,"pausePlaytimeWhenMinimized":false,"startupIntro":"chime_only","preferredDisplay":"DP-1","pauseGameOnSleep":true}"#,
    )
    .unwrap();
    assert!(!custom.mute_background_game);
    assert_eq!(custom.background_fps_cap, 15);
    assert!(!custom.pause_playtime_when_minimized);
    assert_eq!(custom.startup_intro, StartupIntroMode::ChimeOnly);
    assert_eq!(custom.preferred_display.as_deref(), Some("DP-1"));
    assert!(custom.pause_game_on_sleep);

    let fallback: BigPicturePrefs =
        serde_json::from_str(r#"{"startupIntro":"future_mode"}"#).unwrap();
    assert_eq!(fallback.startup_intro, StartupIntroMode::VoiceAndChime);
    assert_eq!(
        serde_json::to_value(StartupIntroMode::VisualOnly).unwrap(),
        "visual_only"
    );
    assert_eq!(serde_json::to_value(StartupIntroMode::Off).unwrap(), "off");
}

#[test]
fn the_launch_splash_is_centred_unless_chosen() {
    let prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs.launch_splash, LaunchSplashLayout::Centred);
    for (raw, layout) in [
        ("cinema", LaunchSplashLayout::Cinema),
        ("off", LaunchSplashLayout::Off),
        ("centred", LaunchSplashLayout::Centred),
        ("hologram", LaunchSplashLayout::Centred),
    ] {
        let json = format!(r#"{{"launchSplash":"{raw}"}}"#);
        let prefs: BigPicturePrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(prefs.launch_splash, layout, "{raw}");
    }
    assert_eq!(
        serde_json::to_value(LaunchSplashLayout::Cinema).unwrap(),
        "cinema"
    );
}

#[test]
fn recent_searches_dedup_and_cap_at_five() {
    let mut prefs = BigPicturePrefs::default();
    assert!(!prefs.record_recent_search(""));
    assert!(!prefs.record_recent_search("a"));
    for q in ["hades", "zelda", "metroid", "mario", "chrono", "sonic"] {
        assert!(prefs.record_recent_search(q));
    }
    assert_eq!(
        prefs.recent_searches,
        vec!["sonic", "chrono", "mario", "metroid", "zelda"]
    );
    // Case-insensitive dedup moves an existing term to the front.
    assert!(prefs.record_recent_search("Mario"));
    assert_eq!(
        prefs.recent_searches,
        vec!["Mario", "sonic", "chrono", "metroid", "zelda"]
    );
    assert!(!prefs.record_recent_search("Mario"));

    let parsed: BigPicturePrefs = serde_json::from_str(
        r#"{"coverShape":"auto","recentSearches":["elden"],"autoAccent":true,"expandFocusedCover":true,"customSoundPack":"/tmp/pack","packAmbientEnabled":false}"#,
    )
    .unwrap();
    assert_eq!(parsed.cover_shape.as_deref(), Some("auto"));
    assert_eq!(parsed.recent_searches, vec!["elden"]);
    assert!(parsed.auto_accent);
    assert!(parsed.expand_focused_cover);
    assert_eq!(parsed.custom_sound_pack.as_deref(), Some("/tmp/pack"));
    assert!(!parsed.pack_ambient_enabled);

    let default_prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
    assert!(default_prefs.pack_ambient_enabled);
    let val = serde_json::to_value(&parsed).unwrap();
    assert_eq!(
        val.get("packAmbientEnabled"),
        Some(&serde_json::json!(false))
    );
}

#[test]
fn backdrop_choices_round_trip_and_default_to_none() {
    let default_prefs: BigPicturePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(default_prefs.backdrop_blur, None);
    assert_eq!(default_prefs.backdrop_opacity, None);
    assert_eq!(default_prefs.backdrop_fit, None);
    let default_val = serde_json::to_value(&default_prefs).unwrap();
    assert_eq!(
        default_val.get("backdropBlur"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(
        default_val.get("backdropOpacity"),
        Some(&serde_json::Value::Null)
    );

    let custom: BigPicturePrefs = serde_json::from_str(
        r#"{"backdropBlur":"soft","backdropOpacity":65,"backdropFit":"whole"}"#,
    )
    .unwrap();
    assert_eq!(custom.backdrop_fit.as_deref(), Some("whole"));
    assert_eq!(custom.backdrop_blur.as_deref(), Some("soft"));
    assert_eq!(custom.backdrop_opacity, Some(65));
    let rt: BigPicturePrefs =
        serde_json::from_value(serde_json::to_value(&custom).unwrap()).unwrap();
    assert_eq!(rt, custom);

    let unknown: BigPicturePrefs =
        serde_json::from_str(r#"{"backdropBlur":"future_blur","backdropOpacity":255}"#).unwrap();
    assert_eq!(unknown.backdrop_blur.as_deref(), Some("future_blur"));
    assert_eq!(unknown.backdrop_opacity, Some(255));
}
