//! Compact navigation goes through the same controller, key and pointer routes as the editor.
use super::*;

#[gpui_kit::test]
fn compact_areas_restore_inspector_focus_and_scroll(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
    let design = p.design();
    p.v.simulate_resize(size(px(720.), px(480.)));
    p.v.run_until_parked();
    assert!(
        p.v.debug_bounds("scene-components").is_some(),
        "no compact switcher"
    );
    assert!(p.v.debug_bounds("scene-drop-area").is_none());
    let selected = p.read(|ws| ws.cursor);
    p.press(gamepad::NextTrigger);
    assert!(p.v.debug_bounds("scene-drop-area").is_some());
    p.press(gamepad::NextTrigger);
    assert!(p.v.debug_bounds("scene-drop-area").is_none());
    let rows = p.read(|ws| ws.rows.len());
    for _ in 6..rows {
        p.press(gamepad::Down);
    }
    let focus = p.read(|ws| ws.cursor);
    assert_eq!(focus.unwrap().0, rows - 1);
    let offset = p.read(|ws| ws.inspector_scroll.offset());
    assert!(offset.y < px(0.));
    p.press(gamepad::NextTrigger);
    assert_eq!(p.read(|ws| ws.cursor), selected);
    p.v.simulate_keystrokes("pagedown pagedown");
    p.v.run_until_parked();
    assert_eq!(p.read(|ws| ws.cursor), focus);
    assert_eq!(p.read(|ws| ws.inspector_scroll.offset()), offset);
    assert_eq!(p.read(|ws| ws.selected.clone()), "cover");
    p.v.simulate_resize(size(px(1280.), px(800.)));
    p.v.run_until_parked();
    assert!(p.v.debug_bounds("scene-components").is_none());
    assert!(p.v.debug_bounds("scene-drop-area").is_some());
    assert_eq!(p.read(|ws| ws.cursor), focus);
    assert_eq!(design, p.design());
    assert_eq!(before, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn compact_pointer_and_controller_share_the_visible_component(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    let original = p.design();
    p.v.simulate_resize(size(px(800.), px(600.)));
    p.v.run_until_parked();
    click(p.v, "scene-canvas");
    click(p.v, "scene-title");
    assert_eq!(p.read(|ws| ws.selected.clone()), "title");
    click(p.v, "scene-components");
    let (r, c) = p.read(|ws| ws.cursor.unwrap());
    assert!(p.read(|ws| ws.rows[r][c].active));
    p.press(gamepad::Right);
    p.press(gamepad::Confirm);
    let current = p.read(|ws| ws.selected.clone());
    assert_ne!(current, "title");
    assert!(p.v.debug_bounds("scene-drop-area").is_none());
    click(p.v, "scene-inspector-tab");
    assert_eq!(p.read(|ws| ws.selected.clone()), current);
    assert!(p.v.debug_bounds("scene-option-5-0").is_some());
    click(p.v, "scene-current-block");
    assert!(p.v.debug_bounds("scene-option-4-0").is_some());
    click(p.v, "scene-canvas");
    assert_eq!(p.read(|ws| ws.selected.clone()), current);
    assert!(p.v.debug_bounds("scene-drop-area").is_some());
    p.press(gamepad::PrevTrigger);
    let (r, c) = p.read(|ws| ws.cursor.unwrap());
    assert!(p.read(|ws| ws.rows[r][c].active));
    assert_eq!(original, p.design());
}

#[gpui_kit::test]
fn compact_pointer_stays_in_the_area_reached_by_arrows(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    let original = p.design();
    p.v.simulate_resize(size(px(800.), px(600.)));
    p.v.run_until_parked();
    click(p.v, "scene-canvas");
    p.press(gamepad::Up);
    p.press(gamepad::Down);
    click(p.v, "scene-option-4-2");
    assert!(
        p.v.debug_bounds("scene-option-4-2").is_some(),
        "pointer closed the tree"
    );
    assert_eq!(p.read(|ws| ws.selected.clone()), "cover");
    click(p.v, "scene-inspector-tab");
    click(p.v, "scene-option-5-0");
    assert!(p.read(|ws| ws.variant.as_deref() == Some("portable")));
    assert!(p.v.debug_bounds("scene-option-5-0").is_some());
    assert_eq!(original, p.design());
}

#[gpui_kit::test]
fn compact_scaled_controls_and_panned_canvas_survive_area_changes(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.panel(Pane::Preview);
    p.choose("actual", |a| matches!(a, Action::ActualSize));
    p.choose("right", |a| matches!(a, Action::Pan(1, 0)));
    let design = p.design();
    p.v.update(|w, cx| {
        gpui_kit::component::Theme::global_mut(cx).font_size = px(24.);
        w.refresh();
    });
    p.v.run_until_parked();
    assert_eq!(p.v.update(|w, _| w.rem_size()), px(24.));
    let cursor = p.read(|ws| ws.cursor);
    p.press(gamepad::PrevTrigger);
    let offset = p.read(|ws| ws.canvas_scroll.offset());
    assert!(offset.x < px(0.));
    for id in ["scene-components", "scene-canvas", "scene-inspector-tab"] {
        let tab = p.v.debug_bounds(id).unwrap();
        let footer = p.v.debug_bounds("share-cancel").unwrap();
        let frame = p.read(|ws| ws.page_scroll.bounds());
        assert!(
            tab.top() >= frame.top() - px(1.)
                && tab.bottom() <= footer.top()
                && tab.size.height >= px(48.),
            "{id} {tab:?} in {frame:?}"
        );
    }
    p.press(gamepad::NextTrigger);
    assert_eq!(p.read(|ws| ws.cursor), cursor);
    p.press(gamepad::PrevTrigger);
    assert_eq!(p.read(|ws| ws.canvas_scroll.offset()), offset);
    p.press(gamepad::Left);
    assert!(p.read(|ws| ws.canvas_scroll.offset().x) > offset.x);
    // A 32:9 viewport can fit two columns while the footer hides the whole canvas.
    p.v.simulate_resize(size(px(2560.), px(720.)));
    p.v.update(|w, cx| {
        gpui_kit::component::Theme::global_mut(cx).font_size = px(32.);
        w.refresh();
    });
    p.v.run_until_parked();
    let footer = p.v.debug_bounds("share-cancel").unwrap();
    let canvas = p.v.debug_bounds("scene-drop-area").unwrap();
    assert!(
        canvas.top() + px(96.) <= footer.top(),
        "preview below fold: {canvas:?} and {footer:?}"
    );
    assert!(p.v.debug_bounds("scene-canvas").is_some());
    p.press(gamepad::NextTrigger);
    assert_eq!(p.read(|ws| ws.cursor), cursor);
    p.press(gamepad::PrevTrigger);
    assert!(p.v.debug_bounds("scene-drop-area").unwrap().top() + px(96.) <= footer.top());
    assert_eq!(design, p.design());
}

#[gpui_kit::test]
fn compact_canvas_visible_at_large_text_on_short_windows(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    let design = p.design();
    for advanced in [false, true] {
        for (width, height, rem) in [
            (960., 600., 24.),
            (960., 600., 32.),
            (1280., 800., 32.),
            (2560., 720., 32.),
        ] {
            p.v.simulate_resize(size(px(width), px(height)));
            p.v.update(|w, cx| {
                gpui_kit::component::Theme::global_mut(cx).font_size = px(rem);
                w.refresh();
            });
            p.v.run_until_parked();
            p.v.update(|w, cx| {
                p.view.update(cx, |ed, cx| {
                    // Opening a project via pointer leaves no controller cursor.
                    ed.studio.as_mut().unwrap().work.cursor = None;
                    ed.invoke(Action::Mode(advanced), w, cx);
                })
            });
            p.v.run_until_parked();
            let frame = p.read(|ws| ws.page_scroll.bounds());
            let canvas = p.v.debug_bounds("scene-drop-area").unwrap();
            let footer = p.v.debug_bounds("share-cancel").unwrap();
            let visible = canvas.bottom().min(footer.top()).min(frame.bottom())
                - canvas.top().max(frame.top());
            assert!(
                visible >= px(rem * 2.),
                "advanced={advanced} {width}x{height} rem={rem} visible={visible:?}, canvas={canvas:?} frame={frame:?} footer={footer:?}"
            );
            assert_eq!(design, p.design());
        }
    }
}
