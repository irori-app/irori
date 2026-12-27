use super::*;
use crate::ui_tests::{draw, open_root_window, setup};

#[gpui_kit::test]
fn inline_error_for_unclosed_quotes_keeps_the_draft_until_edited(
    cx: &mut gpui_kit::TestAppContext,
) {
    setup(cx);
    crate::i18n::register();
    let (mut vcx, dialog) = open_root_window(cx, 540., 650., |w, cx| {
        CustomEngineDialog::new(None, Some("nes".into()), w, cx)
    });
    let invalid = "\"Test {rom}";
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| s.set_value("Test", w, cx));
            d.program
                .update(cx, |s, cx| s.set_value("test-program", w, cx));
            d.args.update(cx, |s, cx| s.set_value(invalid, w, cx));
        })
    });
    draw(&mut vcx);
    vcx.update(|w, cx| dialog.update(cx, |d, cx| d.save(w, cx)));
    draw(&mut vcx);
    let warning = vcx
        .debug_bounds("emulator-args-error")
        .expect("error inside the form");
    assert!(warning.bottom() <= vcx.debug_bounds("custom-systems-grid").unwrap().top());
    vcx.update(|w, cx| {
        dialog.update(cx, |d, cx| {
            assert_eq!(d.def(cx).args, invalid);
            assert!(!d.saving);
            d.args.update(cx, |s, cx| s.replace_all("{rom}", w, cx));
        })
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("emulator-args-error").is_none());
}
