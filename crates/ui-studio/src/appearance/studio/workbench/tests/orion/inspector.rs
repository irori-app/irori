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
