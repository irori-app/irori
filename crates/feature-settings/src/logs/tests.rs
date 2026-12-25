use gpui_kit::px;

use super::*;

#[test]
fn rail_collapses_on_steam_deck_and_expands_on_desktop_widescreen() {
    let rem = px(18.);
    // Steam Deck 1280x800 (with and without 40px CSD shadow): usable panel < 58 rem.
    assert!(!should_show_sources_rail(px(1240.), rem));
    assert!(!should_show_sources_rail(px(1280.), rem));
    // Standard 1440x900, 16:9 1920x1080, and 21:9 2560x1080: usable panel >= 58 rem.
    assert!(should_show_sources_rail(px(1400.), rem));
    assert!(should_show_sources_rail(px(1880.), rem));
    assert!(should_show_sources_rail(px(2520.), rem));
}
