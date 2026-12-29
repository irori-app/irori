use super::*;
use gpui_kit::Keystroke;

#[test]
fn layout_shortcut_ignores_repeat_and_modified_keys() {
    let event = |key, is_held| KeyDownEvent {
        keystroke: Keystroke::parse(key).expect("valid keystroke"),
        is_held,
        prefer_character_input: false,
    };
    assert!(is_layout_key(&event("l", false)));
    assert!(!is_layout_key(&event("l", true)));
    assert!(!is_layout_key(&event("ctrl-l", false)));
    assert!(!is_layout_key(&event("f24", false)));
}

#[test]
fn arrows_change_categories_only_when_top_tabs_own_focus() {
    use GamepadInput::{Confirm, Left, Right};
    use OptionsFocus::{Content, Rail};
    assert_eq!(horizontal_step(Rail, true, Left), Some(-1));
    assert_eq!(horizontal_step(Rail, true, Right), Some(1));
    assert_eq!(horizontal_step(Rail, true, Confirm), None);
    for key in [Left, Right] {
        assert_eq!(horizontal_step(Rail, false, key), None);
        assert_eq!(horizontal_step(Content, true, key), None);
        assert_eq!(horizontal_step(Content, false, key), None);
    }
}
