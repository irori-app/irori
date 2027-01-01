//! Navigate the compact editor with the same directional actions as a gamepad.
use super::*;
use crate::host::settings::Density;

#[gpui_kit::test]
fn density_changes_keep_the_active_option_when_the_gap_returns(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.pick("root");
    let design = p.design();
    p.choose("density", |a| matches!(a, Action::Change(Edit::Options(o)) if o.density == Some(Density::Comfortable)));
    for expected in [
        Some(Density::Compact),
        Some(Density::Spacious),
        None,
        Some(Density::Comfortable),
    ] {
        p.press(gamepad::Confirm);
        let now = p.design();
        assert_eq!(now.scenes["desktop.game"].options.density, expected);
        assert_eq!(
            now.scenes["desktop.game"].composition,
            design.scenes["desktop.game"].composition
        );
    }
    assert_eq!(backend.settings.app().ui.pack_slots, before);
}

fn rect(p: &mut Player<'_>, id: &str) -> Option<geometry::Rect> {
    p.read(|ws| {
        let plan = ws.prepared.as_ref()?.doc.layout(
            &crate::host::settings::SceneChoice {
                layout: true,
                ..Default::default()
            },
            Facts {
                usable_rem: 90.,
                media: true,
                ..Default::default()
            },
        )?;
        Some(plan.get(id)?.rect)
    })
}

#[gpui_kit::test]
fn simple_controls_reset_one_override_and_keep_the_original_tree(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.pick("rail");
    let original = p.design();
    let options = original.scenes["desktop.game"].options;
    let rail = rect(&mut p, "rail").unwrap();
    let style = |p: &mut Player<'_>, name: &str, f: fn(Style) -> bool| {
        p.choose(
            name,
            |a| matches!(a,Action::Change(Edit::Appearance{style,..}) if f(*style)),
        );
    };
    style(&mut p, "width", |s| s.width_percent == Some(35));
    let wide = p.design();
    assert!(rect(&mut p, "rail").unwrap().width > rail.width);
    style(&mut p, "gap", |s| s.gap == Some(1.));
    let spaced = p.design();
    style(&mut p, "order", |s| s.order == Some(1));
    assert!(rect(&mut p, "cover").unwrap().x > rect(&mut p, "title").unwrap().x);
    style(&mut p, "restore order", |s| {
        s.order.is_none() && s.gap == Some(1.) && s.width_percent == Some(35) && s.hidden.is_none()
    });
    assert_eq!(p.design(), spaced);
    assert!(rect(&mut p, "cover").unwrap().x < rect(&mut p, "title").unwrap().x);
    style(&mut p, "restore spacing", |s| {
        s.gap.is_none() && s.width_percent == Some(35)
    });
    assert_eq!(p.design(), wide);
    style(&mut p, "automatic width", |s| s.width_percent.is_none());
    assert!(
        p.design().scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("rail")
            .unwrap()
            .style
            .width_percent
            .is_none()
    );
    p.v.simulate_keystrokes("ctrl-z");
    assert_eq!(p.design(), wide);
    p.pick("cover");
    style(&mut p, "hide", |s| s.hidden == Some(true));
    assert!(rect(&mut p, "cover").is_none());
    style(&mut p, "clear visibility", |s| {
        s.hidden.is_none()
            && s.width_percent == Some(100)
            && s.max_width == Some(16.)
            && s.order.is_none()
    });
    p.press(gamepad::Confirm);
    assert_eq!(p.design(), wide);
    p.choose(
        "right",
        |a| matches!(a,Action::Change(Edit::Options(o)) if o.cover_right==Some(true)),
    );
    let right = p.design();
    assert!(rect(&mut p, "cover").unwrap().x > rect(&mut p, "title").unwrap().x);
    p.choose(
        "density",
        |a| matches!(a,Action::Change(Edit::Options(o)) if o.density==Some(Density::Comfortable)),
    );
    p.choose("restore only density",|a|matches!(a,Action::Change(Edit::Options(o)) if o==&right.scenes["desktop.game"].options));
    assert_eq!(p.design(), right);
    p.choose(
        "restore cover",
        |a| matches!(a,Action::Change(Edit::Options(o)) if *o==options),
    );
    p.press(gamepad::Confirm);
    assert_eq!(p.design(), wide);
    assert_eq!(backend.settings.app().ui.pack_slots, before);
}

#[gpui_kit::test]
fn focus_reaches_the_actual_button_above_the_studio_footer(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.pick("root");
    let original = p.design();
    for (width, height) in [(960., 600.), (800., 600.), (1280., 800.), (720., 480.)] {
        p.v.simulate_resize(size(px(width), px(height)));
        p.press(gamepad::NextTrigger);
        for step in 0..3 {
            if step == 1 {
                p.press(gamepad::Up);
            }
            if step == 2 {
                p.press(gamepad::PrevTrigger);
            }
            let (row, col) = p.read(|ws| ws.cursor.unwrap());
            let selected =
                p.v.debug_bounds(match (row, col) {
                    (0, 0) => "scene-option-0-0",
                    (9, 0) => "scene-option-9-0",
                    (10, 0) => "scene-option-10-0",
                    _ => panic!("unexpected control {row},{col}"),
                })
                .unwrap();
            let footer = p.v.debug_bounds("share-cancel").unwrap();
            let (outer, inner) =
                p.read(|ws| (ws.page_scroll.bounds(), ws.inspector_scroll.bounds()));
            for frame in std::iter::once(outer).chain((row >= 4).then_some(inner)) {
                assert!(
                    selected.top() >= frame.top() - px(1.)
                        && selected.bottom() <= frame.bottom() + px(1.),
                    "{width} x {height}, {row},{col}: {selected:?} outside {frame:?}"
                );
            }
            assert!(selected.size.height >= px(32.), "{row},{col} {selected:?}");
            assert!(
                selected.top() >= px(0.)
                    && selected.bottom() <= footer.top()
                    && selected.left() >= px(0.)
                    && selected.right() <= px(width),
                "{width} x {height}, {row},{col}: {selected:?} vs {footer:?}"
            );
        }
    }
    assert_eq!(original, p.design());
}

#[gpui_kit::test]
fn selection_highlight_reports_the_closest_rule_and_restores_its_source(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let before = backend.settings.app().ui.pack_slots.clone();
    let mut p = Player { v: &mut v, view };
    p.choose("showcase", |a| matches!(a, Action::Start(Preset::Showcase)));
    p.pick("heading");
    p.panel(Pane::Motion);
    p.choose("select", |a| matches!(a, Action::Event(Event::Select)));
    p.choose("highlight group", |a| {
        matches!(a, Action::Change(Edit::Transition(rule))
        if rule == &Rule::preset(Event::Select, "heading", false))
    });
    let grouped = p.design();
    p.pick("cover");
    let source = |p: &mut Player<'_>, expected: &str, effect: scenes::motion::Effect| {
        p.read(|ws|{
            let origin = ws.rows.iter().flatten().find_map(|b| b.origin.as_ref().filter(|s| s.contains(expected)));
            assert!(origin.is_some(),"missing {expected} source");
            assert!(ws.rows.iter().flatten().any(|b| b.active && matches!(&b.action,Action::Change(Edit::Transition(r)) if r.target=="cover" && r.effect==effect)));
        });
    };
    use scenes::motion::Effect;
    source(&mut p, &commands::label(Kind::Row), Effect::Tint);
    p.choose("highlight here",|a|matches!(a,Action::Change(Edit::Transition(rule)) if rule==&Rule::preset(Event::Select,"cover",true)));
    source(&mut p, &commands::label(Kind::Cover), Effect::Scale);
    p.choose("restore group's highlight", |a| {
        matches!(a, Action::Change(Edit::Clear(Event::Select)))
    });
    source(&mut p, &commands::label(Kind::Row), Effect::Tint);
    assert_eq!(p.design(), grouped);
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.panel(Pane::Motion);
    p.choose("adjust child timing",|a|matches!(a,Action::Change(Edit::Transition(r)) if r.duration_ms==110 && r.target=="cover" && r.intensity==50));
    let current = p.design();
    let rules = current.scenes["desktop.game"].motion.as_ref().unwrap();
    assert_eq!(
        rules.rule("heading", Event::Select),
        Some(&Rule::preset(Event::Select, "heading", false))
    );
    assert_eq!(rules.rule("cover", Event::Select).unwrap().duration_ms, 110);
    assert_eq!(before, backend.settings.app().ui.pack_slots);
}
