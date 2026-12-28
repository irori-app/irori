use super::*;

#[test]
fn steam_ignore_lists() {
    let none = SteamIgnoreList::parse(None, None);
    assert!(!none.ignores(Some(0x28de), Some(0x1205)));
    let list = SteamIgnoreList::parse(Some("0x28de/0x1205, 0X045E/0x028e,junk"), Some(""));
    assert!(list.ignores(Some(0x28de), Some(0x1205)));
    assert!(list.ignores(Some(0x045e), Some(0x028e)));
    assert!(!list.ignores(Some(0x28de), Some(0x11ff)));
    assert!(!list.ignores(None, None));
    let only = SteamIgnoreList::parse(None, Some("0x28de/0x11ff"));
    assert!(!only.ignores(Some(0x28de), Some(0x11ff)));
    assert!(only.ignores(Some(0x054c), Some(0x0ce6)));
}

#[test]
fn guide_acts_on_short_presses_only() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    assert!(!tap.release(0, t0));
    tap.press(0, t0);
    assert!(tap.release(0, t0 + ms(200)));
    assert!(!tap.release(0, t0 + ms(250)));
    tap.press(1, t0);
    assert!(!tap.release(0, t0 + ms(10)));
    assert!(!tap.release(1, t0 + GuideTap::MAX_HOLD + ms(1)));
}

#[test]
fn a_chord_with_guide_does_not_toggle_on_release() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    assert!(!tap.chord(0, t0));
    tap.press(0, t0);
    assert!(!tap.chord(1, t0));
    assert!(tap.chord(0, t0));
    assert!(!tap.release(0, t0 + ms(200)));
    tap.press(0, t0);
    assert!(tap.release(0, t0 + ms(200)));
}

#[test]
fn guide_stays_held_through_chords() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    tap.press(0, t0);
    assert!(tap.chord(0, t0));
    assert!(
        tap.chord(0, t0 + ms(50)),
        "a second chord while Guide is still held"
    );
    assert!(!tap.release(0, t0 + ms(100)));
    assert!(!tap.chord(0, t0 + ms(150)), "released");
}

fn pad(vendor: u16, product: u16, name: &str) -> PadIdentity {
    PadIdentity {
        vendor: Some(vendor),
        product: Some(product),
        name: name.into(),
    }
}

#[test]
fn controllers_there_at_start_and_every_family_count_as_connected() {
    let t0 = Instant::now();
    let dualsense = pad(0x054c, 0x0ce6, "DualSense Wireless Controller");
    let mut watch = ConnectWatch::default();
    assert!(!watch.update(&[], true, t0), "none at start");
    let mut watch = ConnectWatch::default();
    assert!(
        watch.update(std::slice::from_ref(&dualsense), false, t0),
        "there at start"
    );
    assert!(
        !watch.update(std::slice::from_ref(&dualsense), true, t0),
        "no news"
    );
    for other in [
        pad(0x045e, 0x0b12, "Xbox Wireless Controller"),
        pad(0x057e, 0x2009, "Pro Controller"),
        pad(0x28de, 0x1205, "Steam Deck"),
        pad(0x2dc8, 0x6012, "8BitDo Ultimate 2C Wireless"),
        PadIdentity {
            vendor: None,
            product: None,
            name: "Generic USB Joystick".into(),
        },
    ] {
        let both = [dualsense.clone(), other.clone()];
        assert!(watch.update(&both, true, t0), "{other:?}");
        assert!(!watch.update(&both, true, t0));
        assert!(
            !watch.update(std::slice::from_ref(&dualsense), true, t0),
            "left"
        );
    }
    // Two of one model: the second still counts.
    let two = [dualsense.clone(), dualsense.clone()];
    assert!(watch.update(&two, true, t0));
    assert!(!watch.update(std::slice::from_ref(&dualsense), true, t0));
}

#[test]
fn an_8bitdo_pad_switching_mode_counts_even_between_two_looks() {
    let t0 = Instant::now();
    let xinput = pad(0x045e, 0x028e, "Xbox 360 Controller");
    let dinput = pad(0x2dc8, 0x3106, "8BitDo Pro 2");
    let switch = pad(0x057e, 0x2009, "Pro Controller");
    let mut watch = ConnectWatch::default();
    watch.update(std::slice::from_ref(&xinput), true, t0);
    // Gone and back as another device before the reader looked again:
    // as many controllers as before, but a new one.
    assert!(watch.update(std::slice::from_ref(&dinput), true, t0));
    assert!(!watch.update(&[], true, t0));
    assert!(watch.update(std::slice::from_ref(&switch), true, t0));
    assert!(!watch.update(&[], true, t0), "unplugged");
    assert!(
        watch.update(std::slice::from_ref(&switch), true, t0),
        "plugged in again"
    );
}

#[test]
fn controllers_hidden_while_irori_is_in_the_background_are_no_news() {
    let t0 = Instant::now();
    let xbox = pad(0x045e, 0x0b12, "Xbox Wireless Controller");
    let mut watch = ConnectWatch::default();
    watch.update(std::slice::from_ref(&xbox), true, t0);
    // The window lost focus and the system stopped listing the pad;
    // with focus back it is listed again.
    assert!(!watch.update(&[], false, t0 + Duration::from_secs(1)));
    assert!(!watch.update(
        std::slice::from_ref(&xbox),
        true,
        t0 + Duration::from_secs(60)
    ));
    // After that round trip a new controller still counts.
    let pro = pad(0x057e, 0x2009, "Pro Controller");
    assert!(watch.update(
        &[xbox.clone(), pro.clone()],
        true,
        t0 + Duration::from_secs(61)
    ));
    // One that comes back long after Irori is active again connected
    // anew.
    assert!(!watch.update(
        std::slice::from_ref(&pro),
        false,
        t0 + Duration::from_secs(62)
    ));
    assert!(!watch.update(
        std::slice::from_ref(&pro),
        true,
        t0 + Duration::from_secs(63)
    ));
    let later = t0 + Duration::from_secs(63) + ConnectWatch::RETURN_WAIT + Duration::from_secs(1);
    assert!(watch.update(&[pro, xbox], true, later));
}

#[test]
fn a_long_hold_opens_once_and_a_short_one_is_a_press() {
    let t0 = Instant::now();
    let mut hold = HoldTimer::default();
    assert_eq!(hold.release(0, t0), HoldRelease::NotHeld);
    assert_eq!(hold.deadline(), None);
    hold.press(0, t0, ms(1000));
    assert_eq!(hold.deadline(), Some(t0 + ms(1000)));
    assert_eq!(hold.progress(), Some((t0, ms(1000))));
    assert!(!hold.poll(t0 + ms(999)));
    assert_eq!(
        hold.release(1, t0 + ms(500)),
        HoldRelease::NotHeld,
        "other pad"
    );
    assert_eq!(hold.release(0, t0 + ms(500)), HoldRelease::Tap);
    assert!(!hold.poll(t0 + ms(2000)), "let go");

    hold.press(0, t0, ms(1000));
    assert!(hold.poll(t0 + ms(1000)));
    assert!(!hold.poll(t0 + ms(1500)), "fires once");
    assert_eq!(hold.deadline(), None, "nothing more to wait for");
    assert_eq!(hold.progress(), None);
    assert_eq!(hold.release(0, t0 + ms(3000)), HoldRelease::AfterOpening);

    // The release beat the timer: it completes the hold itself.
    hold.press(2, t0, ms(800));
    assert_eq!(hold.release(2, t0 + ms(900)), HoldRelease::Completed);
}

#[test]
fn a_hold_is_given_up_with_its_controller() {
    let t0 = Instant::now();
    let mut hold = HoldTimer::default();
    hold.press(3, t0, ms(1000));
    assert!(!hold.cancel_device(1));
    assert!(hold.cancel_device(3));
    assert!(!hold.poll(t0 + ms(5000)));
    assert_eq!(hold.release(3, t0 + ms(5000)), HoldRelease::NotHeld);
    hold.press(3, t0, ms(1000));
    hold.press(4, t0 + ms(100), ms(1000));
    assert_eq!(
        hold.release(3, t0 + ms(200)),
        HoldRelease::NotHeld,
        "moved on"
    );
    assert!(hold.cancel());
    assert!(!hold.cancel());
    assert_eq!(
        hold_button(irori_settings_schema::settings::HoldButton::Start),
        Some(PadButton::Start)
    );
    assert_eq!(
        hold_button(irori_settings_schema::settings::HoldButton::Guide),
        None
    );
    assert_eq!(
        hold_button(irori_settings_schema::settings::HoldButton::Off),
        None
    );
}

#[test]
fn xinput_chords_fire_on_rising_edge_while_guide_is_held() {
    let chords = Chords::from_prefs(
        &irori_settings_schema::settings::OverlayPrefs::default(),
        true,
    );
    let mut tracker = XInputChords::default();

    // Without Guide bit, action buttons never trigger chords.
    assert!(
        tracker
            .update(0, XINPUT_RIGHT_SHOULDER | XINPUT_Y, 0, 0, chords)
            .is_empty()
    );
    assert!(tracker.update(0, 0, 0, 0, chords).is_empty());

    // Holding Guide and pressing RB triggers Screenshot once on rising edge.
    assert_eq!(
        tracker.update(0, XINPUT_GUIDE | XINPUT_RIGHT_SHOULDER, 0, 0, chords),
        vec![Chord::Screenshot]
    );
    assert!(
        tracker
            .update(0, XINPUT_GUIDE | XINPUT_RIGHT_SHOULDER, 0, 0, chords)
            .is_empty(),
        "holding RB must not re-fire"
    );

    // Keeping Guide held and pressing Y triggers MarkMoment; D-pad Up/Down steps volume.
    assert_eq!(
        tracker.update(0, XINPUT_GUIDE | XINPUT_Y, 0, 0, chords),
        vec![Chord::MarkMoment]
    );
    assert_eq!(
        tracker.update(0, XINPUT_GUIDE | XINPUT_DPAD_UP, 0, 0, chords),
        vec![Chord::VolumeUp]
    );
    assert!(tracker.update(0, XINPUT_GUIDE, 0, 0, chords).is_empty());
    assert_eq!(
        tracker.update(0, XINPUT_GUIDE | XINPUT_DPAD_UP, 0, 0, chords),
        vec![Chord::VolumeUp],
        "pressing Up again while Guide stays held steps volume again"
    );
    assert_eq!(
        tracker.update(0, XINPUT_GUIDE | XINPUT_DPAD_DOWN, 0, 0, chords),
        vec![Chord::VolumeDown]
    );
}

#[test]
fn a_guide_whose_release_never_came_expires() {
    // Steam (or the system) took Guide's release: Irori saw the press
    // only. A later X must be a plain press, not Guide + X.
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    tap.press(0, t0);
    let later = t0 + GuideTap::STALE + ms(1);
    assert!(!tap.chord(0, later), "X long after: no clip");
    assert!(!tap.chord(0, later + ms(10)), "and none after that either");
    assert!(
        !tap.release(0, later + ms(20)),
        "a late release toggles nothing"
    );
}

#[test]
fn chords_keep_a_held_guide_alive() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    tap.press(0, t0);
    let step = GuideTap::STALE - ms(500);
    assert!(tap.chord(0, t0 + step), "Guide + Up");
    assert!(tap.chord(0, t0 + step * 2), "Up again, still held");
    assert!(
        !tap.chord(0, t0 + step * 3 + ms(600)),
        "then nothing for long"
    );
}

#[test]
fn a_held_guide_goes_with_its_controller() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    tap.press(0, t0);
    tap.press(1, t0);
    tap.forget(0);
    assert!(!tap.chord(0, t0 + ms(10)), "disconnected while held");
    assert!(tap.chord(1, t0 + ms(10)), "the other pad still holds it");
    // Pressed again after reconnecting: a fresh press.
    tap.press(0, t0 + ms(20));
    assert!(tap.release(0, t0 + ms(100)));
}

#[test]
fn device_changes_and_focus_changes_let_go_of_guide() {
    let t0 = Instant::now();
    let mut tap = GuideTap::default();
    // Guide down, another program takes the focus (and the release),
    // focus comes back: the next X is a press.
    tap.press(0, t0);
    tap.press(3, t0);
    tap.reset();
    assert!(!tap.chord(0, t0 + ms(50)));
    assert!(!tap.chord(3, t0 + ms(50)));
    assert!(!tap.release(0, t0 + ms(60)), "its release does nothing");
    // Guide works as before afterwards.
    tap.press(0, t0 + ms(100));
    assert!(tap.chord(0, t0 + ms(150)));
}

#[test]
fn back_and_start_together_count_once_per_press() {
    let mut chord = BackStart::default();
    assert!(!chord.update(0, XINPUT_BACK), "Back alone");
    assert!(chord.update(0, XINPUT_BACK | XINPUT_START), "then Start");
    assert!(
        !chord.update(0, XINPUT_BACK | XINPUT_START | 0x1000),
        "still held, A added"
    );
    assert!(!chord.update(0, XINPUT_START), "Back let go");
    assert!(chord.update(0, XINPUT_BACK | XINPUT_START), "pressed again");
    // Slots are apart: another controller makes its own chord.
    assert!(chord.update(3, XINPUT_BACK | XINPUT_START));
    assert!(!chord.update(1, XINPUT_START));
    assert!(!chord.update(9, XINPUT_BACK | XINPUT_START), "no such slot");
}

#[test]
fn select_start_chord_triggers_in_either_order_and_swallows_releases() {
    let mut chord = SelectStartChord::default();
    // Single tap on Start fires SingleTap on release.
    assert_eq!(chord.update(PadButton::Start, true), SelectStartEvent::None);
    assert_eq!(
        chord.update(PadButton::Start, false),
        SelectStartEvent::SingleTap(PadButton::Start)
    );

    // Select then Start triggers once and swallows both releases.
    assert_eq!(
        chord.update(PadButton::Select, true),
        SelectStartEvent::None
    );
    assert_eq!(
        chord.update(PadButton::Start, true),
        SelectStartEvent::Triggered
    );
    assert_eq!(
        chord.update(PadButton::Start, false),
        SelectStartEvent::SwallowRelease
    );
    assert_eq!(
        chord.update(PadButton::Select, false),
        SelectStartEvent::SwallowRelease
    );

    // Start then Select triggers again cleanly after both were released.
    assert_eq!(chord.update(PadButton::Start, true), SelectStartEvent::None);
    assert_eq!(
        chord.update(PadButton::Select, true),
        SelectStartEvent::Triggered
    );
    assert_eq!(
        chord.update(PadButton::Select, false),
        SelectStartEvent::SwallowRelease
    );
    assert_eq!(
        chord.update(PadButton::Start, false),
        SelectStartEvent::SwallowRelease
    );
}

#[test]
fn chords_follow_the_overlay_settings() {
    use irori_settings_schema::settings::{OverlayChordAction, OverlayPrefs, VolumeChordMode};

    let off = Chords::default();
    let on = Chords {
        clip: Some(PadButton::West),
        screenshot: Some(PadButton::RightShoulder),
        moment: Some(PadButton::North),
        osk: None,
        volume: Some((PadButton::DPadUp, PadButton::DPadDown)),
    };
    assert_eq!(Chord::of(PadButton::West, off), Some(Chord::Clip));
    assert_eq!(Chord::of(PadButton::West, on), Some(Chord::Clip));
    assert_eq!(Chord::of(PadButton::RightShoulder, off), None);
    assert_eq!(
        Chord::of(PadButton::RightShoulder, on),
        Some(Chord::Screenshot)
    );
    assert_eq!(Chord::of(PadButton::DPadUp, on), Some(Chord::VolumeUp));
    assert_eq!(Chord::of(PadButton::DPadDown, on), Some(Chord::VolumeDown));
    assert_eq!(Chord::of(PadButton::DPadUp, off), None);
    assert_eq!(Chord::of(PadButton::South, on), None);
    assert_eq!(Chord::of(PadButton::LeftShoulder, on), None);
    assert_eq!(Chord::of(PadButton::North, on), Some(Chord::MarkMoment));
    assert_eq!(Chord::of(PadButton::North, off), None);

    // Each can be turned off or remapped on its own.
    let mut prefs = OverlayPrefs {
        enabled: true,
        volume_chords: false,
        ..Default::default()
    };
    let shots = Chords {
        clip: Some(PadButton::West),
        screenshot: Some(PadButton::RightShoulder),
        moment: Some(PadButton::North),
        osk: Some(PadButton::LeftShoulder),
        volume: None,
    };
    assert_eq!(Chords::from_prefs(&prefs, true), shots);
    assert_eq!(Chords::from_prefs(&prefs, false), off, "not on this system");

    // Custom button remapping & swap avoidance.
    prefs.set_chord_button(OverlayChordAction::Screenshot, Some("left_shoulder"));
    prefs.set_chord_button(OverlayChordAction::Clip, Some("south"));
    prefs.set_volume_chord_mode(Some(VolumeChordMode::DPadHorizontal));
    let custom = Chords::from_prefs(&prefs, true);
    assert_eq!(
        Chord::of(PadButton::LeftShoulder, custom),
        Some(Chord::Screenshot)
    );
    assert_eq!(Chord::of(PadButton::South, custom), Some(Chord::Clip));
    assert_eq!(
        Chord::of(PadButton::DPadRight, custom),
        Some(Chord::VolumeUp)
    );
    assert_eq!(
        Chord::of(PadButton::DPadLeft, custom),
        Some(Chord::VolumeDown)
    );

    // Disabling individual shortcuts works independently of legacy overlay flag.
    let mut disabled = OverlayPrefs {
        screenshot_chord: false,
        moment_chord: false,
        volume_chords: false,
        ..OverlayPrefs::default()
    };
    assert_eq!(Chords::from_prefs(&disabled, true), off, "shortcuts off");
    disabled.set_chord_button(OverlayChordAction::Clip, None);
    assert_eq!(Chords::from_prefs(&disabled, true).clip, None);
}

#[test]
fn key_echoes_of_controller_presses_are_dropped() {
    use InputSource::{Controller, Keyboard};
    let t0 = Instant::now();
    let mut f = EchoFilter::default();
    assert!(f.accept(Controller, GamepadInput::Confirm, t0));
    assert!(!f.accept(Keyboard, GamepadInput::Confirm, t0 + ms(20)));
    assert!(f.accept(Keyboard, GamepadInput::Back, t0 + ms(30)));
    assert!(!f.accept(Controller, GamepadInput::Back, t0 + ms(40)));
    assert!(f.accept(Controller, GamepadInput::Confirm, t0 + ms(60)));
    assert!(f.accept(Keyboard, GamepadInput::Confirm, t0 + ms(300)));
    assert_eq!(keyboard_equivalent("escape"), Some(GamepadInput::Back));
    assert_eq!(keyboard_equivalent("a"), None);
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn repeat_fires_after_initial_delay_then_every_interval() {
    let t0 = Instant::now();
    let mut r = Repeater::new(ms(300), ms(50));
    assert_eq!(r.press(GamepadInput::Down, t0), GamepadInput::Down);
    assert_eq!(r.deadline(), Some(t0 + ms(300)));
    assert_eq!(r.poll(t0 + ms(299)), None);
    assert_eq!(r.poll(t0 + ms(300)), Some(GamepadInput::Down));
    assert_eq!(r.poll(t0 + ms(320)), None);
    assert_eq!(r.poll(t0 + ms(350)), Some(GamepadInput::Down));
    assert_eq!(r.deadline(), Some(t0 + ms(400)));
}

#[test]
fn repeat_does_not_burst_after_a_stall() {
    let t0 = Instant::now();
    let mut r = Repeater::new(ms(300), ms(50));
    r.press(GamepadInput::Up, t0);
    assert_eq!(r.poll(t0 + ms(1000)), Some(GamepadInput::Up));
    assert_eq!(r.poll(t0 + ms(1001)), None);
    assert_eq!(r.deadline(), Some(t0 + ms(1050)));
}

#[test]
fn release_only_stops_the_held_direction() {
    let t0 = Instant::now();
    let mut r = Repeater::new(ms(300), ms(50));
    r.press(GamepadInput::Left, t0);
    r.press(GamepadInput::Right, t0 + ms(10));
    r.release(GamepadInput::Left);
    assert_eq!(r.held(), Some(GamepadInput::Right));
    r.release(GamepadInput::Right);
    assert_eq!(r.held(), None);
    assert_eq!(r.poll(t0 + ms(2000)), None);
    assert_eq!(r.deadline(), None);
}

#[test]
fn zero_interval_is_clamped() {
    let t0 = Instant::now();
    let mut r = Repeater::new(ms(0), ms(0));
    r.press(GamepadInput::Up, t0);
    assert_eq!(r.poll(t0), Some(GamepadInput::Up));
    assert_eq!(r.poll(t0 + ms(1)), None);
    assert_eq!(r.poll(t0 + MIN_INTERVAL), Some(GamepadInput::Up));
}

#[test]
fn stick_has_hysteresis() {
    let mut x = StickAxis::default();
    assert!(x.update(0.4).is_empty());
    assert_eq!(x.update(0.6), vec![AxisChange::Press(true)]);
    assert!(x.update(0.4).is_empty(), "inside the hysteresis band");
    assert_eq!(x.update(0.2), vec![AxisChange::Release(true)]);
    x.update(0.9);
    assert_eq!(
        x.update(-0.9),
        vec![AxisChange::Release(true), AxisChange::Press(false)]
    );
}

#[test]
fn duplicate_presses_from_a_second_device_are_dropped() {
    let t0 = Instant::now();
    let mut d = Deduper::default();
    assert!(d.accept(GamepadInput::Confirm, 1, t0));
    assert!(!d.accept(GamepadInput::Confirm, 2, t0 + ms(5)));
    assert!(
        d.accept(GamepadInput::Confirm, 1, t0 + ms(10)),
        "same device repeats"
    );
    assert!(d.accept(GamepadInput::Confirm, 2, t0 + ms(100)));
    assert!(d.accept(GamepadInput::Back, 1, t0 + ms(101)));
}

#[test]
fn detects_playstation_5_before_4() {
    assert_eq!(
        ControllerKind::detect(
            Some(0x054c),
            Some(0x0ce6),
            "Sony Interactive Entertainment Wireless Controller"
        ),
        ControllerKind::PlayStation5
    );
    assert_eq!(
        ControllerKind::detect(
            Some(0x054c),
            Some(0x0df2),
            "DualSense Edge Wireless Controller"
        ),
        ControllerKind::PlayStation5
    );
    assert_eq!(
        ControllerKind::detect(Some(0x054c), Some(0x09cc), "Wireless Controller"),
        ControllerKind::PlayStation4
    );
    assert_eq!(
        ControllerKind::detect(None, None, "DualSense Wireless Controller (PS5 DualShock)"),
        ControllerKind::PlayStation5
    );
    assert_eq!(
        ControllerKind::detect(Some(0x057e), Some(0x2009), "Pro Controller"),
        ControllerKind::Nintendo
    );
    assert_eq!(
        ControllerKind::detect(Some(0x28de), Some(0x1205), "Steam Deck"),
        ControllerKind::SteamDeck
    );
    assert_eq!(
        ControllerKind::detect(Some(0x045e), Some(0x0b12), "Xbox Wireless Controller"),
        ControllerKind::Xbox
    );
    assert_eq!(
        ControllerKind::detect(None, None, "8BitDo"),
        ControllerKind::Generic
    );
}

#[test]
fn nintendo_layout_swaps_face_buttons() {
    assert_eq!(
        map_button(PadButton::South, ControllerKind::Xbox),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        map_button(PadButton::East, ControllerKind::Nintendo),
        Some(GamepadInput::Confirm)
    );
    assert_eq!(
        map_button(PadButton::South, ControllerKind::Nintendo),
        Some(GamepadInput::Back)
    );
    assert_eq!(
        map_button(PadButton::North, ControllerKind::PlayStation5),
        Some(GamepadInput::Search)
    );
    assert_eq!(
        map_button(PadButton::Start, ControllerKind::PlayStation5),
        Some(GamepadInput::Menu)
    );
    assert_eq!(
        map_button(PadButton::LeftTrigger, ControllerKind::Xbox),
        Some(GamepadInput::PrevTrigger)
    );
    assert_eq!(
        map_button(PadButton::RightTrigger, ControllerKind::Xbox),
        Some(GamepadInput::NextTrigger)
    );
    assert_eq!(
        ControllerKind::PlayStation5.glyph(GamepadInput::PrevTrigger),
        "L2"
    );
    assert_eq!(ControllerKind::Xbox.glyph(GamepadInput::NextTrigger), "RT");
    assert_eq!(
        ControllerKind::Nintendo.glyph(GamepadInput::PrevTrigger),
        "ZL"
    );
    assert_eq!(
        ControllerKind::PlayStation5.glyph(GamepadInput::Confirm),
        "✕"
    );
}

#[test]
fn profile_key_uses_usb_ids_or_lowercased_name() {
    let with_ids = PadIdentity {
        vendor: Some(0x045e),
        product: Some(0x0b12),
        name: "Xbox Wireless Controller".into(),
    };
    assert_eq!(with_ids.profile_key(), "045e:0b12");

    let by_name = PadIdentity {
        vendor: None,
        product: None,
        name: "  8BitDo Pro 2  ".into(),
    };
    assert_eq!(by_name.profile_key(), "name:8bitdo pro 2");
}

#[test]
fn ignores_wheels_and_sensor_nodes() {
    assert!(is_ignored_device(Some(0x046d), Some(0xc24f), "G29"));
    assert!(is_ignored_device(
        Some(0x054c),
        Some(0x0ce6),
        "DualSense Wireless Controller Motion Sensors"
    ));
    assert!(!is_ignored_device(
        Some(0x054c),
        Some(0x0ce6),
        "DualSense Wireless Controller"
    ));
}

#[test]
fn detects_steam_controller_wired_dongle_and_ble_before_steam_deck() {
    assert_eq!(
        ControllerKind::detect(
            Some(0x28de),
            Some(0x1102),
            "Valve Software Wired Controller"
        ),
        ControllerKind::SteamController
    );
    assert_eq!(
        ControllerKind::detect(Some(0x28de), Some(0x1142), "Wireless Steam Controller"),
        ControllerKind::SteamController
    );
    assert_eq!(
        ControllerKind::detect(Some(0x28de), Some(0x1106), "SteamController"),
        ControllerKind::SteamController
    );
    assert_eq!(
        ControllerKind::detect(Some(0x28de), Some(0x1205), "Steam Deck"),
        ControllerKind::SteamDeck
    );
    assert_eq!(
        ControllerKind::detect(None, None, "Valve Steam Controller"),
        ControllerKind::SteamController
    );
    assert_eq!(
        ControllerKind::SteamController.button_label(PadButton::Select),
        "Back"
    );
    assert_eq!(
        ControllerKind::SteamController.button_label(PadButton::Start),
        "Start"
    );
    assert_eq!(
        ControllerKind::SteamController.button_label(PadButton::Guide),
        "Steam"
    );
    assert_eq!(
        ControllerKind::SteamController.button_label(PadButton::RightStickClick),
        "R-Pad"
    );
}
