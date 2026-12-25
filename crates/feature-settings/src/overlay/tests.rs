use super::*;

#[test]
fn linux_shortcut_setup_button_only_shows_on_linux_when_off() {
    assert!(shows_linux_shortcut_setup(Os::Linux, &ShortcutState::Off));
    assert!(!shows_linux_shortcut_setup(
        Os::Linux,
        &ShortcutState::Unavailable
    ));
    assert!(!shows_linux_shortcut_setup(
        Os::Linux,
        &ShortcutState::Portal {
            clip: Some("Alt+F10".into()),
            screenshot: Some("Alt+F12".into())
        }
    ));
    assert!(!shows_linux_shortcut_setup(
        Os::Windows,
        &ShortcutState::Off
    ));
    assert!(!shows_linux_shortcut_setup(Os::MacOs, &ShortcutState::Off));
}

#[test]
fn replay_row_is_linux_only_and_switch_hotkey_matches_platform() {
    assert!(shows_replay_shortcut_row(Os::Linux));
    assert!(!shows_replay_shortcut_row(Os::Windows));
    assert!(!shows_replay_shortcut_row(Os::MacOs));
    assert_eq!(switch_keyboard_label(Os::Windows), Some("Ctrl+Shift+O"));
    assert_eq!(switch_keyboard_label(Os::MacOs), Some("⌃⇧O"));
    assert_eq!(switch_keyboard_label(Os::Linux), None);
}
