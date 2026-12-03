use super::*;

#[test]
fn store_badges_leave_a_one_store_library_unless_asked() {
    let mut ui = UiPrefs::default();
    assert!(store_badges_shown(&ui, false));
    assert!(!store_badges_shown(&ui, true));
    ui.store_badges_one_store = true;
    assert!(store_badges_shown(&ui, true));
    ui.show_store_badges = false;
    assert!(!store_badges_shown(&ui, false));
}

#[test]
fn only_plain_printable_keys_start_a_search() {
    let key = |s: &str| typed_search_text(&Keystroke::parse(s).unwrap().with_simulated_ime());
    assert_eq!(key("h").as_deref(), Some("h"));
    assert_eq!(key("shift-h").as_deref(), Some("H"));
    assert_eq!(key("ctrl-h"), None);
    assert_eq!(key("cmd-h"), None);
    assert_eq!(key("space"), None);
    assert_eq!(key("enter"), None);
    assert_eq!(key("left"), None);
    let accented = Keystroke {
        key: "e".into(),
        key_char: Some("é".into()),
        modifiers: Default::default(),
    };
    assert_eq!(typed_search_text(&accented).as_deref(), Some("é"));
}
