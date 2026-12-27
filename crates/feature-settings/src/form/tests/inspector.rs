use crate::form::{FormTarget, SettingsForm};
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
use irori_core::{GameId, Runner};

fn inspector(cx: &mut TestAppContext, button: &'static str) {
    let id = GameId::new(Runner::Sideload, "inspector");
    let (window, form) = crate::ui_tests::open(cx, move |w, cx| {
        SettingsForm::new(FormTarget::Game(id), w, cx)
    });
    cx.update_window(window, |_, w, cx| {
        form.update(cx, |f, cx| {
            f.write("launcherArgs", serde_json::json!("-windowed"), w, cx);
            f.set_changed_only(cx);
        })
    })
    .expect("update");
    let mut view = VisualTestContext::from_window(window, cx);
    view.run_until_parked();
    let mut click = |selector: &'static str| {
        let bounds = view
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        view.simulate_click(bounds.center(), Default::default());
        view.run_until_parked();
    };
    click(button);
    if button == "reset-launcherArgs" {
        click("changed-undo");
        assert_eq!(
            view.read(|cx| form.read(cx).value("launcherArgs").cloned()),
            Some(serde_json::json!("-windowed"))
        );
    } else if button == "changed-select" {
        click("changed-select-visible");
        click("reset-selected");
        assert_ne!(
            view.read(|cx| form.read(cx).value("launcherArgs").cloned()),
            Some(serde_json::json!("-windowed"))
        );
    }
}

#[gpui_kit::test]
fn inspector_undo(cx: &mut TestAppContext) {
    inspector(cx, "reset-launcherArgs")
}
#[gpui_kit::test]
fn inspector_batch(cx: &mut TestAppContext) {
    inspector(cx, "changed-select")
}
#[gpui_kit::test]
fn inspector_edit(cx: &mut TestAppContext) {
    inspector(cx, "changed-edit-launcherArgs")
}
