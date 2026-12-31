//! Check the actual inspector controls and command routing in the desktop editor.
use super::*;

fn start(p: &mut Player<'_>) {
    p.choose("compact", |a| matches!(a, Action::Start(Preset::Compact)));
    p.choose("advanced", |a| matches!(a, Action::Mode(true)));
    p.pick("cover");
}

#[gpui_kit::test]
fn sections_fold_without_rebuilding_the_scene_or_editing_the_draft(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let prefs = backend.settings.app().ui.clone();
    let draft = p.design();
    let revision = p.read(|ws| ws.revision);
    let size = p.v.debug_bounds("studio-group-size").unwrap();
    let layout = p.v.debug_bounds("studio-group-layout").unwrap();
    assert!(size.bottom() < layout.top());
    click(p.v, "studio-group-size");
    let folded = p.v.debug_bounds("studio-group-layout").unwrap();
    assert!(folded.top() < layout.top() - px(60.));
    click(p.v, "studio-group-size");
    let gap = layout.top() - size.top();
    let reopened = p.v.debug_bounds("studio-group-layout").unwrap().top()
        - p.v.debug_bounds("studio-group-size").unwrap().top();
    assert!((f32::from(reopened) - f32::from(gap)).abs() <= 1.);
    assert_eq!(revision, p.read(|ws| ws.revision));
    assert_eq!(p.design(), draft);
    assert_eq!(prefs, backend.settings.app().ui);
}

#[gpui_kit::test]
fn directional_navigation_skips_collapsed_properties(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    p.choose("size", |a| matches!(a, Action::Fold(Section::Size)));
    let header = p.read(|w| w.cursor.unwrap().0);
    assert!(p.read(|w| w.hidden_field(header + 1)));
    p.press(gamepad::Down);
    assert!(p.read(|w| matches!(
        w.rows[w.cursor.unwrap().0][0].action,
        Action::Fold(Section::Layout)
    )));
    p.press(gamepad::Up);
    assert_eq!(p.read(|w| w.cursor), Some((header, 0)));
    p.press(gamepad::Confirm);
    p.press(gamepad::Down);
    assert_eq!(p.read(|w| w.cursor), Some((header + 1, 0)));
    assert_eq!(draft, p.design());
}

#[gpui_kit::test]
fn fold_all_reopens_after_resizing_without_changing_the_project(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    let revision = p.read(|w| w.revision);
    click(p.v, "scene-option-5-4");
    assert!(p.read(|w| {
        w.rows
            .iter()
            .enumerate()
            .all(|(i, row)| row[0].section.is_none() || w.hidden_field(i))
    }));
    assert!(p.read(|w| {
        w.rows
            .iter()
            .flatten()
            .any(|b| matches!(b.action, Action::FoldAll(true)))
    }));
    assert_eq!(revision, p.read(|w| w.revision));
    p.v.simulate_resize(size(px(1280.), px(800.)));
    p.v.run_until_parked();
    click(p.v, "scene-option-5-4");
    assert!(p.read(|w| (0..w.rows.len()).all(|i| !w.hidden_field(i))));
    assert_eq!(draft, p.design());
}

#[gpui_kit::test]
fn rule_values_cycle_and_reset_using_the_same_control(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    p.choose(
        "media",
        |a| matches!(a, Action::Change(Edit::ShowWhen(c)) if c.media==Some(true)),
    );
    let label = |p: &mut Player<'_>| p.read(|w| w.rows[w.cursor.unwrap().0][0].label.clone());
    assert!(label(&mut p).ends_with(t("bigpicture.toggle.on").as_ref()));
    p.press(gamepad::Confirm);
    assert!(label(&mut p).ends_with(t("bigpicture.toggle.off").as_ref()));
    p.press(gamepad::Confirm);
    assert!(label(&mut p).ends_with(t("library.sort.score_provider.any").as_ref()));
    assert_eq!(draft, p.design());
}

#[gpui_kit::test]
fn mouse_stepper_disables_limit_and_resets_only_one_property(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    let style = |p: &mut Player<'_>| {
        p.design().scenes["desktop.game"]
            .composition
            .as_ref()
            .unwrap()
            .root
            .find("cover")
            .unwrap()
            .style
    };
    let before = style(&mut p);
    assert_eq!(before.width_percent, Some(100));
    click(p.v, "scene-option-7-2");
    assert_eq!(draft, p.design());
    click(p.v, "scene-option-7-0");
    assert_eq!(style(&mut p).width_percent, Some(95));
    click(p.v, "scene-option-7-2");
    assert_eq!(draft, p.design());
    click(p.v, "scene-option-7-1");
    assert_eq!(
        style(&mut p),
        Style {
            width_percent: None,
            ..before
        }
    );
    let inherited = p.design();
    click(p.v, "scene-option-7-1");
    assert_eq!(inherited, p.design());
}

#[gpui_kit::test]
fn changing_demo_art_and_cover_format_keeps_independent_state(cx: &mut TestAppContext) {
    let (mut v, view, backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let prefs = backend.settings.app().ui.clone();
    let draft = p.design();
    let revision = p.read(|ws| ws.revision);
    click(p.v, "studio-art-summit");
    assert_eq!(p.read(Workspace::demo_index), 2);
    click(p.v, "studio-art-tide");
    assert_eq!(p.read(Workspace::demo_index), 1);
    assert_eq!(p.design(), draft);
    assert_eq!(revision, p.read(|ws| ws.revision));
    click(p.v, "studio-aspect-square");
    let mut expected = draft.clone();
    expected
        .scenes_mut()
        .get_mut("desktop.game")
        .unwrap()
        .composition
        .as_mut()
        .unwrap()
        .root
        .find_mut("cover")
        .unwrap()
        .style
        .aspect = Some(1.);
    assert_eq!(p.design(), expected);
    p.press(gamepad::Alt);
    p.v.run_until_parked();
    assert_eq!(p.design(), draft);
    assert_eq!(prefs, backend.settings.app().ui);
}

fn cover(p: &mut Player<'_>) -> Node {
    p.design().scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root
        .find("cover")
        .unwrap()
        .clone()
}

#[gpui_kit::test]
fn width_slider_only_commits_the_last_value_in_each_drag(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton};
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    let rev = p.read(|ws| ws.revision);
    let bounds = p.v.debug_bounds("studio-layer-width").unwrap();
    let mut at = bounds.center();
    p.v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    for _ in 0..4 {
        at.x += px(9.);
        p.v.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        p.v.run_until_parked();
        assert_eq!(p.design(), draft);
        assert_eq!(rev, p.read(|ws| ws.revision));
    }
    let projected = p.read(Workspace::projected_width).unwrap();
    assert!(p.read(|ws| ws.projection.upgrade().is_some()));
    p.v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    p.v.run_until_parked();
    let after = p.design();
    let width = cover(&mut p).style.width_percent.unwrap();
    assert_eq!(width, projected);
    assert!((55..80).contains(&width), "{width}");
    assert!(p.read(|ws| ws.projection.upgrade().is_none()));
    p.press(gamepad::Alt);
    assert_eq!(p.design(), draft);
    p.v.simulate_keystrokes("ctrl-y");
    p.v.run_until_parked();
    assert_eq!(p.design(), after);
}

#[gpui_kit::test]
fn aspect_tiles_only_change_the_selected_variant(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let base = cover(&mut p).style;
    p.choose("portable", |a| matches!(a, Action::Portable));
    click(p.v, "studio-aspect-square");
    let node = cover(&mut p);
    assert_eq!(node.style, base);
    assert_eq!(node.variant_style(Some("portable")).aspect, Some(1.));
    p.choose(
        "wide",
        |a| matches!(a,Action::Variant(Some(v)) if v=="wide"),
    );
    click(p.v, "studio-aspect-landscape");
    let node = cover(&mut p);
    assert_eq!(node.style, base);
    assert_eq!(node.variant_style(Some("portable")).aspect, Some(1.));
    assert_eq!(node.variant_style(Some("wide")).aspect, Some(16. / 9.));
    assert!(p.v.debug_bounds("studio-group-position").is_none());
}

#[gpui_kit::test]
fn position_grid_sets_both_axes_in_one_step_on_a_stack(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    p.start();
    p.pick("stack");
    p.choose("layer", |a| {
        matches!(a, Action::Change(Edit::Insert(Kind::Layer)))
    });
    let id = p.read(|w| w.selected.clone());
    p.panel(Pane::Design);
    let draft = p.design();
    p.choose("bottom center",|a|matches!(a,Action::Change(Edit::Appearance{style,..}) if style.x_percent==Some(50) && style.y_percent==Some(100)));
    let next = p.design();
    let node = next.scenes["desktop.game"]
        .composition
        .as_ref()
        .unwrap()
        .root
        .find(&id)
        .unwrap();
    assert_eq!(node.style.x_percent, Some(50));
    assert_eq!(node.style.y_percent, Some(100));
    p.press(gamepad::Alt);
    assert_eq!(p.design(), draft);
}

#[gpui_kit::test]
fn visual_controls_stay_in_design_and_follow_compact_layout(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let draft = p.design();
    p.v.simulate_resize(size(px(720.), px(480.)));
    p.v.run_until_parked();
    p.press(gamepad::NextTrigger);
    assert!(p.v.debug_bounds("studio-art-dawn").is_some());
    p.press(gamepad::NextTrigger);
    assert!(p.v.debug_bounds("studio-layer-width").is_some());
    assert!(p.v.debug_bounds("studio-aspect-portrait").is_some());
    p.v.simulate_resize(size(px(1440.), px(900.)));
    p.v.run_until_parked();
    p.panel(Pane::Motion);
    assert!(p.v.debug_bounds("studio-layer-width").is_none());
    assert!(p.v.debug_bounds("studio-art-dawn").is_none());
    p.panel(Pane::Design);
    p.choose("simple", |a| matches!(a, Action::Mode(false)));
    assert!(p.v.debug_bounds("studio-aspect-square").is_none());
    assert!(p.v.debug_bounds("studio-layer-width").is_none());
    assert_eq!(draft, p.design());
}

#[gpui_kit::test]
fn exact_number_rejects_out_of_range_then_undoes_as_one_step(cx: &mut TestAppContext) {
    let (mut v, view, _backend) = layout_player(cx);
    let mut p = Player { v: &mut v, view };
    start(&mut p);
    let before = p.design();
    click(p.v, "scene-number-7");
    p.v.simulate_input("122");
    p.v.simulate_keystrokes("enter");
    p.v.run_until_parked();
    assert_eq!(before, p.design());
    assert!(p.read(|ws| ws.form.is_some()));
    p.v.simulate_keystrokes("ctrl-a");
    p.v.simulate_input("82");
    p.v.simulate_keystrokes("enter");
    p.v.run_until_parked();
    assert_ne!(before, p.design());
    click(p.v, "studio-undo");
    assert_eq!(before, p.design());
}
