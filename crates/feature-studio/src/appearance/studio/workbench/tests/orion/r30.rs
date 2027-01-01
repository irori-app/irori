//! Check the native layout and the actual hit targets, including after resize.
use super::*;

#[gpui_kit::test]
fn desktop_columns_and_zoom_leave_the_project_untouched(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let prefs = backend.settings.app().ui.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
    let design = p.design();
    for (w, h) in [
        (1280., 800.),
        (1440., 900.),
        (1920., 1080.),
        (2560., 1440.),
        (5120., 1440.),
    ] {
        p.v.simulate_resize(size(px(w), px(h)));
        p.v.run_until_parked();
        let left = p.v.debug_bounds("scene-option-4-2").unwrap();
        let canvas = p.v.debug_bounds("scene-drop-area").unwrap();
        let right = p.v.debug_bounds("scene-option-5-0").unwrap();
        let footer = p.v.debug_bounds("studio-try").unwrap();
        assert!(left.right() <= canvas.left() && canvas.right() <= right.left());
        assert!(
            canvas.bottom() <= footer.top() && footer.bottom() <= px(h),
            "{w}: {canvas:?}, {footer:?}"
        );
        assert!(canvas.size.width > px(480.));
    }
    click(p.v, "studio-zoom-in");
    assert_eq!(p.read(|ws| ws.zoom), 105);
    click(p.v, "studio-zoom-out");
    click(p.v, "studio-zoom-out");
    assert_eq!(p.read(|ws| ws.zoom), 95);
    click(p.v, "studio-zoom-reset");
    assert_eq!(p.read(|ws| ws.zoom), 100);
    assert_eq!(design, p.design());
    assert_eq!(prefs, backend.settings.app().ui);
}

#[gpui_kit::test]
fn timeline_can_dock_and_close_without_editing(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
    p.panel(Pane::Motion);
    p.choose("page", |a| matches!(a, Action::Event(Event::Page)));
    let design = p.design();
    let height = p.v.debug_bounds("scene-drop-area").unwrap().size.height;
    click(p.v, "studio-motion-timeline");
    let canvas = p.v.debug_bounds("scene-drop-area").unwrap();
    assert!(
        p.read(|ws| ws.motion_tool == MotionTool::Timeline),
        "failed to activate {:?}, viewport {:?}",
        p.v.debug_bounds("studio-motion-timeline"),
        p.read(|ws| ws.page_scroll.bounds())
    );
    assert!(
        p.read(|ws| ws
            .rows
            .iter()
            .flatten()
            .any(|b| matches!(&b.action,Action::Track(r) if r.target == "cover"))),
        "missing track for {:?}",
        p.read(|ws| (ws.selected.clone(), ws.event, ws.audition))
    );
    let lane = p.v.debug_bounds("scene-lane-cover").unwrap();
    assert!(lane.top() >= canvas.bottom() && lane.right() <= canvas.right() + px(1.));
    assert!(canvas.size.height < height);
    click(p.v, "studio-motion-timeline");
    assert!(p.v.debug_bounds("scene-lane-cover").is_none());
    assert_eq!(
        p.v.debug_bounds("scene-drop-area").unwrap().size.height,
        height
    );
    assert_eq!(design, p.design());
}

#[gpui_kit::test]
fn color_and_layout_tiles_follow_the_visible_grid(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    click(&mut v, "studio-looks");
    click(&mut v, "look-tile-0-0");
    let before = v.update(|_, cx| view.read(cx).session.current().clone());
    for (width, cursor) in [(1440., (0, 2)), (1440., (1, 0)), (800., (0, 0))] {
        v.simulate_resize(size(px(width), px(800.)));
        v.run_until_parked();
        v.update(|w, cx| {
            view.update(cx, |ed, cx| {
                assert!(ed.look_key("down", w, cx));
                assert_eq!(ed.studio.as_ref().unwrap().look.cursor, Some(cursor));
                assert_eq!(ed.session.current(), &before);
            })
        });
    }
}

#[gpui_kit::test]
fn compact_resize_leaves_the_page_tabs_above_the_canvas(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    click(&mut v, "scene-option-2-2");
    click(&mut v, "scene-option-0-1");
    v.update(|w, cx| {
        gpui_kit::component::Theme::global_mut(cx).font_size = px(18.);
        w.refresh();
    });
    v.simulate_resize(size(px(960.), px(600.)));
    v.run_until_parked();
    let page = v.update(|_, cx| {
        view.read(cx)
            .studio
            .as_ref()
            .unwrap()
            .work
            .page_scroll
            .bounds()
    });
    let tab = v.debug_bounds("studio-layout").unwrap();
    let canvas = v.debug_bounds("scene-drop-area").unwrap();
    let footer = v.debug_bounds("studio-try").unwrap();
    assert!(v.debug_bounds("scene-canvas").is_some());
    assert!(
        tab.top() >= page.top() - px(1.) && canvas.bottom() <= footer.top(),
        "tab {tab:?}, page {page:?}, stage {canvas:?}, footer {footer:?}"
    );
}

#[gpui_kit::test]
fn artwork_examples_show_both_formats_without_selecting_a_layout(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let before = v.update(|_, cx| view.read(cx).session.current().clone());
    let prompt = v.debug_bounds("studio-layout-prompt").unwrap();
    let preset = v.debug_bounds("scene-option-2-2").unwrap();
    assert!(prompt.bottom() <= preset.top());
    for (cover, banner) in [
        ("preview-tide-cover", "preview-tide-banner"),
        ("preview-summit-cover", "preview-summit-banner"),
        ("preview-dawn-cover", "preview-dawn-banner"),
    ] {
        let portrait = v.debug_bounds(cover).unwrap();
        let wide = v.debug_bounds(banner).unwrap();
        assert!(portrait.size.height > portrait.size.width && portrait.size.width > px(0.));
        assert!(wide.size.width > wide.size.height && wide.top() > preset.bottom());
        click(&mut v, cover);
        click(&mut v, banner);
        assert_eq!(
            before,
            v.update(|_, cx| view.read(cx).session.current().clone())
        );
    }
    click(&mut v, "scene-option-2-2");
    assert!(v.debug_bounds("scene-drop-area").is_some());
    assert!(v.debug_bounds("studio-layout-prompt").is_none());
}

#[gpui_kit::test]
fn studio_starts_with_a_desktop_preview_on_wide_windows(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    for (window_width, expected) in [(1920., 1920), (1440., 1440), (1280., 1280)] {
        v.simulate_resize(size(px(window_width), px(900.)));
        let width = v.update(|w, cx| {
            view.update(cx, |ed, cx| State::new(ed.session.current(), w, cx).width)
        });
        assert_eq!(width, expected);
    }
}

#[gpui_kit::test]
fn inspector_uses_the_cover_ratio_without_rounding_the_project(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    let design = p.design();
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
    assert!(p.read(|ws| ws.rows.iter().flatten().any(|b| b.label.contains("2:3"))));
    assert_eq!(design, p.design());
}

#[gpui_kit::test]
fn seeing_the_game_art_does_not_create_a_scene_or_select_a_style(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let before = v.update(|_, cx| view.read(cx).session.current().clone());
    click(&mut v, "studio-looks");
    assert!(v.debug_bounds("look-banner").is_some());
    assert!(v.debug_bounds("look-cover").is_some());
    v.update(|_, cx| {
        let editor = view.read(cx);
        assert!(editor.studio.as_ref().unwrap().look.active.is_none());
        assert_eq!(editor.session.current(), &before);
    });
    click(&mut v, "studio-layout");
    assert!(v.debug_bounds("studio-layout-prompt").is_some());
    assert_eq!(
        v.update(|_, cx| view.read(cx).session.current().clone()),
        before
    );
}

#[gpui_kit::test]
fn narrow_looks_uses_the_width_of_the_scrollable_preview(cx: &mut TestAppContext) {
    let (mut v, _view, _backend) = layout_player(cx);
    v.update(|w, cx| {
        gpui_kit::component::Theme::global_mut(cx).font_size = px(18.);
        w.refresh();
    });
    v.simulate_resize(size(px(960.), px(600.)));
    v.run_until_parked();
    click(&mut v, "studio-looks");
    let preview = v.debug_bounds("scene-drop-area").unwrap();
    let banner = v.debug_bounds("look-banner").unwrap();
    assert!(
        banner.size.width > preview.size.width * 0.9,
        "{banner:?}, {preview:?}"
    );
    assert!(banner.left() >= preview.left() && banner.right() <= preview.right());
}
