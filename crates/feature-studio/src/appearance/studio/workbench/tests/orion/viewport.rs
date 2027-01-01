//! Use public Studio controls and the native layout to inspect breakpoints.
use super::*;

fn enter_preview(p: &mut Player<'_>) {
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.panel(Pane::Preview);
}

#[gpui_kit::test]
fn single_pixel_steps_keep_the_prepared_scene(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    let generation = p.read(|ws| ws.revision);
    p.choose("one pixel", |a| matches!(a, Action::AdjustWidth(1279)));
    assert_eq!(p.read(|ws| ws.revision), generation);
    p.choose("one pixel back", |a| matches!(a, Action::AdjustWidth(1280)));
    assert_eq!(p.read(|ws| ws.revision), generation);
}

#[gpui_kit::test]
fn no_media_keeps_installation_and_achievements(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    p.choose("no media", |a| matches!(a, Action::Sample(Sample::Missing)));
    let facts = p.read(Workspace::facts);
    assert!(facts.installed && facts.achievements && facts.provider && !facts.media);
    assert!(p.v.debug_bounds("scene-achievements").is_some());
    assert!(p.v.debug_bounds("scene-media").is_none());
}

fn size_of(p: &mut Player<'_>) -> (u16, u16) {
    p.v.update(|_, cx| {
        let s = p.view.read(cx).studio.as_ref().unwrap();
        s.work.sample_size(s.width, 16.)
    })
}
fn enter_width(p: &mut Player<'_>, value: &str) {
    p.choose("type width", |a| matches!(a, Action::ExactWidth));
    p.v.simulate_input(value);
    p.v.simulate_keystrokes("enter");
    p.v.run_until_parked();
    assert!(
        p.read(|ws| ws.form.is_none() && ws.problem.is_none()),
        "width {value}"
    );
}

#[gpui_kit::test]
fn typing_exact_width_crosses_the_native_breakpoint_with_one_pixel(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    let saved = p.design();
    let generation = p.read(|ws| ws.revision);
    enter_width(&mut p, "1199");
    for n in [1199, 1200, 1201] {
        if n > 1199 {
            p.choose("pixel", |a| matches!(a,Action::AdjustWidth(x) if *x==n));
        }
        assert_eq!(size_of(&mut p).0, n);
        let rail = p.v.debug_bounds("scene-rail").unwrap();
        let details = p.v.debug_bounds("scene-details").unwrap();
        assert_eq!(
            rail.bottom() <= details.top(),
            n < 1200,
            "{n}: {rail:?} {details:?}"
        );
        assert_eq!(rail.right() <= details.left(), n >= 1200);
    }
    assert_eq!(p.read(|ws| ws.revision), generation);
    p.choose("ultrawide", |a| matches!(a, Action::Width(2560)));
    enter_width(&mut p, "1280");
    assert_eq!(size_of(&mut p), (1280, 360));
    p.choose("desktop", |a| matches!(a, Action::Width(1280)));
    assert_eq!(size_of(&mut p), (1280, 800));
    assert_eq!(p.design(), saved);
    assert_eq!(slots, backend.settings.app().ui.pack_slots);
    p.press(gamepad::Alt);
    assert!(!p.design().scenes.contains_key("desktop.game"));
}

#[gpui_kit::test]
fn invalid_width_stays_editable_and_back_restores_the_inspector(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    p.choose("type width", |a| matches!(a, Action::ExactWidth));
    let cursor = p.read(|ws| ws.cursor);
    for invalid in ["319", "5121", "1.5", "NaN", "1000000000000000"] {
        p.type_value(invalid);
        p.press(gamepad::Confirm);
        assert!(p.read(|ws| ws.form.is_some() && ws.problem == Some(width::range_hint())));
        assert_eq!(size_of(&mut p), (1280, 800));
    }
    p.press(gamepad::Back);
    assert!(p.read(|ws| ws.form.is_none() && ws.problem.is_none() && ws.cursor == cursor));
    enter_width(&mut p, "320");
    assert!(p.read(|ws| {
        ws.rows
            .iter()
            .flatten()
            .filter(|b| matches!(b.action, Action::AdjustWidth(320)) && b.error.is_some())
            .count()
            == 2
    }));
    enter_width(&mut p, "5120");
    assert!(p.read(|ws| {
        ws.rows
            .iter()
            .flatten()
            .filter(|b| matches!(b.action, Action::AdjustWidth(5120)) && b.error.is_some())
            .count()
            == 2
    }));
    p.choose("edit again", |a| matches!(a, Action::ExactWidth));
    p.type_value("1024");
    p.v.simulate_keystrokes("escape");
    p.v.run_until_parked();
    assert_eq!(size_of(&mut p).0, 5120);
    assert!(p.read(|ws| ws.form.is_none() && ws.cursor == cursor));
}

#[gpui_kit::test]
fn slider_tracks_the_pointer_and_resynchronizes_after_an_exact_width(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.panel(Pane::Preview);
    let initial = p.design();
    let generation = p.read(|ws| ws.revision);
    let rect = p.v.debug_bounds("scene-width-slider").unwrap();
    let mut pos = rect.center();
    p.v.simulate_mouse_down(pos, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    let mid = size_of(&mut p).0;
    assert!(mid.abs_diff(2720) < 30, "{mid} at {rect:?}");
    // Cross GPUI's drag threshold, then probe each dispatched move.
    pos.x += px(6.);
    p.v.simulate_mouse_move(pos, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    assert!(p.v.update(|_, cx| cx.has_active_drag()));
    for _ in 0..3 {
        let prev = size_of(&mut p).0;
        pos.x += px(22.);
        p.v.simulate_mouse_move(pos, MouseButton::Left, Modifiers::default());
        p.v.run_until_parked();
        assert!(
            size_of(&mut p).0 > prev,
            "unchanged width {prev} at {pos:?}"
        );
    }
    p.v.simulate_mouse_up(pos, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    enter_width(&mut p, "1385");
    assert_eq!(size_of(&mut p).0, 1385);
    p.choose("preset", |a| matches!(a, Action::Width(960)));
    assert_eq!(size_of(&mut p), (960, 600));
    assert_eq!(p.read(|ws| ws.revision), generation);
    assert!(p.design() == initial);
}

#[gpui_kit::test]
fn states_and_display_presets_are_reversible_without_touching_the_theme(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let slots = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    let initial = p.design();
    for (width, height) in [
        (960, 600),
        (1280, 800),
        (1920, 1080),
        (2520, 1080),
        (2560, 720),
        (3840, 2160),
    ] {
        p.choose("display", |a| matches!(a,Action::Width(x) if *x==width));
        assert_eq!(size_of(&mut p), (width, height));
    }
    p.choose("reset", |a| matches!(a, Action::Width(1280)));
    for light in [true, false] {
        p.choose("light", |a| matches!(a, Action::Light));
        assert_eq!(p.read(|ws| ws.light), light);
    }
    for sample in [
        Sample::Long,
        Sample::Loading,
        Sample::Error,
        Sample::Empty,
        Sample::Focus,
        Sample::NoAchievements,
        Sample::Offline,
        Sample::Uninstalled,
        Sample::Missing,
        Sample::Normal,
    ] {
        p.choose(
            "sample",
            |a| matches!(a,Action::Sample(val) if *val==sample),
        );
        assert!(p.read(|ws| ws.sample == sample));
        let facts = p.read(Workspace::facts);
        for (selector, visible) in [
            ("scene-achievements", facts.achievements),
            ("scene-extensions", facts.provider),
            ("scene-media", facts.media),
        ] {
            assert_eq!(p.v.debug_bounds(selector).is_some(), visible, "{selector}");
        }
        if matches!(
            sample,
            Sample::NoAchievements | Sample::Offline | Sample::Uninstalled | Sample::Missing
        ) {
            assert_eq!(
                [
                    facts.installed,
                    facts.media,
                    facts.achievements,
                    facts.provider
                ]
                .iter()
                .filter(|&&x| !x)
                .count(),
                1
            );
        }
        assert!(p.design() == initial);
    }
    assert_eq!(backend.settings.app().ui.pack_slots, slots);
}

#[gpui_kit::test]
fn exact_width_returns_to_the_small_inspector(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    p.v.simulate_resize(size(px(720.), px(480.)));
    p.v.run_until_parked();
    click(p.v, "scene-inspector-tab");
    let r = p.read(|ws| {
        ws.rows
            .iter()
            .position(|r| r.iter().any(|b| matches!(b.action, Action::ExactWidth)))
            .unwrap()
    });
    assert_eq!(p.read(|ws| ws.cursor.unwrap().0), r);
    for _ in 0..2 {
        p.press(gamepad::Right);
    }
    assert_eq!(p.read(|ws| ws.cursor), Some((r, 2)));
    p.press(gamepad::Confirm);
    p.type_value("1199");
    p.press(gamepad::Confirm);
    assert_eq!(size_of(&mut p).0, 1199);
    assert_eq!(p.read(|ws| ws.cursor), Some((r, 2)));
    assert!(p.v.debug_bounds("scene-width-slider").is_some());
    click(p.v, "scene-canvas");
    let rail = p.v.debug_bounds("scene-rail").unwrap();
    let details = p.v.debug_bounds("scene-details").unwrap();
    assert!(rail.bottom() <= details.top());
}

#[gpui_kit::test]
fn variant_inspector_does_not_offer_global_edits(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    p.panel(Pane::Design);
    p.pick("cover");
    p.choose("portable", |a| matches!(a, Action::Portable));
    p.read(|ws| {
        for b in ws.rows.iter().flatten() {
            if matches!(
                b.action,
                Action::Change(
                    Edit::After(_) | Edit::Before(_) | Edit::ShowWhen(_) | Edit::Options(_)
                )
            ) {
                assert!(b.error.is_some(), "global action: {}", b.label);
            }
        }
    });
}

fn check_rail(p: &mut Player<'_>, expected: geometry::Source<'_>, percent: u8) {
    let width = size_of(p).0;
    p.read(|ws| {
        let viewport = samples::viewport(width, ws.zoom, 16.);
        let pr = ws.prepared.as_ref().unwrap();
        let mut f = ws.facts();
        f.usable_rem = viewport.usable_rem();
        let plan =
            geometry::resolve(&pr.doc, viewport, f, &pr.choices, geometry::intrinsic).unwrap();
        let rail = plan.get("rail").unwrap();
        assert_eq!(rail.source, expected);
        assert_eq!(rail.style.width_percent, Some(percent));
    });
}

#[gpui_kit::test]
fn wide_is_a_sparse_edit_and_preview_explains_the_active_rule(cx: &mut TestAppContext) {
    use geometry::Source::{Automatic, Selected};
    let (mut v, view, backend) = layout_player(cx);
    let profile = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    p.panel(Pane::Design);
    p.pick("rail");
    let before = p.design();
    p.choose(
        "wide",
        |a| matches!(a,Action::Variant(Some(n)) if n=="wide"),
    );
    p.choose("35",|a|matches!(a,Action::Change(Edit::Variant{name,style,shared:false}) if name=="wide" && style.width_percent==Some(35)));
    check_rail(&mut p, Selected("wide"), 35);
    let after = p.design();
    let rail = after.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("rail")
        .unwrap();
    assert_eq!(rail.style.width_percent, Some(30));
    assert_eq!(
        rail.variant_style(Some("portable")).width_percent,
        Some(100)
    );
    p.choose("portable", |a| matches!(a, Action::Portable));
    check_rail(&mut p, Selected("portable"), 100);
    p.choose("base", |a| matches!(a, Action::Variant(None)));
    assert!(p.read(|ws| ws.variant.is_none()));
    p.panel(Pane::Preview);
    check_rail(&mut p, Automatic("wide"), 35);
    enter_width(&mut p, "1199");
    check_rail(&mut p, Automatic("portable"), 100);
    assert!(after == p.design());
    p.press(gamepad::Alt);
    assert!(before == p.design());
    p.v.simulate_keystrokes("ctrl-y");
    p.v.run_until_parked();
    assert!(after == p.design());
    assert_eq!(profile, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn imported_variant_survives_reset_and_can_be_edited_again(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    enter_preview(&mut p);
    let predicate = Conditions {
        media: Some(true),
        ..Default::default()
    };
    p.v.update(|_, cx| {
        p.view.update(cx, |editor, cx| {
            editor.session.change(|design| {
                let scene = design.scenes_mut().get_mut("desktop.game").unwrap();
                let rail = scene
                    .composition
                    .as_mut()
                    .unwrap()
                    .root
                    .find_mut("rail")
                    .unwrap();
                rail.variants.push(scenes::Variant {
                    name: "art".into(),
                    when: predicate,
                    style: Style {
                        width_percent: Some(45),
                        ..Default::default()
                    },
                });
            });
            editor.sync_layout(cx);
            cx.notify();
        })
    });
    p.v.run_until_parked();
    check_rail(&mut p, geometry::Source::Automatic("art"), 45);
    p.panel(Pane::Design);
    p.pick("rail");
    p.choose("art", |a| matches!(a,Action::Variant(Some(n)) if n=="art"));
    check_rail(&mut p, geometry::Source::Selected("art"), 45);
    p.choose("reset",|a|matches!(a,Action::Change(Edit::Variant{name,style,..}) if name=="art" && *style==Style::default()));
    assert!(p.read(|ws| ws.variant.as_deref() == Some("art")));
    p.choose("35",|a|matches!(a,Action::Change(Edit::Variant{name,style,..}) if name=="art"&&style.width_percent==Some(35)));
    p.panel(Pane::Preview);
    check_rail(&mut p, geometry::Source::Automatic("art"), 35);
    p.choose("no media", |a| matches!(a, Action::Sample(Sample::Missing)));
    check_rail(&mut p, geometry::Source::Base, 30);
    let design = p.design();
    let rail = design.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("rail")
        .unwrap();
    assert_eq!(rail.variants.last().unwrap().when, predicate);
}
