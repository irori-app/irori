use super::*;
use crate::emulators::source_dialog::SourceTab;
use crate::ui_tests::{draw, open_root_window, setup};
use gpui_kit::{TestAppContext, px};

#[gpui_kit::test]
fn inline_errors_for_invalid_preserve_path_and_program_clear_on_edit(cx: &mut TestAppContext) {
    setup(cx);
    crate::i18n::register();
    let (mut vcx, dialog) = open_root_window(cx, 580., 880., |w, cx| {
        AddSourceDialog::new(SourceTab::Portable, Some("pcsx2".into()), w, cx)
    });
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Portable");
    let file = root.join("pcsx2");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(&file, b"test marker").unwrap();
    for (program, preserve, selector) in [
        (&file, "/outside", "emulator-preserve-error"),
        (&root, "saves", "emulator-program-error"),
    ] {
        vcx.update(|w, cx| {
            dialog.update(cx, |d, cx| {
                d.portable_dir
                    .update(cx, |s, cx| s.set_value(root.display().to_string(), w, cx));
                d.portable_program.update(cx, |s, cx| {
                    s.set_value(program.display().to_string(), w, cx)
                });
                d.portable_preserve
                    .update(cx, |s, cx| s.set_value(preserve, w, cx));
            })
        });
        draw(&mut vcx);
        vcx.update(|w, cx| dialog.update(cx, |d, cx| d.adopt_portable(w, cx)));
        for _ in 0..150 {
            draw(&mut vcx);
            if vcx.read(|cx| !dialog.read(cx).saving) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let error = vcx
            .debug_bounds(selector)
            .expect("portable field error in the dialog");
        assert!(error.right() <= px(580.) && error.bottom() <= px(880.));
        vcx.update(|w, cx| {
            dialog.update(cx, |d, cx| {
                assert_eq!(d.portable_preserve.read(cx).value().as_ref(), preserve);
                if program == &file {
                    d.portable_preserve
                        .update(cx, |s, cx| s.replace_all("saves", w, cx));
                } else {
                    d.portable_program
                        .update(cx, |s, cx| s.replace_all(file.display().to_string(), w, cx));
                }
            })
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds(selector).is_none());
    }
}
