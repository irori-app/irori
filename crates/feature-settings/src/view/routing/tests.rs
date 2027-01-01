use super::*;
use crate::ui_tests::open;
use gpui_kit::{TestAppContext, VisualTestContext};

#[gpui_kit::test]
fn keyboard_stays_on_visible_tabs_and_preserves_search(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, |w, cx| {
        SettingsView::new("controller/overview".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        view.update(cx, |v, cx| {
            for expected in ["in-game-remaps", "overview"] {
                v.step_subtab(1, w, cx);
                assert_eq!(v.controller_tab, expected);
            }
            v.set_section("controller/test", w, cx);
            v.step_subtab(-1, w, cx);
            assert_eq!(v.controller_tab, "test");
            // A performance deep link cannot select a hidden tab (Launch only on Windows).
            v.set_section("game-defaults/launch", w, cx);
            v.set_section("game-defaults/performance", w, cx);
            let tabs = crate::layout::supported_defaults_tabs();
            let expected = if tabs.iter().any(|t| t.id == "performance") {
                "performance"
            } else {
                "launch"
            };
            assert_eq!(v.defaults_tab, expected);
            v.step_subtab(-1, w, cx);
            let previous = if tabs.iter().any(|t| t.id == "gamescope") {
                "gamescope"
            } else {
                expected
            };
            assert_eq!(v.defaults_tab, previous);
            v.step_subtab(1, w, cx);
            assert_eq!(v.defaults_tab, expected);
            v.set_query("fps".into(), w, cx);
            v.step_subtab(1, w, cx);
            assert_eq!(v.query(), "fps");
            assert_eq!(v.defaults_tab, expected);
        })
    });
}
