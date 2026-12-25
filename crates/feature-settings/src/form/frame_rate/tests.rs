use super::*;

#[test]
fn resolved_backend_matches_runtime_priority() {
    for (choice, gamescope, installed, native, expected) in [
        ("auto", true, true, false, Some(Limiter::Dxvk)),
        ("auto", true, true, true, Some(Limiter::Gamescope)),
        ("auto", false, true, false, Some(Limiter::MangoHud)),
        ("auto", false, false, false, Some(Limiter::Dxvk)),
        ("auto", false, false, true, None),
        ("mangohud", true, true, false, Some(Limiter::Dxvk)),
        ("dxvk", false, true, true, Some(Limiter::MangoHud)),
    ] {
        assert_eq!(
            resolve_backend(choice, gamescope, installed, native),
            expected
        );
    }
}

#[test]
fn suggest_vrr_unless_known_unsupported() {
    assert!(recommend_vrr(Some(true)));
    assert!(recommend_vrr(None));
    assert!(!recommend_vrr(Some(false)));
}
#[test]
fn caps_fit_and_keep_selection_without_duplicate_vrr() {
    assert_eq!(visible_caps(Some(90), Some(171), 21.), [60, 90]);
    assert_eq!(visible_caps(Some(171), Some(171), 36.), FPS_CHIPS);
    assert_eq!(visible_caps(Some(87), None, 18.), [60, 87, 120]);
    assert_eq!(visible_caps(None, Some(120), 18.), [60]);
}
#[test]
fn vrr_fps_cap_scales_headroom_with_refresh_rate() {
    assert_eq!(vrr_fps_cap(60), 57);
    assert_eq!(vrr_fps_cap(120), 116);
    assert_eq!(vrr_fps_cap(144), 138);
    assert_eq!(vrr_fps_cap(165), 157);
    assert_eq!(vrr_fps_cap(180), 171);
    assert_eq!(vrr_fps_cap(240), 224);
    assert_eq!(vrr_fps_cap(360), 324);
}
