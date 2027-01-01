//! Directional edits and native pointer drops share a single history.
use super::*;
use gpui_kit::{Modifiers, MouseButton, Pixels, Point};

fn start(p: &mut Player<'_>) {
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
}

fn begin_drag(p: &mut Player<'_>, id: &'static str) -> Point<Pixels> {
    p.v.run_until_parked();
    let at = p.v.debug_bounds(id).expect(id).center();
    p.v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    let mut moved = at;
    moved.x -= px(7.);
    p.v.simulate_mouse_move(moved, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert!(p.v.update(|_, cx| cx.has_active_drag()), "drag {id}");
    at
}
fn release(p: &mut Player<'_>, at: Point<Pixels>) {
    p.v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    p.v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert!(!p.v.update(|_, cx| cx.has_active_drag()));
}
#[gpui_kit::test]
fn holding_confirm_cannot_reverse_a_move_or_reset_the_block(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    p.choose(
        "move after",
        |a| matches!(a,Action::Change(Edit::After(id)) if id=="actions"),
    );
    let moved = p.design();
    assert_ne!(before, moved);
    p.press(gamepad::Confirm);
    assert!(
        p.design() == moved,
        "repeating the last move changed the design"
    );
    let hint = p.read(|ws| {
        let (r, c) = ws.cursor.unwrap();
        let cmd = &ws.rows[r][c];
        assert!(cmd.error.is_some() && cmd.read_only());
        cmd.hint()
    });
    assert!(!hint.is_empty());
    p.press(gamepad::Alt);
    assert_eq!(p.design(), before);
    p.v.simulate_keystrokes("ctrl-y");
    assert_eq!(p.design(), moved);
    p.v.simulate_keystrokes("left enter enter");
    assert_eq!(p.design(), before);
}

#[gpui_kit::test]
fn dropping_group_inside_itself_keeps_selection_and_history(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    begin_drag(&mut p, "scene-option-4-1");
    let target = p.v.debug_bounds("scene-option-4-2").unwrap().center();
    release(&mut p, target);
    assert_eq!(p.design(), before);
    assert_eq!(p.read(|ws| ws.selected.clone()), "cover");
}

#[gpui_kit::test]
fn cancelled_resize_keeps_the_previous_selection_and_project(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let mut dest = begin_drag(&mut p, "scene-resize");
    dest.x -= px(36.);
    p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
    p.v.simulate_keystrokes("escape");
    assert!(p.v.update(|w, cx| w.has_active_dialog(cx)
        && p.view.read(cx).studio.as_ref().unwrap().focus.is_focused(w)));
    p.v.run_until_parked();
    assert!(
        !p.v.update(|_, cx| cx.has_active_drag()),
        "Escape must cancel the resize"
    );
    release(&mut p, dest);
    assert!(p.design() == before, "cancelled resize was applied");
    assert_eq!(p.read(|ws| ws.selected.clone()), "cover");
}
#[gpui_kit::test]
fn live_resize_previews_the_drop_and_uses_one_undo(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let original = p.v.debug_bounds("scene-cover").unwrap();
    let mut dest = begin_drag(&mut p, "scene-resize");
    for _ in 0..3 {
        dest.x -= px(15.);
        p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
        p.v.run_until_parked();
        assert!(p.design() == before);
    }
    let pending = p.v.debug_bounds("scene-cover").unwrap();
    assert!(
        pending.size.width < original.size.width,
        "preview stayed at {original:?}"
    );
    assert!(p.v.debug_bounds("scene-width-guide").is_some());
    release(&mut p, dest);
    let applied = p.design();
    assert!(applied != before);
    assert_eq!(p.v.debug_bounds("scene-cover").unwrap(), pending);
    assert!(p.v.debug_bounds("scene-width-guide").is_none());
    p.press(gamepad::Alt);
    assert!(p.design() == before);
    assert_eq!(p.v.debug_bounds("scene-cover").unwrap(), original);
    p.v.simulate_keystrokes("ctrl-y");
    assert!(p.design() == applied);
    assert_eq!(slots, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn pointer_reorder_uses_the_shown_destination_and_undo(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let initial = p.v.debug_bounds("scene-actions").unwrap();
    let dest = p.v.debug_bounds("scene-option-4-2").unwrap().center();
    begin_drag(&mut p, "scene-option-4-3");
    p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    let projected = p.v.debug_bounds("scene-actions").unwrap();
    assert!(
        projected.top() < initial.top(),
        "no preview of move before cover"
    );
    assert!(p.design() == before);
    release(&mut p, dest);
    assert_eq!(p.read(|ws| ws.selected.clone()), "actions");
    assert_eq!(p.v.debug_bounds("scene-actions").unwrap(), projected);
    p.press(gamepad::Alt);
    assert!(p.design() == before);
}

fn check_history(p: &mut Player<'_>, prior: Design) -> Design {
    let next = p.design();
    assert!(next != prior);
    p.press(gamepad::Alt);
    assert!(p.design() == prior);
    p.v.simulate_keystrokes("ctrl-y");
    assert!(p.design() == next);
    next
}

#[gpui_kit::test]
fn directional_region_resize_visibility_and_per_field_reset(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let initial = p.design();
    p.panel(Pane::Structure);
    p.read(|ws| {
        let cmd = ws
            .rows
            .iter()
            .flatten()
            .find(|b| matches!(b.action, Action::Change(Edit::Duplicate)))
            .unwrap();
        assert!(cmd.error.as_deref() == Some(&*t("addons.scene.move.unique")));
    });
    p.choose(
        "move to details",
        |a| matches!(a,Action::Change(Edit::Into(id)) if id=="details"),
    );
    let moved = check_history(&mut p, initial);
    assert_eq!(
        moved.scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .parent_of("cover")
            .unwrap()
            .id,
        "details"
    );
    p.pick("cover");
    p.panel(Pane::Design);
    p.choose("size", |a| matches!(a, Action::Change(Edit::Appearance{style,..}) if style.width_percent==Some(95)));
    let sized = check_history(&mut p, moved);
    p.choose(
        "hide",
        |a| matches!(a,Action::Change(Edit::Appearance{style,..}) if style.hidden==Some(true)),
    );
    let hidden = check_history(&mut p, sized.clone());
    p.choose("reset visibility",|a|matches!(a,Action::Change(Edit::Appearance{style,..}) if style.hidden.is_none() && style.width_percent==Some(95)));
    assert!(check_history(&mut p, hidden) == sized);
    p.pick("title");
    p.read(|ws|{
        let cmd=ws.rows.iter().flatten().find(|b|matches!(b.action,Action::Change(Edit::Appearance{style,..}) if style.hidden==Some(true))).unwrap();
        assert!(cmd.error.as_deref()==Some(&*t("addons.scene.move.required")));
    });
}

#[gpui_kit::test]
fn directional_groups_layer_and_duplicate_are_individually_reversible(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.start();
    p.pick("stack");
    p.choose("layer", |a| {
        matches!(a, Action::Change(Edit::Insert(Kind::Layer)))
    });
    let one = p.design();
    p.choose("duplicate layer", |a| {
        matches!(a, Action::Change(Edit::Duplicate))
    });
    let mut snapshot = check_history(&mut p, one);
    for container in [Kind::Column, Kind::Grid] {
        p.pick("row");
        p.choose(
            "wrap row",
            |a| matches!(a, Action::Change(Edit::Wrap(kind)) if *kind==container),
        );
        snapshot = check_history(&mut p, snapshot);
        assert_eq!(
            snapshot.scenes["desktop.game"]
                .composition
                .as_ref()
                .unwrap()
                .root
                .parent_of("row")
                .unwrap()
                .kind,
            container
        );
    }
}

#[gpui_kit::test]
fn leaving_the_canvas_or_pressing_back_clears_pending_width(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let bounds = p.v.debug_bounds("scene-cover").unwrap();
    for back in [true, false] {
        let mut dest = begin_drag(&mut p, "scene-resize");
        dest.x -= px(44.);
        p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
        p.v.run_until_parked();
        assert!(p.v.debug_bounds("scene-width-guide").is_some());
        if back {
            p.press(gamepad::Back);
            assert!(!p.v.update(|_, cx| cx.has_active_drag()));
        } else {
            dest.x = px(2.);
        }
        release(&mut p, dest);
        assert!(p.design() == before);
        assert_eq!(p.v.debug_bounds("scene-cover").unwrap(), bounds);
        assert!(p.v.debug_bounds("scene-width-guide").is_none());
    }
}

#[gpui_kit::test]
fn returning_to_the_original_grip_keeps_the_configured_width(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let origin = begin_drag(&mut p, "scene-resize");
    let mut dest = origin;
    dest.x -= px(44.);
    p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    release(&mut p, origin);
    assert!(
        p.design() == before,
        "returning to the original point changed the width"
    );
}

#[gpui_kit::test]
fn grid_controls_compose_without_losing_previous_constraints(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    p.panel(Pane::Structure);
    p.choose("grid", |a| {
        matches!(a, Action::Change(Edit::Wrap(Kind::Grid)))
    });
    p.pick("grid");
    p.panel(Pane::Design);
    let mut expected = Style::default();
    for (name, update) in [
        (
            "columns",
            (|s: &mut Style| s.columns = Some(3)) as fn(&mut Style),
        ),
        ("gap", |s| s.gap = Some(1.)),
        ("inset", |s| s.inset = Some(0.25)),
        ("minimum", |s| s.min_width = Some(2.)),
        ("maximum", |s| s.max_width = Some(23.)),
        ("proportion", |s| s.aspect = Some(1.25)),
        ("alignment", |s| s.align = Some(scenes::Anchor::Center)),
    ] {
        update(&mut expected);
        p.choose(
            name,
            |a| matches!(a,Action::Change(Edit::Appearance{style,..}) if *style==expected),
        );
        assert_eq!(
            p.design().scenes["desktop.game"]
                .composition
                .as_ref()
                .unwrap()
                .root
                .find("grid")
                .unwrap()
                .style,
            expected
        );
    }
    p.choose(
        "restore",
        |a| matches!(a,Action::Change(Edit::Appearance{style,..}) if *style==Style::default()),
    );
    p.press(gamepad::Alt);
    assert_eq!(
        p.design().scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("grid")
            .unwrap()
            .style,
        expected
    );
}

#[gpui_kit::test]
fn switching_modes_invalidates_a_pending_drop(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let mut dest = begin_drag(&mut p, "scene-resize");
    dest.x -= px(46.);
    p.v.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert!(p.v.debug_bounds("scene-width-guide").is_some());
    for mode in [false, true] {
        p.choose(
            "mode",
            |a| matches!(a,Action::Mode(advanced) if *advanced==mode),
        );
        assert!(p.v.debug_bounds("scene-width-guide").is_none());
    }
    release(&mut p, dest);
    assert!(p.design() == before);
}

#[gpui_kit::test]
fn group_alignment_is_one_controller_edit_and_selection_stays_local(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.start();
    p.pick("stack");
    p.choose("first", |a| {
        matches!(a, Action::Change(Edit::Insert(Kind::Layer)))
    });
    let first = p.read(|ws| ws.selected.clone());
    p.choose("second", |a| matches!(a, Action::Change(Edit::Duplicate)));
    let second = p.read(|ws| ws.selected.clone());
    assert_ne!(first, second);
    let prior = p.design();
    p.panel(Pane::Design);
    for id in [&first, &second] {
        p.pick(id);
        p.choose("mark", |a| matches!(a,Action::Mark(item) if item==id));
    }
    assert_eq!(p.design(), prior);
    p.choose("align end", |a| matches!(a, Action::Align(false, 100)));
    let next = check_history(&mut p, prior);
    let root = &next.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root;
    for id in [&first, &second] {
        assert_eq!(root.find(id).unwrap().style.x_percent, Some(100));
    }
    p.choose("clear", |a| matches!(a, Action::Unmark));
    assert!(!p.read(|ws| ws.marked.contains(&first)));
    assert_eq!(p.design(), next);
}

#[gpui_kit::test]
fn twenty_resizes_round_trip_in_order_without_recording_cancel(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    let slots = backend.settings.app().ui.pack_slots.clone();
    start(&mut p);
    let mut steps = vec![p.design()];
    for i in 0..20 {
        let mut at = begin_drag(&mut p, "scene-resize");
        at.x += px(if i % 4 < 2 { -22. } else { 22. });
        release(&mut p, at);
        let next = p.design();
        assert!(next != steps[i], "resize {i} was lost");
        steps.push(next);
    }
    let mut at = begin_drag(&mut p, "scene-resize");
    at.x -= px(35.);
    p.v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    p.v.simulate_keystrokes("escape");
    release(&mut p, at);
    assert!(p.design() == steps[20]);
    for i in (0..20).rev() {
        p.press(gamepad::Alt);
        assert!(p.design() == steps[i], "undo to {i}");
    }
    for (i, expected) in steps.iter().enumerate().skip(1) {
        p.v.simulate_keystrokes("ctrl-y");
        assert!(&p.design() == expected, "redo to {i}");
    }
    assert_eq!(slots, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn visual_canvas_drag_and_resize_without_advanced_mode(cx: &mut TestAppContext) {
    let (mut v, view, b) = layout_player(cx);
    let slots = b.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.pick("cover");
    assert!(!p.read(|ws| ws.advanced));
    let before = p.design();
    let mut dest = begin_drag(&mut p, "scene-resize");
    dest.x -= px(25.);
    release(&mut p, dest);
    assert_ne!(p.design(), before);
    p.press(gamepad::Alt);
    assert_eq!(p.design(), before);
    let target = p.v.debug_bounds("scene-cover").unwrap().center();
    begin_drag(&mut p, "scene-actions");
    release(&mut p, target);
    assert_ne!(p.design(), before);
    assert_eq!(p.read(|ws| ws.selected.clone()), "actions");
    p.press(gamepad::Alt);
    assert_eq!(p.design(), before);
    assert_eq!(b.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn vertical_grip_is_one_undo_and_cancel_is_free(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let profile = backend.settings.app().ui.clone();
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    let mut at = begin_drag(&mut p, "scene-height");
    at.y -= px(24.);
    release(&mut p, at);
    let changed = p.design();
    assert_ne!(changed, before);
    let a = &changed.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("cover")
        .unwrap()
        .style;
    assert!(a.height.is_some_and(|v| (1. ..=120.).contains(&v)));
    p.v.simulate_keystrokes("ctrl-z");
    assert_eq!(p.design(), before);
    let at = begin_drag(&mut p, "scene-height");
    release(&mut p, at);
    assert_eq!(p.design(), before);
    assert_eq!(profile, backend.settings.app().ui);
}

#[gpui_kit::test]
fn timeline_moves_a_real_clip_and_seeks_without_writing(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let prefs = backend.settings.app().ui.clone();
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    p.panel(Pane::Motion);
    p.choose("page", |a| matches!(a, Action::Event(Event::Page)));
    p.v.update(|w, cx| {
        cx.set_reduce_motion(false);
        p.view.update(cx, |ed, cx| {
            let mut r = Rule::preset(Event::Page, "cover", true);
            r.duration_ms = 200;
            ed.invoke(Action::Change(Edit::Transition(r)), w, cx);
        });
    });
    p.choose("timeline", |a| matches!(a, Action::Timeline));
    p.choose(
        "cover track",
        |a| matches!(a,Action::Track(r) if r.target=="cover"),
    );
    let before = p.design();
    let mut at = begin_drag(&mut p, "scene-lane-cover");
    at.x += px(28.);
    release(&mut p, at);
    let after = p.design();
    let shifted = after.scenes["desktop.game"]
        .motion
        .as_ref()
        .unwrap()
        .rule("cover", Event::Page)
        .unwrap();
    assert!(shifted.delay_ms > 0 && shifted.duration_ms == 200);
    p.v.simulate_keystrokes("ctrl-z");
    assert_eq!(p.design(), before);
    click(p.v, "scene-lane-cover");
    assert!(p.read(|ws| matches!(ws.play.get(), Play::Still(158..=162))));
    assert_eq!(p.design(), before);
    assert_eq!(prefs, backend.settings.app().ui);
}

#[gpui_kit::test]
fn stores_moves_between_sidebar_and_title_bar_and_undo_restores_it(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    v.simulate_resize(size(px(1600.), px(1000.)));
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            let surface = available(ed.session.current().draft.scope, cx)
                .into_iter()
                .find(|s| s.id == "desktop.navigation")
                .unwrap();
            ed.invoke(Action::Screen(surface), w, cx);
            ed.invoke(Action::Start(Preset::Compact), w, cx);
            ed.invoke(Action::Pick("links".into()), w, cx);
            ed.invoke(Action::Pane(Pane::Design), w, cx);
        })
    });
    let mut p = Player { v: &mut v, view };
    let initial = p.design();
    let move_stores = |p: &mut Player<'_>, top: bool| {
        let before = p.design();
        begin_drag(p, "studio-link-shell.nav.stores");
        let dest =
            p.v.debug_bounds(if top {
                "studio-sidebar-links"
            } else {
                "studio-title-right"
            })
            .unwrap()
            .center();
        assert!(before == p.design());
        release(p, dest);
    };
    move_stores(&mut p, false);
    let moved = p.design();
    let doc = moved.scenes["desktop.navigation"]
        .composition
        .as_ref()
        .unwrap();
    let links = doc.root.find("links").unwrap().style.title_links.unwrap();
    assert_eq!(links.iter().collect::<Vec<_>>(), [scenes::NavLink::Stores]);
    assert_eq!(
        links.zone(scenes::NavLink::Stores),
        Some(scenes::TitleZone::Right)
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("navigation.irori-draft");
    moved.save_new(&path).unwrap();
    let reopened = Design::load(&path, true).unwrap();
    assert_eq!(
        reopened.scenes["desktop.navigation"],
        moved.scenes["desktop.navigation"]
    );
    move_stores(&mut p, true);
    assert!(p.design() == initial);
    p.press(gamepad::Alt);
    assert!(p.design() == moved);
    p.press(gamepad::Alt);
    assert!(p.design() == initial);
    begin_drag(&mut p, "studio-rail-shell.nav.stores");
    let target = p.v.debug_bounds("preview-title-right").unwrap().center();
    release(&mut p, target);
    assert!(p.design() == moved);
}

#[gpui_kit::test]
fn title_zones_accept_search_and_reorder_icons_in_one_history(cx: &mut TestAppContext) {
    use scenes::{NavLink::*, TitleZone::*};
    let (mut v, view, _backend) = layout_player(cx);
    v.simulate_resize(size(px(1600.), px(1000.)));
    v.update(|w, cx| {
        view.update(cx, |ed, cx| {
            let surface = available(ed.session.current().draft.scope, cx)
                .into_iter()
                .find(|s| s.id == "desktop.navigation")
                .unwrap();
            ed.invoke(Action::Screen(surface), w, cx);
            ed.invoke(Action::Start(Preset::Compact), w, cx);
            ed.invoke(Action::Pick("links".into()), w, cx);
            ed.invoke(Action::Pane(Pane::Design), w, cx);
        })
    });
    let mut p = Player { v: &mut v, view };
    let links = |p: &mut Player<'_>| {
        p.design().scenes["desktop.navigation"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("links")
            .unwrap()
            .style
            .title_links
            .unwrap_or_default()
    };
    let drag = |p: &mut Player<'_>, from: &'static str, to: &'static str| {
        begin_drag(p, from);
        let dest = p.v.debug_bounds(to).expect(to).center();
        release(p, dest);
    };
    let search = "studio-link-shell.search.placeholder";
    drag(&mut p, search, "studio-title-left");
    assert_eq!(links(&mut p).zone(Search), Some(Left));
    drag(&mut p, "studio-link-shell.nav.stores", search);
    assert_eq!(
        links(&mut p).in_zone(Left).collect::<Vec<_>>(),
        [Stores, Search]
    );
    drag(&mut p, search, "studio-link-shell.nav.stores");
    assert_eq!(
        links(&mut p).in_zone(Left).collect::<Vec<_>>(),
        [Search, Stores]
    );
    drag(
        &mut p,
        "studio-rail-shell.search.placeholder",
        "preview-title-right",
    );
    assert_eq!(links(&mut p).zone(Search), Some(Right));
    drag(&mut p, search, "studio-title-links");
    assert_eq!(links(&mut p).zone(Search), Some(Center));
    p.press(gamepad::Alt);
    assert_eq!(links(&mut p).zone(Search), Some(Right));
    assert_eq!(links(&mut p).zone(Stores), Some(Left));
}
