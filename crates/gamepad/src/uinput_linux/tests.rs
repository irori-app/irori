use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use super::*;
use crate::grab::{ExternalGrabOwner, InGameInputRouter, InputOwner};
use crate::input::{Chords, VIRTUAL_XBOX_PAD_NAME, is_ignored_device};
use crate::reader::SharedConfig;

#[test]
fn uinput_probe_classifier_handles_available_missing_and_denied() {
    assert_eq!(
        classify_uinput_probe(UINPUT_DEVICE_PATH, true, None),
        UinputStatus::Available
    );
    assert!(UinputStatus::Available.is_available());
    assert!(!UinputStatus::Unsupported.is_available());

    assert_eq!(
        classify_uinput_probe(UINPUT_DEVICE_PATH, false, Some(ErrorKind::NotFound)),
        UinputStatus::MissingDevice
    );
    assert_eq!(
        classify_uinput_probe(UINPUT_DEVICE_PATH, true, Some(ErrorKind::NotFound)),
        UinputStatus::MissingDevice
    );

    match classify_uinput_probe(UINPUT_DEVICE_PATH, true, Some(ErrorKind::PermissionDenied)) {
        UinputStatus::PermissionDenied { path, hint } => {
            assert_eq!(path, UINPUT_DEVICE_PATH);
            assert!(hint.contains("steam-devices"));
            assert!(hint.contains("game-devices-udev"));
            assert!(hint.contains("input"));
        }
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[test]
fn virtual_pad_name_is_ignored_by_physical_reader() {
    assert!(is_ignored_device(
        Some(0x045e),
        Some(0x028e),
        VIRTUAL_XBOX_PAD_NAME
    ));
    assert!(!is_ignored_device(
        Some(0x045e),
        Some(0x028e),
        "Microsoft X-Box 360 pad"
    ));
}

#[test]
fn mapper_applies_game_remap_and_scales_axes_to_xbox360() {
    let mut raw_remap = BTreeMap::new();
    raw_remap.insert("south".to_owned(), "east".to_owned());
    raw_remap.insert("east".to_owned(), "south".to_owned());
    raw_remap.insert("left_shoulder".to_owned(), "west".to_owned());
    let remap = parse_button_remap(&raw_remap);

    let mut mapper = VirtualPadMapper::new(ControllerKind::PlayStation5, HashMap::new(), remap);
    // DualSense stick range 0..=255 and trigger range 0..=255.
    mapper.set_axis_range(ABS_X, 0, 255);
    mapper.set_axis_range(ABS_Y, 0, 255);
    mapper.set_axis_range(ABS_Z, 0, 255);
    mapper.set_axis_range(ABS_RZ, 0, 255);

    // Physical South -> Logical East (Xbox B = BTN_EAST).
    assert_eq!(
        mapper.map_event(EV_KEY, BTN_SOUTH, 1),
        vec![VirtualEvent::new(EV_KEY, BTN_EAST, 1)]
    );
    // Physical LeftShoulder -> Logical West (Xbox X = BTN_NORTH in Linux xpad).
    assert_eq!(
        mapper.map_event(EV_KEY, BTN_TL, 1),
        vec![VirtualEvent::new(EV_KEY, BTN_NORTH, 1)]
    );
    // Physical digital BTN_TL2 is suppressed when analog ABS_Z exists and isn't remapped.
    assert!(mapper.map_event(EV_KEY, BTN_TL2, 1).is_empty());

    // Stick full left/right scaling from 0..=255 -> -32768..=32767.
    assert_eq!(
        mapper.map_event(EV_ABS, ABS_X, 0),
        vec![VirtualEvent::new(EV_ABS, ABS_X, -32768)]
    );
    assert_eq!(
        mapper.map_event(EV_ABS, ABS_X, 255),
        vec![VirtualEvent::new(EV_ABS, ABS_X, 32767)]
    );
    // Analog trigger scaling.
    assert_eq!(
        mapper.map_event(EV_ABS, ABS_RZ, 255),
        vec![VirtualEvent::new(EV_ABS, ABS_RZ, 255)]
    );
    // SYN_REPORT flushes dirty events once.
    assert_eq!(
        mapper.map_event(EV_SYN, SYN_REPORT, 0),
        vec![VirtualEvent::syn()]
    );
    assert!(mapper.map_event(EV_SYN, SYN_REPORT, 0).is_empty());
}

#[test]
fn neutralize_releases_all_held_buttons_and_zeroes_axes_on_overlay_open() {
    let mut mapper = VirtualPadMapper::new(ControllerKind::Xbox, HashMap::new(), HashMap::new());
    mapper.set_axis_range(ABS_X, -32768, 32767);
    mapper.set_axis_range(ABS_Z, 0, 1023);

    let _ = mapper.map_event(EV_KEY, BTN_SOUTH, 1);
    let _ = mapper.map_event(EV_KEY, BTN_TR, 1);
    let _ = mapper.map_event(EV_ABS, ABS_X, 32767);
    let _ = mapper.map_event(EV_ABS, ABS_Z, 1023);
    let _ = mapper.map_event(EV_ABS, ABS_HAT0Y, -1);

    let neutral = mapper.neutralize_events();
    assert!(neutral.contains(&VirtualEvent::new(EV_KEY, BTN_SOUTH, 0)));
    assert!(neutral.contains(&VirtualEvent::new(EV_KEY, BTN_TR, 0)));
    assert!(neutral.contains(&VirtualEvent::new(EV_ABS, ABS_X, 0)));
    assert!(neutral.contains(&VirtualEvent::new(EV_ABS, ABS_Z, 0)));
    assert!(neutral.contains(&VirtualEvent::new(EV_ABS, ABS_HAT0Y, 0)));
    assert_eq!(neutral.last(), Some(&VirtualEvent::syn()));

    // Already neutral -> emits nothing.
    assert!(mapper.neutralize_events().is_empty());
}

#[test]
fn release_physical_buttons_clears_held_select_without_affecting_other_buttons() {
    let mut mapper = VirtualPadMapper::new(ControllerKind::Xbox, HashMap::new(), HashMap::new());
    let _ = mapper.map_event(EV_KEY, BTN_SOUTH, 1);
    let _ = mapper.map_event(EV_KEY, BTN_SELECT, 1);

    let released = mapper.release_physical_buttons(&[PadButton::Select, PadButton::Start]);
    assert_eq!(
        released,
        vec![
            VirtualEvent::new(EV_KEY, BTN_SELECT, 0),
            VirtualEvent::syn()
        ]
    );
    // BTN_SOUTH remains held until explicitly released or neutralized.
    let neutral = mapper.neutralize_events();
    assert_eq!(
        neutral,
        vec![VirtualEvent::new(EV_KEY, BTN_SOUTH, 0), VirtualEvent::syn()]
    );
}

#[test]
fn router_diversion_pauses_virtual_pad_and_neutralizes_across_drawer_and_osk() {
    struct MockVirtualOwner {
        diverted: AtomicBool,
        mapper: Mutex<VirtualPadMapper>,
        emitted: Mutex<Vec<VirtualEvent>>,
    }

    impl ExternalGrabOwner for MockVirtualOwner {
        fn set_overlay_diversion(&self, diverted: bool) {
            self.diverted.store(diverted, Ordering::SeqCst);
            if diverted {
                let neutral = self.mapper.lock().neutralize_events();
                self.emitted.lock().extend(neutral);
            }
        }
    }

    let (tx, _rx) = futures::channel::mpsc::unbounded();
    let shared = Arc::new(SharedConfig::new(
        false,
        300,
        50,
        Chords::default(),
        Arc::new(std::sync::atomic::AtomicU8::new(0)),
    ));
    let router = InGameInputRouter::new(shared, tx);

    let owner = Arc::new(MockVirtualOwner {
        diverted: AtomicBool::new(false),
        mapper: Mutex::new(VirtualPadMapper::new(
            ControllerKind::Xbox,
            HashMap::new(),
            HashMap::new(),
        )),
        emitted: Mutex::new(Vec::new()),
    });
    router.register_external_owner(Arc::clone(&owner) as Arc<dyn ExternalGrabOwner>);

    // While gameplay runs, button press emits to virtual pad.
    let evs = owner.mapper.lock().map_event(EV_KEY, BTN_SOUTH, 1);
    owner.emitted.lock().extend(evs);
    assert!(!owner.diverted.load(Ordering::SeqCst));

    // Opening OverlayDrawer diverts and immediately neutralizes BTN_SOUTH.
    let mut lease = router.acquire(InputOwner::OverlayDrawer);
    assert!(owner.diverted.load(Ordering::SeqCst));
    assert!(
        owner
            .emitted
            .lock()
            .contains(&VirtualEvent::new(EV_KEY, BTN_SOUTH, 0))
    );

    // Atomic transfer Drawer -> LiveOsk keeps diversion active continuously.
    lease.transfer_to(InputOwner::LiveOsk);
    assert!(owner.diverted.load(Ordering::SeqCst));
    assert_eq!(router.active_owner(), Some(InputOwner::LiveOsk));

    // Closing overlay restores virtual pad forwarding.
    drop(lease);
    assert!(!owner.diverted.load(Ordering::SeqCst));
    router.unregister_external_owner();
}

#[cfg(target_os = "linux")]
#[test]
fn select_start_chord_resets_cleanly_and_never_leaves_start_swallowed() {
    use std::collections::BTreeSet;

    use crate::evdev::RawPad;
    use crate::input::{GuideTap, SelectStartChord};
    use crate::reader::Message;

    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let tx = |message| tx.unbounded_send(message).unwrap();
    let shared = SharedConfig::new(
        false,
        300,
        50,
        Chords::default(),
        Arc::new(std::sync::atomic::AtomicU8::new(0)),
    );
    let mut guide = GuideTap::default();
    let mut state = kernel::GameDeviceState {
        kind: ControllerKind::Xbox,
        pad: RawPad::new(ControllerKind::Xbox),
        mapper: VirtualPadMapper::new(ControllerKind::Xbox, HashMap::new(), HashMap::new()),
        select_start: SelectStartChord::default(),
        diverted_keys: BTreeSet::new(),
        swallow_releases: BTreeSet::new(),
        guide_focus: None,
        private_axes: BTreeMap::new(),
    };

    let key = |code: u16, value: i32| VirtualEvent::new(EV_KEY, code, value);

    // First Select + Start chord: Select down forwards to virtual pad, then Start down
    // triggers BackStart and releases Select without leaking Start or arming swallow_releases.
    assert_eq!(
        state.process_game_event(0, key(BTN_SELECT, 1), &mut guide, &shared, tx),
        vec![key(BTN_SELECT, 1)]
    );
    assert_eq!(
        state.process_game_event(0, key(BTN_START, 1), &mut guide, &shared, tx),
        vec![key(BTN_SELECT, 0), VirtualEvent::syn()]
    );
    assert!(matches!(rx.try_recv(), Ok(Message::BackStart)));
    assert!(
        !state.swallow_releases.contains(&BTN_START),
        "BTN_START must not be left in swallow_releases"
    );

    // Releasing Start then Select is cleanly swallowed and resets SelectStartChord.
    assert!(
        state
            .process_game_event(0, key(BTN_START, 0), &mut guide, &shared, tx)
            .is_empty()
    );
    assert!(
        state
            .process_game_event(0, key(BTN_SELECT, 0), &mut guide, &shared, tx)
            .is_empty()
    );

    // Subsequent standalone Start press + release must forward both press and release cleanly.
    assert_eq!(
        state.process_game_event(0, key(BTN_START, 1), &mut guide, &shared, tx),
        vec![key(BTN_START, 1)]
    );
    assert_eq!(
        state.process_game_event(0, key(BTN_START, 0), &mut guide, &shared, tx),
        vec![key(BTN_START, 0)]
    );

    // Second Select + Start chord must trigger again cleanly.
    let _ = state.process_game_event(0, key(BTN_SELECT, 1), &mut guide, &shared, tx);
    let _ = state.process_game_event(0, key(BTN_START, 1), &mut guide, &shared, tx);
    assert!(matches!(rx.try_recv(), Ok(Message::BackStart)));
    assert!(
        state
            .process_game_event(0, key(BTN_START, 0), &mut guide, &shared, tx)
            .is_empty()
    );
    assert!(
        state
            .process_game_event(0, key(BTN_SELECT, 0), &mut guide, &shared, tx)
            .is_empty()
    );

    // Guide press + release never leaks BTN_MODE to the game and emits a Guide tap.
    assert!(
        state
            .process_game_event(0, key(BTN_MODE, 1), &mut guide, &shared, tx)
            .is_empty()
    );
    assert!(
        state
            .process_game_event(0, key(BTN_MODE, 0), &mut guide, &shared, tx)
            .is_empty()
    );
    assert!(matches!(
        rx.try_recv(),
        Ok(Message::Input {
            input: crate::GamepadInput::Guide,
            ..
        })
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn guide_rb_is_consumed_once_even_if_the_virtual_pad_sees_repeats() {
    use crate::input::{Chord, GuideTap};
    use crate::reader::Message;
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let tx = |message| tx.unbounded_send(message).unwrap();
    let shared = SharedConfig::new(
        false,
        300,
        50,
        Chords {
            screenshot: Some(PadButton::RightShoulder),
            ..Chords::default()
        },
        Arc::new(std::sync::atomic::AtomicU8::new(0)),
    );
    let mut guide = GuideTap::default();
    let mut state = game_state();
    for (code, value) in [
        (BTN_MODE, 1),
        (BTN_TR, 1),
        (BTN_TR, 2),
        (BTN_TR, 1),
        (BTN_MODE, 0),
        (BTN_TR, 0),
    ] {
        let outgoing = state.process_game_event(
            0,
            VirtualEvent::new(EV_KEY, code, value),
            &mut guide,
            &shared,
            tx,
        );
        assert!(outgoing.is_empty(), "RB must not attack: {outgoing:?}");
    }
    assert!(matches!(
        rx.try_recv(),
        Ok(Message::Chord(Chord::Screenshot))
    ));
    assert!(rx.try_recv().is_err(), "no second screenshot or drawer");
}

#[cfg(target_os = "linux")]
fn game_state() -> kernel::GameDeviceState {
    kernel::GameDeviceState {
        kind: ControllerKind::Xbox,
        pad: crate::evdev::RawPad::new(ControllerKind::Xbox),
        mapper: VirtualPadMapper::new(ControllerKind::Xbox, HashMap::new(), HashMap::new()),
        select_start: Default::default(),
        diverted_keys: Default::default(),
        swallow_releases: Default::default(),
        guide_focus: None,
        private_axes: BTreeMap::new(),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn virtual_pad_volume_steps_and_dual_trigger_never_press_remapped_attack() {
    use crate::input::{Chord, GuideTap};
    use crate::reader::Message;
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let tx = |message| tx.unbounded_send(message).unwrap();
    let shared = SharedConfig::new(
        false,
        300,
        50,
        Chords {
            screenshot: Some(PadButton::RightTrigger),
            volume: Some((PadButton::DPadUp, PadButton::DPadDown)),
            ..Chords::default()
        },
        Arc::new(std::sync::atomic::AtomicU8::new(0)),
    );
    shared.set_guide_in_game(true);
    let mut guide = GuideTap::default();
    let mut state = game_state();
    state.mapper.set_axis_range(ABS_RZ, 0, 255);
    state
        .mapper
        .remap
        .insert(PadButton::RightTrigger, PadButton::South);
    for (kind, code, value) in [
        (EV_KEY, BTN_MODE, 1),
        (EV_ABS, ABS_HAT0Y, -1),
        (EV_ABS, ABS_HAT0Y, -1),
        (EV_ABS, ABS_HAT0Y, 0),
        (EV_ABS, ABS_HAT0Y, -1),
        (EV_ABS, ABS_HAT0Y, 0),
        (EV_KEY, BTN_TR2, 1),
        (EV_ABS, ABS_RZ, 12),
        (EV_ABS, ABS_RZ, 129),
        (EV_ABS, ABS_RZ, 255),
        (EV_KEY, BTN_MODE, 0),
        (EV_ABS, ABS_RZ, 0),
        (EV_KEY, BTN_TR2, 0),
    ] {
        let events = state.process_game_event(
            1,
            VirtualEvent::new(kind, code, value),
            &mut guide,
            &shared,
            tx,
        );
        assert!(
            events.iter().all(|e| e.value == 0),
            "attack leaked: {events:?}"
        );
    }
    let mut actions = Vec::new();
    while let Ok(message) = rx.try_recv() {
        let Message::InGameGuide {
            chord: Some(action),
            focus,
            ..
        } = message
        else {
            panic!("unexpected tap")
        };
        assert_eq!(focus, shared.focus_changes.load(Ordering::Acquire));
        actions.push(action);
    }
    assert_eq!(
        actions,
        [Chord::VolumeUp, Chord::VolumeUp, Chord::Screenshot]
    );
    // A lost release or a closed drawer must not disarm the next A press.
    assert_eq!(state.pad.event(EV_KEY, BTN_SOUTH, 1).len(), 1);
    state.reset_edges();
    assert_eq!(state.pad.event(EV_KEY, BTN_SOUTH, 1).len(), 1);
}
