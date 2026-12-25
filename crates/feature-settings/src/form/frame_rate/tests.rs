use super::*;

#[test]
fn resolved_backend_matches_runtime_priority() {
    assert_eq!(
        resolve_backend("auto", true, true, false),
        ResolvedBackend::Gamescope
    );
    assert_eq!(
        resolve_backend("auto", false, true, false),
        ResolvedBackend::MangoHud
    );
    assert_eq!(
        resolve_backend("auto", false, false, false),
        ResolvedBackend::Dxvk
    );
    assert_eq!(
        resolve_backend("auto", false, false, true),
        ResolvedBackend::MangoHud
    );
    assert_eq!(
        resolve_backend("mangohud", true, false, false),
        ResolvedBackend::MangoHud
    );
    // DXVK chosen on native Linux falls back to MangoHud.
    assert_eq!(
        resolve_backend("dxvk", false, false, true),
        ResolvedBackend::MangoHud
    );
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
