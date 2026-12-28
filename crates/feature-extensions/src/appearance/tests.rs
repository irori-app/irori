use super::*;
use crate::catalog::{CatalogBrowserView, tests::ensure_catalog_test_paths};
use gpui_kit::{
    Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    component::Root, px, size,
};

fn click(v: &mut VisualTestContext, selector: &'static str) {
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let pos = v
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
        .center();
    v.simulate_click(pos, Modifiers::default());
    v.run_until_parked();
}

fn settle(v: &mut VisualTestContext, view: &Entity<Sheet>) {
    for _ in 0..500 {
        v.run_until_parked();
        if !v.update(|_, cx| view.read(cx).busy) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("share operation timed out");
}

#[gpui_kit::test]
fn review_is_isolated_and_edit_invalidates_the_previous_archive(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| CatalogBrowserView::default());
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        let view = open(d, Some(tv), false, w, cx);
        view.read(cx)
            .name
            .clone()
            .update(cx, |v, cx| v.set_value("Lagoon", w, cx));
        view
    });
    click(&mut v, "share-screen");
    assert_eq!(
        v.update(|_, cx| view.read(cx).session.current().draft.scope),
        Scope::BigScreen
    );
    click(&mut v, "share-glyph");
    click(&mut v, "share-rights");
    assert!(v.update(|_, cx| view.read(cx).rights));
    click(&mut v, "share-edit");
    assert!(!v.update(|_, cx| view.read(cx).rights));
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let sheet = view.read(cx);
        let r = sheet.ready.as_ref().unwrap();
        assert_eq!(r.file.manifest().name, "Lagoon");
        assert!(r.file.manifest().desktop.is_none());
        assert!(!r.passed);
    });
    click(&mut v, "share-check");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).ready.as_ref().unwrap().passed));
    click(&mut v, "share-edit");
    assert!(v.update(|_, cx| view.read(cx).ready.is_none()));
    click(&mut v, "share-cancel");
    assert!(!v.update(|w, cx| w.has_active_dialog(cx)));
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn studio_history_and_first_release_are_isolated(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(false);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| CatalogBrowserView::default());
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        open(d, Some(tv), true, w, cx)
    });
    // Sample the target only after the dialog reaches its resting position.
    // SlideDown uses a real-time animation alongside the test executor.
    v.run_until_parked();
    v.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });
    let entrance = *gpui_kit::component::dialog::ANIMATION_DURATION;
    v.executor().advance_clock(entrance);
    std::thread::sleep(entrance);
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    assert_eq!(original.draft.name, "Aurora");
    click(&mut v, "studio-desktop");
    v.simulate_keystrokes("down down down right");
    let after = current(&mut v);
    assert_ne!(after, original);
    v.simulate_keystrokes("ctrl-z");
    assert_eq!(current(&mut v), original);
    click(&mut v, "studio-redo");
    assert_eq!(current(&mut v), after);
    v.simulate_keystrokes("backspace");
    assert_eq!(current(&mut v), original);
    v.simulate_keystrokes("pagedown right");
    assert_ne!(
        current(&mut v).draft.desktop.font,
        original.draft.desktop.font
    );
    click(&mut v, "studio-options");
    v.simulate_keystrokes("right down right");
    assert!(current(&mut v).allow_remix);
    assert_eq!(current(&mut v).controls.len(), 1);
    click(&mut v, "studio-start");
    click(&mut v, "studio-current");
    click(&mut v, "studio-no");
    assert!(current(&mut v).allow_remix);
    click(&mut v, "studio-compare");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).studio.as_ref().unwrap().images.is_some()));
    click(&mut v, "share-review");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).ready.is_some()));
    click(&mut v, "share-check");
    settle(&mut v, &view);
    click(&mut v, "studio-release");
    v.update(|w, cx| view.update(cx, |ed, cx| ed.fill_release(w, cx)));
    click(&mut v, "release-review");
    settle(&mut v, &view);
    assert!(v.update(|_, cx| view.read(cx).packet_matches()));
    click(&mut v, "release-back");
    click(&mut v, "release-back");
    click(&mut v, "share-edit");
    click(&mut v, "share-cancel");
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn studio_layout_drag_keyboard_and_pad_share_a_draft(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let b = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    let slots = b.settings.app().ui.pack_slots.clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(b.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |w, cx| {
            let view = cx.new(|_| CatalogBrowserView::default());
            cx.new(|cx| Root::new(view, w, cx))
        })
        .unwrap()
    });
    let mut v = VisualTestContext::from_window(handle, cx);
    let view = v.update(|w, cx| {
        let d = desktop(cx);
        let tv = Screen::new(d.seed.clone());
        open(d, Some(tv), true, w, cx)
    });
    click(&mut v, "studio-template");
    settle(&mut v, &view);
    let current =
        |v: &mut VisualTestContext| v.update(|_, cx| view.read(cx).session.current().clone());
    let original = current(&mut v);
    assert_eq!(original.draft.name, "Aurora");
    use gpui_kit::MouseButton;
    use irori_packs::regions::{Block, Shelf};
    use irori_ui::gamepad;
    click(&mut v, "studio-layout");
    click(&mut v, "arrange-cinema");
    let before = current(&mut v);
    let first =
        |v: &mut VisualTestContext| current(v).draft.desktop.game_page.unwrap().regions[0].block;
    assert_eq!(first(&mut v), Block::Media);
    let from = v.debug_bounds("arrange-row-0").unwrap().center();
    let to = v.debug_bounds("arrange-row-1").unwrap().center();
    let m = Modifiers::default();
    v.simulate_mouse_down(from, MouseButton::Left, m);
    v.simulate_mouse_move(
        from + gpui_kit::point(px(0.), px(12.)),
        Some(MouseButton::Left),
        m,
    );
    v.run_until_parked();
    v.simulate_mouse_move(to, Some(MouseButton::Left), m);
    v.simulate_mouse_up(to, MouseButton::Left, m);
    v.run_until_parked();
    let dragged = current(&mut v);
    assert_eq!(first(&mut v), Block::Information);
    click(&mut v, "studio-undo");
    assert_eq!(before, current(&mut v));
    click(&mut v, "arrange-cinema");
    v.simulate_keystrokes("right");
    assert_eq!(current(&mut v), dragged);
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Left), cx));
    v.run_until_parked();
    assert_eq!(current(&mut v), before);
    click(&mut v, "arrange-home");
    click(&mut v, "arrange-compact");
    v.update(|w, cx| w.dispatch_action(Box::new(gamepad::Right), cx));
    v.run_until_parked();
    assert_eq!(
        current(&mut v).draft.screen.home.unwrap().rows[1].shelf,
        Shelf::Installed
    );
    v.simulate_keystrokes("space");
    assert!(!current(&mut v).draft.screen.home.unwrap().rows[1].hidden);
    v.simulate_keystrokes("up space");
    assert!(current(&mut v).draft.screen.home.unwrap().rows[0].hidden);
    click(&mut v, "share-review");
    settle(&mut v, &view);
    v.update(|_, cx| {
        let ready = view.read(cx).ready.as_ref().unwrap();
        let m = ready.file.manifest();
        assert!(m.bigpicture.as_ref().unwrap().extra.contains_key("home"));
        assert!(m.desktop.as_ref().unwrap().extra.contains_key("game_page"));
    });
    click(&mut v, "share-edit");
    click(&mut v, "share-cancel");
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}
