use super::*;
use crate::ui_tests::{draw, open_root_window, setup};
use gpui_kit::{
    Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px,
};

fn draft() -> (String, CustomEngine) {
    (
        "test".into(),
        CustomEngine {
            name: "Test".into(),
            program: "test-program".into(),
            args: "\"Test {rom}".into(),
            systems: vec!["nes".into()],
            ..Default::default()
        },
    )
}

fn check_actions(vcx: &mut VisualTestContext, viewport: &'static str) {
    let vp = vcx.debug_bounds(viewport).expect("viewport");
    let dialog = vcx.debug_bounds("dialog-0").unwrap();
    assert!(vp.bottom() <= dialog.bottom() && vp.top() >= dialog.top());
    let save = vcx.debug_bounds("custom-save").expect("save");
    let cancel = vcx.debug_bounds("custom-cancel").expect("cancel");
    for button in [save, cancel] {
        assert!(
            button.bottom() <= vp.bottom() && button.top() >= vp.top(),
            "action {button:?} clipped by {vp:?}"
        );
    }
    vcx.simulate_click(save.center(), Modifiers::none());
    draw(vcx);
    let fields = vcx.debug_bounds("custom-fields").expect("fields");
    let alert = vcx.debug_bounds("emulator-args-error").expect("alert");
    assert!(
        alert.top() >= fields.top() && alert.bottom() <= fields.bottom(),
        "alert {alert:?} must be visible in {fields:?}"
    );
    assert!(fields.bottom() <= save.top());
    let systems = vcx.debug_bounds("custom-systems-viewport").unwrap();
    for _ in 0..3 {
        assert_eq!(
            vcx.debug_bounds("custom-save"),
            Some(save),
            "save must stay visible after validation and while scrolling"
        );
        assert_eq!(vcx.debug_bounds("custom-cancel"), Some(cancel));
        vcx.simulate_event(ScrollWheelEvent {
            position: point(fields.center().x, fields.top() + px(12.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-360.))),
            ..Default::default()
        });
        draw(vcx);
    }
    let after = vcx.debug_bounds("custom-systems-viewport").unwrap();
    assert_eq!(vcx.debug_bounds("custom-save"), Some(save));
    assert_eq!(vcx.debug_bounds("custom-cancel"), Some(cancel));
    assert!(
        after.top() < systems.top() && after.bottom() <= fields.bottom() + px(1.),
        "form scrolls to the checklist without moving actions: {systems:?} -> {after:?}, save {save:?}"
    );
    vcx.simulate_click(save.center(), Modifiers::none());
    draw(vcx);
    let alert = vcx.debug_bounds("emulator-args-error").unwrap();
    assert!(alert.top() >= fields.top() && alert.bottom() <= fields.bottom());
    assert_eq!(vcx.debug_bounds("custom-save"), Some(save));
}

#[gpui_kit::test]
fn local_actions_stay_visible_with_unclosed_quotes(cx: &mut TestAppContext) {
    setup(cx);
    crate::i18n::register();
    for (width, height) in [(1280., 960.), (960., 600.)] {
        let (mut vcx, _) = open_root_window(cx, width, height, |_, _| gpui_kit::Empty);
        vcx.update(|w, cx| {
            w.set_rem_size(px(18.));
            let dialog = cx.new(|cx| {
                let mut dialog = AddSourceDialog::new(SourceTab::Local, None, w, cx);
                dialog.local_form =
                    cx.new(|cx| CustomEngineDialog::new(Some(draft()), None, w, cx));
                dialog
            });
            open_titled_dialog(
                TitledDialog {
                    width_rem: 38.,
                    icon: IconName::Plus,
                    tone: PillTone::Primary,
                    title: t("manage.emulators.source.title"),
                    tip: None,
                },
                Rc::new(move |_, _| dialog.clone().into_any_element()),
                None,
                w,
                cx,
            );
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("dialog-0").unwrap().bottom() <= px(height));
        check_actions(&mut vcx, "add-source-dialog-viewport");
    }
}

#[gpui_kit::test]
fn edit_actions_stay_visible_with_unclosed_quotes(cx: &mut TestAppContext) {
    setup(cx);
    crate::i18n::register();
    let (mut vcx, _) = open_root_window(cx, 960., 600., |_, _| gpui_kit::Empty);
    vcx.update(|w, cx| {
        w.set_rem_size(px(18.));
        super::super::custom::open_custom_engine_dialog(Some(draft()), w, cx);
    });
    draw(&mut vcx);
    check_actions(&mut vcx, "dialog-0");
    let cancel = vcx.debug_bounds("custom-cancel").unwrap();
    vcx.simulate_click(cancel.center(), Modifiers::none());
    draw(&mut vcx);
    assert!(vcx.debug_bounds("dialog-0").is_none());
}
