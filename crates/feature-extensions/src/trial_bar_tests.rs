use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px,
    size,
};
use irori_packs::TrialCompareView;
use irori_ui::hooks::PackApplyCallbacks;

use super::*;
use crate::state::catalog_state::{TrialBarSnapshot, TrialBarState};

#[gpui_kit::test]
fn trial_bar_view_returns_none_when_idle_and_renders_when_active(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(160.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            let snap = TrialBarSnapshot::from_compare_view(
                "community.ember-dusk".into(),
                "Ember Dusk".into(),
                TrialCompareView::Trial,
            );
            cx.new(|_| TrialBarView::new(snap, PackApplyCallbacks::default()))
        })
        .expect("open trial bar test window")
    });

    cx.update_window(handle, |_, window, cx| {
        assert!(trial_bar_view(PackApplyCallbacks::default(), window, cx).is_none());
    })
    .expect("window alive");

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    for selector in [
        "addons-trial-bar",
        "trial-bar-compare",
        "trial-bar-keep",
        "trial-bar-discard",
    ] {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected {selector} to render"));
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    }
}

#[gpui_kit::test]
fn seed_peek_hides_compare_and_keep_buttons(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut state = TrialBarState::default();
    state.enter_seed_peek(
        "community.ember-dusk".into(),
        "Ember Dusk".into(),
        "1.0.0".into(),
    );

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(160.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| TrialBarView::from_state(state, PackApplyCallbacks::default()))
        })
        .expect("open seed peek bar test window")
    });

    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("addons-trial-bar").is_some());
    assert!(vcx.debug_bounds("trial-bar-discard").is_some());
    assert!(vcx.debug_bounds("trial-bar-compare").is_none());
    assert!(vcx.debug_bounds("trial-bar-keep").is_none());
}
