use super::*;

#[test]
fn cap_source_respects_positive_dxvk_overrides_and_custom_hud() {
    let mut gs = GameSettings::default();
    gs.game_hud.mode = GameHudMode::InheritGlobal;
    assert!(follows_global_cap(&gs));
    gs.enable_dxvk_fps_limit = true;
    for raw in ["0", "", "unavailable"] {
        gs.dxvk_fps_cap = raw.to_owned();
        assert!(follows_global_cap(&gs));
    }
    gs.dxvk_fps_cap = " 90 ".into();
    assert!(!follows_global_cap(&gs));
    gs.enable_dxvk_fps_limit = false;
    assert!(follows_global_cap(&gs));
    gs.game_hud.mode = GameHudMode::Custom;
    assert!(!follows_global_cap(&gs));
    gs.game_hud.mode = GameHudMode::Disabled;
    assert!(!follows_global_cap(&gs));
}
