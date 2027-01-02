use crate::{
    form::{FormTarget, SettingsForm},
    registry::FieldSection,
    ui_tests::open,
    view::SettingsView,
};
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use irori_core::{GameId, Runner};

fn resize(vcx: &mut VisualTestContext, width: f32) {
    vcx.simulate_resize(size(px(width), px(1500.)));
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn check_launch_columns(vcx: &mut VisualTestContext) {
    for width in [1440., 960., 1920.] {
        resize(vcx, width);
        let args = vcx.debug_bounds("row-launcherArgs").unwrap();
        let language = vcx.debug_bounds("row-language").unwrap();
        let wrappers = vcx.debug_bounds("row-wrapperOptions").unwrap();
        let env = vcx.debug_bounds("row-enviromentOptions").unwrap();
        if width > 1000. {
            assert!(
                args.right() < wrappers.left(),
                "command {args:?} must be beside environment {wrappers:?} at {width}"
            );
            assert!((args.top() - wrappers.top()).abs() < px(3.));
        } else {
            assert!(language.bottom() <= wrappers.top());
        }
        assert!(wrappers.right() <= px(width) && wrappers.bottom() <= env.top());
        assert!(args.bottom() <= language.top());
        let programs = vcx.debug_bounds("row-panel.launchPrograms").unwrap();
        let before = vcx
            .debug_bounds("row-beforeLaunchScriptPath")
            .expect("before script should be visible with companion programs");
        let after = vcx.debug_bounds("row-afterLaunchScriptPath").unwrap();
        assert!(programs.bottom() <= before.top() && before.bottom() <= after.top());
        assert!(before.left() >= wrappers.left() && before.right() <= wrappers.right());
    }
}

#[gpui_kit::test]
fn launch_defaults_reflow_commands_and_environment(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        SettingsView::new("defaults/launch".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    check_launch_columns(&mut vcx);
}

#[gpui_kit::test]
fn launch_game_reflows_commands_and_environment(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        let mut form = SettingsForm::new(
            FormTarget::Game(GameId::new(Runner::Sideload, "layout")),
            w,
            cx,
        );
        form.set_sections(vec![FieldSection::Launch], cx);
        form
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    check_launch_columns(&mut vcx);
}

#[gpui_kit::test]
fn launch_game_separates_preview_and_session_from_command(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        let mut form = SettingsForm::new(
            FormTarget::Game(GameId::new(Runner::Sideload, "session")),
            w,
            cx,
        );
        form.set_sections(vec![FieldSection::Launch], cx);
        form
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    assert!(vcx.debug_bounds("row-panel.howItStarts").is_some());
    assert!(vcx.debug_bounds("row-iroriSessionTrackMode").is_none());
    let session = vcx.debug_bounds("launch-session").unwrap();
    vcx.simulate_click(session.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-iroriSessionTrackMode").is_some());
    assert!(vcx.debug_bounds("row-iroriControllerProfile").is_some());
    let session = vcx.debug_bounds("launch-session").unwrap();
    vcx.simulate_click(session.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-iroriSessionTrackMode").is_none());
}

#[gpui_kit::test]
fn launch_search_reopens_controller_and_integrations_and_keeps_scripts_in_order(
    cx: &mut TestAppContext,
) {
    let (h, form) = open(cx, |w, cx| {
        let mut form = SettingsForm::new(
            FormTarget::Game(GameId::new(Runner::Sideload, "jump")),
            w,
            cx,
        );
        form.set_sections(vec![FieldSection::Launch], cx);
        form
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1440.);
    for (path, selector) in [
        ("iroriControllerProfile", "row-iroriControllerProfile"),
        ("iroriDiscordPresence", "row-iroriDiscordPresence"),
    ] {
        assert!(vcx.debug_bounds(selector).is_none());
        vcx.update(|w, cx| {
            form.update(cx, |f, cx| {
                assert!(f.reveal_field(crate::registry::find(path).unwrap(), w, cx));
            });
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds(selector).is_some(), "not revealed: {path}");
    }
    assert!(
        vcx.debug_bounds("row-iroriBeforeLaunchScriptAlongside")
            .is_none()
    );
    vcx.update(|w, cx| {
        form.update(cx, |f, cx| {
            f.write_for_test(
                "beforeLaunchScriptPath",
                serde_json::json!("/tmp/launch test.sh"),
                w,
                cx,
            );
        });
    });
    vcx.run_until_parked();
    let before = vcx.debug_bounds("row-beforeLaunchScriptPath").unwrap();
    let alongside = vcx
        .debug_bounds("row-iroriBeforeLaunchScriptAlongside")
        .unwrap();
    let after = vcx.debug_bounds("row-afterLaunchScriptPath").unwrap();
    assert!(before.bottom() <= alongside.top() && alongside.bottom() <= after.top());
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn launch_preset_selection_only_opens_a_review(cx: &mut TestAppContext) {
    let (h, _) = open(cx, |w, cx| {
        SettingsView::new("defaults/launch".into(), w, cx)
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 960.);
    let initial = vcx.read(|cx| irori_ui::backend(cx).settings.app().game.clone());
    assert!(vcx.debug_bounds("preset-chip-0").is_none());
    for id in ["preset-choose", "preset-chip-0"] {
        let bounds = vcx.debug_bounds(id).unwrap();
        assert!(bounds.right() <= px(960.));
        vcx.simulate_click(bounds.center(), Default::default());
        vcx.run_until_parked();
    }
    assert!(vcx.debug_bounds("preset-row-0").is_some());
    let close = vcx.debug_bounds("preset-choose").unwrap();
    vcx.simulate_click(close.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("preset-row-0").is_none());
    assert_eq!(
        serde_json::to_value(&initial).unwrap(),
        vcx.read(|cx| serde_json::to_value(&irori_ui::backend(cx).settings.app().game).unwrap())
    );
}

#[gpui_kit::test]
fn steam_launch_search_reveals_advanced_options(cx: &mut TestAppContext) {
    let (h, form) = open(cx, |w, cx| {
        let mut form =
            SettingsForm::new(FormTarget::Game(GameId::new(Runner::Steam, "620")), w, cx);
        form.set_sections(vec![FieldSection::Launch], cx);
        form
    });
    let mut vcx = VisualTestContext::from_window(h, cx);
    resize(&mut vcx, 1280.);
    vcx.update(|w, cx| {
        form.update(cx, |f, cx| {
            let spec = crate::registry::find("panel.steamLaunchOptions").unwrap();
            assert_eq!(super::area(spec), super::STEAM);
            assert!(!f.pref_open.contains(super::STEAM));
            assert!(f.reveal_field(spec, w, cx));
            assert!(f.pref_open.contains(super::STEAM));
        });
    });
}
