use super::*;

fn prefs(confirm: ConfirmButton, buttons: &[(&str, &str)]) -> ControllerPrefs {
    ControllerPrefs {
        confirm_button: confirm,
        buttons: buttons
            .iter()
            .map(|(b, j)| ((*b).to_owned(), (*j).to_owned()))
            .collect(),
        ..ControllerPrefs::default()
    }
}

#[test]
fn the_confirm_button_follows_the_family_unless_chosen() {
    let auto = ButtonMap::default();
    let xbox = ControllerKind::Xbox;
    let switch = ControllerKind::Nintendo;
    assert_eq!(
        auto.input(PadButton::South, xbox),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        auto.input(PadButton::East, switch),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        auto.input(PadButton::South, switch),
        Some(GamepadInput::Back)
    );

    let south = ButtonMap::from_prefs(&prefs(ConfirmButton::South, &[]));
    assert_eq!(
        south.input(PadButton::South, switch),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        south.input(PadButton::East, switch),
        Some(GamepadInput::Back)
    );
    assert_eq!(
        south.input(PadButton::North, switch),
        Some(GamepadInput::Search)
    );
    assert_eq!(
        south.input(PadButton::Start, switch),
        Some(GamepadInput::Menu)
    );

    let east = ButtonMap::from_prefs(&prefs(ConfirmButton::East, &[]));
    assert_eq!(
        east.input(PadButton::East, xbox),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(east.input(PadButton::South, xbox), Some(GamepadInput::Back));
}

#[test]
fn showing_nintendo_buttons_turns_the_face_buttons_round() {
    let shown = ButtonMap::from_prefs(&ControllerPrefs {
        glyphs: GlyphStyle::Nintendo,
        ..ControllerPrefs::default()
    });
    let xbox = ControllerKind::Xbox;
    assert_eq!(shown.display_kind(xbox), ControllerKind::Nintendo);
    assert_eq!(
        shown.input(PadButton::East, xbox),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        shown.button_for(GamepadInput::Confirm, xbox),
        Some(PadButton::East)
    );
    assert_eq!(ControllerKind::Nintendo.button_label(PadButton::East), "A");
}

#[test]
fn rebound_buttons_take_their_new_job_and_hints_follow() {
    let map = ButtonMap::from_prefs(&prefs(
        ConfirmButton::Auto,
        &[("west", "menu"), ("north", "alt"), ("select", "none")],
    ));
    let xbox = ControllerKind::Xbox;
    assert_eq!(map.input(PadButton::West, xbox), Some(GamepadInput::Menu));
    assert_eq!(map.input(PadButton::North, xbox), Some(GamepadInput::Alt));
    assert_eq!(map.input(PadButton::Select, xbox), None);
    assert_eq!(map.input(PadButton::DPadUp, xbox), Some(GamepadInput::Up));
    assert_eq!(
        map.button_for(GamepadInput::Alt, xbox),
        Some(PadButton::North)
    );
    assert_eq!(
        map.button_for(GamepadInput::Menu, xbox),
        Some(PadButton::West)
    );
    assert!(map.is_rebound(PadButton::West));
    assert!(!map.is_rebound(PadButton::South));
}

#[test]
fn unknown_entries_are_skipped() {
    let map = ButtonMap::from_prefs(&prefs(
        ConfirmButton::Auto,
        &[
            ("paddle_1", "confirm"),
            ("west", "teleport"),
            ("guide", "back"),
        ],
    ));
    assert_eq!(map, ButtonMap::default());
}

#[test]
fn a_map_without_confirm_or_back_is_never_used() {
    let stranded = prefs(ConfirmButton::Auto, &[("south", "none"), ("east", "menu")]);
    let map = ButtonMap::from_prefs(&stranded);
    assert_eq!(
        map.input(PadButton::South, ControllerKind::Xbox),
        Some(GamepadInput::Confirm)
    );
    assert!(map.usable());
    let moved = prefs(
        ConfirmButton::Auto,
        &[("south", "back"), ("east", "confirm")],
    );
    assert!(ButtonMap::from_prefs(&moved).usable());
}

#[test]
fn assigning_a_job_swaps_it_with_the_button_that_had_it() {
    let xbox = ControllerKind::Xbox;
    let start = ControllerPrefs::default();
    let swapped = ButtonMap::assigning(&start, GamepadInput::Alt, PadButton::North, xbox).unwrap();
    let map = ButtonMap::from_prefs(&swapped);
    assert_eq!(map.input(PadButton::North, xbox), Some(GamepadInput::Alt));
    assert_eq!(map.input(PadButton::West, xbox), Some(GamepadInput::Search));
    assert_eq!(swapped.buttons.len(), 2);
    // Swapping back leaves nothing written.
    let back = ButtonMap::assigning(&swapped, GamepadInput::Alt, PadButton::West, xbox).unwrap();
    assert!(back.buttons.is_empty());
    // Confirm and Back can trade places; the map stays usable.
    let traded =
        ButtonMap::assigning(&start, GamepadInput::Confirm, PadButton::East, xbox).unwrap();
    let map = ButtonMap::from_prefs(&traded);
    assert_eq!(
        map.input(PadButton::East, xbox),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(map.input(PadButton::South, xbox), Some(GamepadInput::Back));
    assert!(ButtonMap::reset(&traded).buttons.is_empty());
}

#[test]
fn ids_round_trip() {
    for button in REBINDABLE {
        assert_eq!(PadButton::from_id(button.id()), Some(button));
    }
    for button in CALIBRATION_ORDER {
        assert_eq!(PadButton::from_any_id(button.id()), Some(button));
    }
    for job in BINDABLE {
        assert_eq!(GamepadInput::from_id(job.id()), Some(job));
    }
    assert_eq!(PadButton::from_id("guide"), None, "Guide keeps its job");
    assert_eq!(PadButton::from_any_id("guide"), Some(PadButton::Guide));
    assert_eq!(
        PadButton::from_any_id("left_trigger"),
        Some(PadButton::LeftTrigger)
    );
}

#[test]
fn per_device_calibration_translates_and_clears_cleanly() {
    let pad_a = PadIdentity {
        vendor: Some(0x045e),
        product: Some(0x0b12),
        name: "Xbox Wireless Controller".into(),
    };
    let pad_b = PadIdentity {
        vendor: Some(0x054c),
        product: Some(0x0ce6),
        name: "DualSense".into(),
    };

    let saved = ButtonMap::saving_calibration(
        &ControllerPrefs::default(),
        &pad_a,
        &[
            (PadButton::East, PadButton::South),
            (PadButton::South, PadButton::East),
            (PadButton::LeftTrigger, PadButton::LeftShoulder),
        ],
    );
    let map = ButtonMap::from_prefs(&saved);
    assert!(map.has_calibration(&pad_a));
    assert!(!map.has_calibration(&pad_b));
    assert_eq!(
        map.translate_physical(PadButton::East, &pad_a),
        PadButton::South
    );
    assert_eq!(
        map.translate_physical(PadButton::South, &pad_a),
        PadButton::East
    );
    assert_eq!(
        map.translate_physical(PadButton::LeftTrigger, &pad_a),
        PadButton::LeftShoulder
    );
    // Unmapped buttons on the calibrated pad and all buttons on other pads stay identity.
    assert_eq!(
        map.translate_physical(PadButton::North, &pad_a),
        PadButton::North
    );
    assert_eq!(
        map.translate_physical(PadButton::East, &pad_b),
        PadButton::East
    );

    let cleared = ButtonMap::clearing_calibration(&saved, &pad_a);
    let cleared_map = ButtonMap::from_prefs(&cleared);
    assert!(!cleared_map.has_calibration(&pad_a));
    assert_eq!(
        cleared_map.translate_physical(PadButton::East, &pad_a),
        PadButton::East
    );
}
