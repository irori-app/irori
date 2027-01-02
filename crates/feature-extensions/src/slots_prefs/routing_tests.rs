use super::*;

#[test]
fn reconnect_is_one_edge_and_manual_or_modal_edits_win() {
    let mut ui = UiPrefs::default();
    for mode in Mode::ALL {
        let mut p = ThemeProfile::capture(mode.label_key().into(), &ui);
        p.accent = mode.label_key().into();
        ui.profile_policy
            .routes
            .insert(mode.route_id().into(), p.name.clone());
        ui.theme_profiles.push(p);
    }
    let mut controller = ProfileRouter::default();
    let mode = |big, handheld, extra| Mode::detect(big, handheld, extra, &ui.profile_policy);
    assert_eq!(mode(true, true, true), Mode::Dock);
    assert_eq!(mode(true, true, false), Mode::Portable);
    assert_eq!(mode(true, false, false), Mode::Couch);
    assert_eq!(mode(false, false, false), Mode::Desk);
    let draft = ui.clone();
    assert!(controller.transition(Mode::Desk, &ui, true).is_none());
    assert!(controller.transition(Mode::Desk, &ui, false).is_none());
    assert_eq!(draft, ui);
    let pending = controller.transition(Mode::Dock, &ui, false).unwrap();
    ui.accent_color = "manual".into();
    assert!(pending.apply_route(&mut ui).is_err());
    assert_eq!(ui.accent_color, "manual");
    assert!(controller.transition(Mode::Dock, &ui, false).is_none());
    let next = controller.transition(Mode::Portable, &ui, false).unwrap();
    next.apply_route(&mut ui).unwrap();
    assert_eq!(ui.accent_color, Mode::Portable.label_key());
    for _ in 0..50 {
        assert!(controller.transition(Mode::Portable, &ui, false).is_none());
    }
    assert!(controller.transition(Mode::Dock, &ui, true).is_none());
    assert_eq!(ui.accent_color, Mode::Portable.label_key());
}
#[gpui_kit::test]
fn binding_a_profile_is_not_a_mode_change(cx: &mut gpui_kit::TestAppContext) {
    let mut ui = UiPrefs::default();
    ui.theme_profiles
        .push(ThemeProfile::capture("TV".into(), &ui));
    ui.profile_policy
        .routes
        .insert("bigpicture".into(), "TV".into());
    let mut router = ProfileRouter::default();
    cx.update(|cx| router.rebase(true, &ui.profile_policy, cx));
    assert!(router.transition(Mode::Couch, &ui, false).is_none());
    assert!(router.transition(Mode::Desk, &ui, false).is_none());
    assert!(router.transition(Mode::Couch, &ui, false).is_some());
}
