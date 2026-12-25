use super::*;

#[test]
fn scope_deserializes_leniently_and_checks_surfaces() {
    let off: AmbientMediaScope = serde_json::from_str("\"off\"").unwrap();
    assert!(!off.allows_desktop() && !off.allows_big_picture());
    let bp: AmbientMediaScope = serde_json::from_str("\"big_picture_only\"").unwrap();
    assert!(!bp.allows_desktop() && bp.allows_big_picture());
    let dt: AmbientMediaScope = serde_json::from_str("\"desktop_only\"").unwrap();
    assert!(dt.allows_desktop() && !dt.allows_big_picture());
    let unknown: AmbientMediaScope = serde_json::from_str("\"vr_only\"").unwrap();
    assert_eq!(unknown, AmbientMediaScope::Both);
    assert_eq!(AmbientMediaScope::Both.step(1), AmbientMediaScope::Off);
    assert_eq!(AmbientMediaScope::Off.step(-1), AmbientMediaScope::Both);
}

#[test]
fn prefs_defaults_and_clamping() {
    let prefs: AmbientMediaPrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs, AmbientMediaPrefs::default());
    assert_eq!(prefs.scope, AmbientMediaScope::Both);
    assert!(prefs.store_trailer_fallback);
    assert_eq!(prefs.preview_delay(), Duration::from_millis(500));
    assert!((prefs.preview_gain() - 0.5).abs() < 1e-4);
    assert!((prefs.music_gain() - 0.4).abs() < 1e-4);

    let extreme: AmbientMediaPrefs = serde_json::from_str(
        r#"{"previewDelayMs":10,"previewVolume":999,"musicVolume":0,"globalMusic":"  "}"#,
    )
    .unwrap();
    assert_eq!(extreme.preview_delay(), Duration::from_millis(500));
    assert_eq!(extreme.preview_gain(), 1.0);
    assert_eq!(extreme.music_gain(), 0.0);
    assert_eq!(extreme.global_music_path(), None);

    // Legacy configs that persisted false before Big Screen streaming
    // trailers became default migrate once to true.
    let legacy: AmbientMediaPrefs =
        serde_json::from_str(r#"{"storeTrailerFallback":false}"#).unwrap();
    assert!(legacy.store_trailer_fallback);
    assert!(legacy.store_trailer_v2);

    // Once migrated, an explicit opt-out is preserved across reloads.
    let opted_out: AmbientMediaPrefs =
        serde_json::from_str(r#"{"storeTrailerFallback":false,"storeTrailerV2":true}"#).unwrap();
    assert!(!opted_out.store_trailer_fallback);
    assert!(opted_out.store_trailer_v2);
}

#[test]
fn extensions_match_case_insensitively() {
    assert!(is_video_extension("MP4"));
    assert!(is_video_extension("webm"));
    assert!(!is_video_extension("mp3"));
    assert!(is_audio_extension("FLAC"));
    assert!(is_audio_extension("aac"));
    assert!(!is_audio_extension("mkv"));
}

#[test]
fn screenscraper_prefs_default_auto_scrape_on_and_preserves_false() {
    let def = ScreenScraperPrefs::default();
    assert!(def.auto_scrape_new_roms);
    assert!(!def.enabled);
    let empty: ScreenScraperPrefs = serde_json::from_str("{}").unwrap();
    assert!(empty.auto_scrape_new_roms);
    let off: ScreenScraperPrefs = serde_json::from_str(r#"{"autoScrapeNewRoms":false}"#).unwrap();
    assert!(!off.auto_scrape_new_roms);
}
