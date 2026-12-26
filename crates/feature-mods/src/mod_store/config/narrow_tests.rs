#[test]
fn config_search_keeps_symbols_and_folds_diacritics() {
    assert_eq!(super::config_term("ILUMINAÇÃO_v2.cfg"), "iluminacao_v2.cfg");
    assert_ne!(super::config_term("a.b"), super::config_term("a_b"));
}

#[gpui_kit::test]
fn pending_file_change_exposes_guard_in_compact_layout(cx: &mut gpui_kit::TestAppContext) {
    crate::ui_tests::setup(cx);
    let (mut vcx, section) = crate::ui_tests::open_root_window(cx, 960., 600., |w, c| {
        super::ModStoreSection::new(None, w, c)
    });
    vcx.update(|w, cx| {
        section.update(cx, |s, cx| {
            s.editor.show_files = true;
            s.selected_config = Some("one.json".into());
            s.config_raw_dirty = true;
            s.open_config_file("two.json".into(), "two".into(), w, cx);
            assert!(s.editor.pending.is_some());
            assert!(s.config_raw_dirty);
            assert_eq!(
                s.selected_config.as_deref(),
                Some(std::path::Path::new("one.json"))
            );
            assert!(!s.editor.show_files);
        });
    });
}

#[test]
fn malformed_json_config_error_localizes_in_pt_br() {
    use anyhow::Context as _;

    struct RestoreLang;
    impl Drop for RestoreLang {
        fn drop(&mut self) {
            irori_ui::i18n::set_language("en");
        }
    }
    let _lang = RestoreLang;
    crate::i18n::register();
    irori_ui::i18n::set_language("pt_BR");

    let err = serde_json::from_str::<serde_json::Value>("{\"broken\": ")
        .context("parsing JSON config")
        .unwrap_err();
    let msg = super::config_error_toast_message(&err, true)
        .expect("serde_json error wrapped in anyhow context should localize");
    assert!(
        !msg.contains("parsing JSON config") && !msg.contains("EOF while parsing"),
        "English parse error leaked into pt_BR toast: {msg}"
    );
    assert!(
        msg.contains("1") && msg.contains("11"),
        "expected line and column in localized error, got: {msg}"
    );
}
