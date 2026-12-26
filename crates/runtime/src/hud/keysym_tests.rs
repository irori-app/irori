use super::*;

#[test]
fn x11_keysym_case_sensitivity() {
    assert_eq!(gpui_key_to_x11_keysym("f1"), Some("F1".into()));
    assert_eq!(gpui_key_to_x11_keysym("f12"), Some("F12".into()));
    assert_eq!(gpui_key_to_x11_keysym("F12"), Some("F12".into()));
    assert_eq!(gpui_key_to_x11_keysym("insert"), Some("Insert".into()));
    assert_eq!(gpui_key_to_x11_keysym("home"), Some("Home".into()));
    assert_eq!(gpui_key_to_x11_keysym("end"), Some("End".into()));
    assert_eq!(gpui_key_to_x11_keysym("delete"), Some("Delete".into()));
    assert_eq!(gpui_key_to_x11_keysym("pageup"), Some("Prior".into()));
    assert_eq!(gpui_key_to_x11_keysym("pagedown"), Some("Next".into()));
    assert_eq!(gpui_key_to_x11_keysym("pause"), Some("Pause".into()));
    assert_eq!(
        gpui_key_to_x11_keysym("scrolllock"),
        Some("Scroll_Lock".into())
    );
    assert_eq!(
        gpui_key_to_x11_keysym("scroll_lock"),
        Some("Scroll_Lock".into())
    );
    assert_eq!(gpui_key_to_x11_keysym("tab"), Some("Tab".into()));
    assert_eq!(gpui_key_to_x11_keysym("grave"), Some("grave".into()));
    assert_eq!(
        gpui_key_to_x11_keysym("backslash"),
        Some("backslash".into())
    );
    assert_eq!(gpui_key_to_x11_keysym("minus"), Some("minus".into()));
    assert_eq!(gpui_key_to_x11_keysym("equal"), Some("equal".into()));
    assert_eq!(gpui_key_to_x11_keysym("space"), Some("space".into()));
    assert_eq!(gpui_key_to_x11_keysym(" "), Some("space".into()));
    assert_eq!(gpui_key_to_x11_keysym("h"), Some("h".into()));
    assert_eq!(gpui_key_to_x11_keysym("H"), Some("h".into()));
    assert_eq!(gpui_key_to_x11_keysym("9"), Some("9".into()));

    for bare in ["shift", "control", "alt", "super", "meta", "f13", "unknown"] {
        assert_eq!(gpui_key_to_x11_keysym(bare), None, "{bare}");
    }
}

#[test]
fn toggle_hud_capture_and_modifier_side_flip() {
    assert_eq!(DEFAULT_TOGGLE_HUD, "Shift_R+F12");
    assert!(combo_has_modifiers(DEFAULT_TOGGLE_HUD));
    assert_eq!(
        combo_modifier_side(DEFAULT_TOGGLE_HUD),
        Some(ModifierSide::Right)
    );

    let left = format_toggle_hud(
        KeyModifiers {
            shift: true,
            control: false,
            alt: false,
        },
        "f12",
        ModifierSide::Left,
    )
    .unwrap();
    assert_eq!(left, "Shift_L+F12");
    assert_eq!(combo_modifier_side(&left), Some(ModifierSide::Left));

    let flipped = set_modifier_side(&left, ModifierSide::Right);
    assert_eq!(flipped, "Shift_R+F12");
    assert_eq!(combo_modifier_side(&flipped), Some(ModifierSide::Right));

    let multi = format_toggle_hud(
        KeyModifiers {
            shift: true,
            control: true,
            alt: true,
        },
        "insert",
        ModifierSide::Left,
    )
    .unwrap();
    assert_eq!(multi, "Shift_L+Control_L+Alt_L+Insert");
    assert_eq!(
        set_modifier_side(&multi, ModifierSide::Right),
        "Shift_R+Control_R+Alt_R+Insert"
    );

    let plain = format_toggle_hud(KeyModifiers::default(), "f10", ModifierSide::Left).unwrap();
    assert_eq!(plain, "F10");
    assert!(!combo_has_modifiers(&plain));
    assert_eq!(combo_modifier_side(&plain), None);
}

#[test]
fn maps_keysym_combos_to_win32_virtual_keys() {
    let hud = keysym_combo_to_win32("Shift_R+F12").unwrap();
    assert_eq!(hud.modifier_vks, vec![0xA1]);
    assert_eq!(hud.key_vk, 0x7B);

    let log = keysym_combo_to_win32("Shift_L+F2").unwrap();
    assert_eq!(log.modifier_vks, vec![0xA0]);
    assert_eq!(log.key_vk, 0x71);

    let multi = keysym_combo_to_win32("Control_L+Alt_R+Insert").unwrap();
    assert_eq!(multi.modifier_vks, vec![0xA2, 0xA5]);
    assert_eq!(multi.key_vk, 0x2D);

    let letter = keysym_combo_to_win32("h").unwrap();
    assert!(letter.modifier_vks.is_empty());
    assert_eq!(letter.key_vk, u16::from(b'H'));

    assert!(keysym_combo_to_win32("").is_none());
    assert!(keysym_combo_to_win32("Shift_L").is_none());
    assert!(keysym_combo_to_win32("F1+F2").is_none());
}
