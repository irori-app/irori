use super::*;

#[test]
fn volume_mode_glyphs_match_controller_family() {
    assert_eq!(
        volume_mode_glyph(VolumeChordMode::DPadVertical, ControllerKind::Xbox).as_ref(),
        "↑↓"
    );
    assert_eq!(
        volume_mode_glyph(VolumeChordMode::DPadHorizontal, ControllerKind::Xbox).as_ref(),
        "←→"
    );
    assert_eq!(
        volume_mode_glyph(VolumeChordMode::Shoulders, ControllerKind::Xbox).as_ref(),
        "LB / RB"
    );
    assert_eq!(
        volume_mode_glyph(VolumeChordMode::Shoulders, ControllerKind::PlayStation5).as_ref(),
        "L1 / R1"
    );
}

#[test]
fn game_mode_shortcut_keys_point_to_steam_or_quick_access() {
    assert_eq!(
        game_mode_shortcut_key(OverlayChordAction::Osk),
        "settings.controller_map.overview.steam_osk"
    );
    assert_eq!(
        game_mode_shortcut_key(OverlayChordAction::Screenshot),
        "settings.controller_map.overview.steam_screenshot"
    );
    assert_eq!(
        game_mode_shortcut_key(OverlayChordAction::Clip),
        "settings.controller_map.overview.quick_access"
    );
    assert_eq!(
        game_mode_shortcut_key(OverlayChordAction::Moment),
        "settings.controller_map.overview.quick_access"
    );
}

#[test]
fn overlay_trigger_respects_steam_game_mode_override() {
    let prefs = OverlayPrefs::default();
    assert_eq!(
        prefs.effective_toggle_trigger(false),
        OverlayToggleTrigger::Guide
    );
    assert_eq!(
        prefs.effective_toggle_trigger(true),
        OverlayToggleTrigger::SelectStart
    );
}
