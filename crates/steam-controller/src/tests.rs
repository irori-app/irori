use crate::ble::{BleChunkHeader, decode_ble_report};
use crate::config::{load_config_from, save_config_to};
use crate::focus_policy::{ControllerMode, FocusEvent, FocusPolicy};
use crate::gyro::{GyroActivation, GyroConfig, GyroProcessor, GyroTarget};
use crate::ids::{
    BLE_REPORT_ID, PID_BLE, PID_DONGLE, PID_WIRED, TransportKind, VALVE_VID,
    is_steam_controller_vid_pid, transport_for_vid_pid,
};
use crate::mapper::SteamControllerMapper;
use crate::profile::{
    DesktopSwitchMode, PaddleBinding, PresetId, SteamControllerConfig, builtin_profile,
};
use crate::protocol::{
    FEATURE_REPORT_LEN, HapticPad, HapticPulse, ID_CLEAR_DIGITAL_MAPPINGS,
    ID_SET_DEFAULT_DIGITAL_MAPPINGS, ID_SET_SETTINGS_VALUES, ID_TRIGGER_HAPTIC_PULSE,
    INPUT_REPORT_LEN, ImuFlags, InputPacket, PTID_HOTPLUG, PTID_IDLE, PTID_STATE_DATA,
    SETTING_IMU_MODE, SETTING_RIGHT_TRACKPAD_MODE, TRACKPAD_MODE_LIZARD_MOUSE, TRACKPAD_MODE_RAW,
    decode_input_report, encode_haptic_pulse, encode_imu_mode, encode_lizard_disable_batch,
    encode_lizard_enable_batch,
};
use crate::state::{Buttons, SteamControllerState, battery_percent_from_mv};
use crate::trackpad::{TrackpadConfig, TrackpadMode, TrackpadProcessor};

struct WiredFixture {
    seq: u32,
    buttons: [u8; 3],
    triggers: [u8; 2],
    left: (i16, i16),
    right: (i16, i16),
    accel: [i16; 3],
    gyro: [i16; 3],
}

fn build_wired_state_packet(f: &WiredFixture) -> [u8; INPUT_REPORT_LEN] {
    let mut buf = [0u8; INPUT_REPORT_LEN];
    buf[0] = 0x01;
    buf[1] = 0x00;
    buf[2] = PTID_STATE_DATA;
    buf[3] = 0x3c;
    buf[4..8].copy_from_slice(&f.seq.to_le_bytes());
    buf[8] = f.buttons[0];
    buf[9] = f.buttons[1];
    buf[10] = f.buttons[2];
    buf[11] = f.triggers[0];
    buf[12] = f.triggers[1];
    buf[16..18].copy_from_slice(&f.left.0.to_le_bytes());
    buf[18..20].copy_from_slice(&f.left.1.to_le_bytes());
    buf[20..22].copy_from_slice(&f.right.0.to_le_bytes());
    buf[22..24].copy_from_slice(&f.right.1.to_le_bytes());
    buf[28..30].copy_from_slice(&f.accel[0].to_le_bytes());
    buf[30..32].copy_from_slice(&f.accel[1].to_le_bytes());
    buf[32..34].copy_from_slice(&f.accel[2].to_le_bytes());
    buf[34..36].copy_from_slice(&f.gyro[0].to_le_bytes());
    buf[36..38].copy_from_slice(&f.gyro[1].to_le_bytes());
    buf[38..40].copy_from_slice(&f.gyro[2].to_le_bytes());
    buf
}

#[test]
fn identifies_all_three_steam_controller_transports_and_interfaces() {
    assert_eq!(
        transport_for_vid_pid(VALVE_VID, PID_WIRED),
        Some(TransportKind::WiredUsb)
    );
    assert_eq!(
        transport_for_vid_pid(VALVE_VID, PID_DONGLE),
        Some(TransportKind::WirelessDongle)
    );
    assert_eq!(
        transport_for_vid_pid(VALVE_VID, PID_BLE),
        Some(TransportKind::BluetoothLe)
    );
    // Steam Deck (0x1205) and Steam Virtual Gamepad (0x11ff) are NOT Steam Controllers.
    assert!(!is_steam_controller_vid_pid(VALVE_VID, 0x1205));
    assert!(!is_steam_controller_vid_pid(VALVE_VID, 0x11ff));
    assert!(!is_steam_controller_vid_pid(0x045e, PID_WIRED));

    assert!(TransportKind::WiredUsb.matches_usb_interface(Some(2)));
    assert!(!TransportKind::WiredUsb.matches_usb_interface(Some(0)));
    assert!(TransportKind::WirelessDongle.matches_usb_interface(Some(1)));
    assert!(TransportKind::WirelessDongle.matches_usb_interface(Some(4)));
    assert!(!TransportKind::WirelessDongle.matches_usb_interface(Some(0)));
    assert!(TransportKind::BluetoothLe.matches_usb_interface(None));
}

#[test]
fn decodes_wired_and_dongle_state_hotplug_and_battery_reports() {
    let prev = SteamControllerState::default();
    // A + LeftGrip + RightGrip + RightPadTouch
    let pkt = build_wired_state_packet(&WiredFixture {
        seq: 42,
        buttons: [0x80, 0x80, 0x01 | 0x10],
        triggers: [120, 255],
        left: (12_000, -8_000),
        right: (4_000, 6_000),
        accel: [0, 0, 16_384],
        gyro: [164, 0, -328],
    });
    let Some(InputPacket::State(st)) = decode_input_report(&pkt, &prev) else {
        panic!("expected state packet");
    };
    assert_eq!(st.packet_seq, 42);
    assert!(st.buttons.contains(Buttons::A));
    assert!(st.buttons.contains(Buttons::LEFT_GRIP));
    assert!(st.buttons.contains(Buttons::RIGHT_GRIP));
    assert!(st.buttons.right_pad_touched());
    assert!(!st.buttons.left_pad_touched());
    assert_eq!(st.left_trigger, 120);
    assert_eq!(st.right_trigger, 255);
    assert_eq!(st.stick, (12_000, -8_000));
    assert_eq!(st.right_pad, (4_000, 6_000));
    assert!(st.imu.valid);
    assert!((st.imu.accel_g[2] - 1.0).abs() < 0.01);
    assert!((st.imu.gyro_dps[2] - (-20.0)).abs() < 0.2);

    // 65-byte report with leading 0x00 HID report ID also decodes identically.
    let mut with_id = [0u8; FEATURE_REPORT_LEN];
    with_id[1..].copy_from_slice(&pkt);
    assert_eq!(
        decode_input_report(&with_id, &prev),
        Some(InputPacket::State(st))
    );

    // Wireless dongle hotplug connect / disconnect packets.
    let mut hotplug = [0u8; INPUT_REPORT_LEN];
    hotplug[0] = 0x01;
    hotplug[2] = PTID_HOTPLUG;
    hotplug[4] = 0x02;
    assert_eq!(
        decode_input_report(&hotplug, &st),
        Some(InputPacket::Hotplug { connected: true })
    );
    hotplug[4] = 0x01;
    assert_eq!(
        decode_input_report(&hotplug, &st),
        Some(InputPacket::Hotplug { connected: false })
    );

    // Wireless idle battery packet (2500 mV -> 50%).
    let mut idle = [0u8; INPUT_REPORT_LEN];
    idle[0] = 0x01;
    idle[2] = PTID_IDLE;
    idle[12..14].copy_from_slice(&2_500u16.to_le_bytes());
    assert_eq!(
        decode_input_report(&idle, &st),
        Some(InputPacket::Idle {
            battery_mv: 2_500,
            battery_percent: 50
        })
    );
    assert_eq!(battery_percent_from_mv(1_800), 0);
    assert_eq!(battery_percent_from_mv(3_200), 100);
}

#[test]
fn decodes_ble_multi_chunk_reports_and_rejects_truncated_packets() {
    let prev = SteamControllerState::default();
    let header: u16 = BleChunkHeader::BUTTONS
        | BleChunkHeader::TRIGGERS
        | BleChunkHeader::RIGHT_PAD
        | BleChunkHeader::BATTERY;
    let mut raw = vec![BLE_REPORT_ID];
    raw.extend_from_slice(&header.to_le_bytes());
    raw.extend_from_slice(&[0x40, 0x20, 0x10]); // X + Steam + RightPadTouch
    raw.extend_from_slice(&[64, 192]); // LT, RT
    raw.extend_from_slice(&(-1200i16).to_le_bytes());
    raw.extend_from_slice(&3400i16.to_le_bytes());
    raw.extend_from_slice(&2800u16.to_le_bytes());

    let (parsed_hdr, state) = decode_ble_report(&raw, &prev).expect("valid BLE packet");
    assert!(parsed_hdr.has(BleChunkHeader::BUTTONS));
    assert!(state.buttons.contains(Buttons::X));
    assert!(state.buttons.contains(Buttons::STEAM));
    assert!(state.buttons.right_pad_touched());
    assert_eq!(state.left_trigger, 64);
    assert_eq!(state.right_trigger, 192);
    assert_eq!(state.right_pad, (-1200, 3400));
    assert_eq!(state.battery_mv, Some(2800));
    assert_eq!(state.battery_percent, Some(80));

    // Subsequent IMU-only BLE chunk preserves buttons and pad coordinates.
    let imu_hdr: u16 = BleChunkHeader::IMU_GYRO;
    let mut imu_pkt = vec![BLE_REPORT_ID];
    imu_pkt.extend_from_slice(&imu_hdr.to_le_bytes());
    imu_pkt.extend_from_slice(&0i16.to_le_bytes());
    imu_pkt.extend_from_slice(&0i16.to_le_bytes());
    imu_pkt.extend_from_slice(&164i16.to_le_bytes());
    let (_, after_imu) = decode_ble_report(&imu_pkt, &state).expect("IMU chunk");
    assert!(after_imu.buttons.contains(Buttons::X));
    assert!(after_imu.imu.valid);
    assert!((after_imu.imu.gyro_dps[2] - 10.0).abs() < 0.2);

    // Truncated packets return None safely without panicking.
    assert!(decode_ble_report(&[], &prev).is_none());
    assert!(decode_ble_report(&[BLE_REPORT_ID, 0x10], &prev).is_none());
    assert!(decode_ble_report(&raw[..raw.len() - 1], &prev).is_none());
    assert!(decode_input_report(&[0x01, 0x00, PTID_STATE_DATA], &prev).is_none());
}

#[test]
fn encodes_lizard_mode_imu_and_haptic_feature_reports() {
    let [clear, cfg_raw] = encode_lizard_disable_batch(ImuFlags::ACCEL_AND_GYRO);
    assert_eq!(clear[0], 0x00);
    assert_eq!(clear[1], ID_CLEAR_DIGITAL_MAPPINGS);
    assert_eq!(clear[2], 0);
    assert_eq!(cfg_raw[1], ID_SET_SETTINGS_VALUES);
    assert_eq!(cfg_raw[2], 15);
    assert_eq!(cfg_raw[6], SETTING_RIGHT_TRACKPAD_MODE);
    assert_eq!(
        u16::from_le_bytes([cfg_raw[7], cfg_raw[8]]),
        TRACKPAD_MODE_RAW
    );
    assert_eq!(cfg_raw[15], SETTING_IMU_MODE);
    assert_eq!(
        u16::from_le_bytes([cfg_raw[16], cfg_raw[17]]),
        ImuFlags::ACCEL_AND_GYRO.raw()
    );

    let [restore, cfg_lizard] = encode_lizard_enable_batch();
    assert_eq!(restore[1], ID_SET_DEFAULT_DIGITAL_MAPPINGS);
    assert_eq!(cfg_lizard[6], SETTING_RIGHT_TRACKPAD_MODE);
    assert_eq!(
        u16::from_le_bytes([cfg_lizard[7], cfg_lizard[8]]),
        TRACKPAD_MODE_LIZARD_MOUSE
    );

    let imu_off = encode_imu_mode(ImuFlags::OFF);
    assert_eq!(imu_off[1], ID_SET_SETTINGS_VALUES);
    assert_eq!(imu_off[2], 3);
    assert_eq!(imu_off[3], SETTING_IMU_MODE);
    assert_eq!(u16::from_le_bytes([imu_off[4], imu_off[5]]), 0);

    let haptic = encode_haptic_pulse(HapticPulse::confirm(HapticPad::Left));
    assert_eq!(haptic[1], ID_TRIGGER_HAPTIC_PULSE);
    assert_eq!(haptic[2], 7);
    assert_eq!(haptic[3], HapticPad::Left as u8);
    assert_eq!(u16::from_le_bytes([haptic[4], haptic[5]]), 320);
    assert_eq!(u16::from_le_bytes([haptic[8], haptic[9]]), 2);
}

#[test]
fn trackpad_trackball_coasts_decays_and_emits_haptic_ticks() {
    let mut tp = TrackpadProcessor::new(HapticPad::Right);
    let cfg = TrackpadConfig {
        mode: TrackpadMode::Trackball,
        sensitivity: 1.5,
        trackball_friction: 0.25,
        haptics_enabled: true,
        ..TrackpadConfig::default()
    };

    // Initial touch lands at center.
    let first = tp.update(true, false, (0, 0), &cfg, 0.01);
    assert_eq!(first.mouse_delta, (0.0, 0.0));

    // Flick right across pad.
    let mut haptic_count = 0usize;
    let mut moved_x = 0.0f32;
    for step in 1..=5 {
        let out = tp.update(true, false, (step * 4_000, 0), &cfg, 0.01);
        moved_x += out.mouse_delta.0;
        if out.haptic.is_some() {
            haptic_count += 1;
        }
    }
    assert!(moved_x > 50.0, "expected positive right swipe: {moved_x}");
    assert!(haptic_count >= 1, "expected haptic ticks during swipe");

    // Release finger: trackball coasts with strictly decaying speed.
    let mut prev_vx = tp.velocity().0;
    assert!(prev_vx > 100.0);
    let mut coast_dx = 0.0f32;
    for _ in 0..220 {
        let out = tp.update(false, false, (0, 0), &cfg, 0.016);
        coast_dx += out.mouse_delta.0;
        let cur_vx = tp.velocity().0;
        assert!(cur_vx <= prev_vx + 0.001);
        prev_vx = cur_vx;
    }
    assert!(coast_dx > 10.0, "expected coasting travel after flick");
    assert!(!tp.is_spinning(), "trackball should settle to rest");
}

#[test]
fn gyro_processor_gates_on_activation_and_forwards_dsu() {
    let mut gyro = GyroProcessor::default();
    let cfg = GyroConfig {
        target: GyroTarget::RelativeMouse,
        activation: GyroActivation::RightPadTouch,
        sensitivity: 1.0,
        deadzone_dps: 2.0,
        invert_x: false,
        invert_y: false,
    };
    let mut state = SteamControllerState::default();
    state.imu.valid = true;
    state.imu.gyro_dps = [10.0, 0.0, -30.0];

    // Not touching right pad -> mouse output stays zero, but DSU sample forwards when subscribed.
    let inactive = gyro.update(&state, &cfg, 0.01, true);
    assert!(!inactive.active);
    assert_eq!(inactive.mouse_delta, (0.0, 0.0));
    assert!(inactive.dsu_sample.is_some());

    // Touch right pad -> gyro aims mouse.
    state.buttons = state.buttons.with(Buttons::RIGHT_PAD_TOUCH, true);
    let active = gyro.update(&state, &cfg, 0.01, false);
    assert!(active.active);
    assert!(active.mouse_delta.0 > 0.0);
    assert!(active.mouse_delta.1 < 0.0);
}

#[test]
fn mapper_handles_rear_grips_and_desktop_toggle_chord() {
    let mut mapper = SteamControllerMapper::new();
    let mut profile = builtin_profile(PresetId::ShooterTrackballGyro);
    profile.left_grip = PaddleBinding::South;
    profile.right_grip = PaddleBinding::MouseRight;

    let state = SteamControllerState {
        buttons: Buttons::default()
            .with(Buttons::LEFT_GRIP, true)
            .with(Buttons::RIGHT_GRIP, true)
            .with(Buttons::STEAM, true)
            .with(Buttons::RIGHT_PAD_CLICK, true),
        ..SteamControllerState::default()
    };

    let out = mapper.update(&state, &profile, 0.01, false);
    assert!(out.pad.south);
    assert!(out.mouse.right);
    assert!(out.desktop_toggle_chord);
    assert!(!out.pad.guide, "chord suppresses standalone Guide press");

    // Holding chord does not re-trigger on the next frame.
    let out2 = mapper.update(&state, &profile, 0.01, false);
    assert!(!out2.desktop_toggle_chord);
}

#[test]
fn focus_policy_restores_lizard_mode_on_blur_exit_and_shutdown() {
    let mut policy = FocusPolicy::new(DesktopSwitchMode::HardwareLizard);
    assert_eq!(policy.mode(), ControllerMode::HardwareLizard);

    let t1 = policy.handle(FocusEvent::GameStarted);
    assert_eq!(t1.next, ControllerMode::InGame);
    assert!(t1.disable_hardware_lizard);

    // Alt-Tab to browser immediately re-enables hardware lizard mode and neutralizes pad.
    let t2 = policy.handle(FocusEvent::GameFocusLost);
    assert_eq!(t2.next, ControllerMode::HardwareLizard);
    assert!(t2.enable_hardware_lizard);
    assert!(t2.neutralize_virtual_outputs);

    // Returning to game disables lizard mode again.
    let t3 = policy.handle(FocusEvent::GameFocusGained);
    assert_eq!(t3.next, ControllerMode::InGame);
    assert!(t3.disable_hardware_lizard);

    // Opening overlay diverts input without re-enabling lizard mode.
    let t4 = policy.handle(FocusEvent::OverlayLeaseAcquired);
    assert_eq!(t4.next, ControllerMode::OverlayDiverted);
    assert!(t4.neutralize_virtual_outputs);
    assert!(!t4.enable_hardware_lizard);

    let t5 = policy.handle(FocusEvent::OverlayLeaseReleased);
    assert_eq!(t5.next, ControllerMode::InGame);

    // User chord toggle switches to desktop mode while game keeps running.
    let t6 = policy.handle(FocusEvent::UserChordToggle);
    assert_eq!(t6.next, ControllerMode::HardwareLizard);
    assert!(t6.enable_hardware_lizard);

    let t7 = policy.handle(FocusEvent::UserChordToggle);
    assert_eq!(t7.next, ControllerMode::InGame);

    // Game exit restores lizard mode.
    let t8 = policy.handle(FocusEvent::GameExited);
    assert_eq!(t8.next, ControllerMode::HardwareLizard);
    assert!(t8.enable_hardware_lizard);

    // Shutdown always guarantees lizard mode restore even from VirtualTrackballMouse.
    policy.set_desktop_mode(DesktopSwitchMode::VirtualTrackballMouse);
    assert_eq!(policy.mode(), ControllerMode::DesktopVirtualMouse);
    let t9 = policy.handle(FocusEvent::Shutdown);
    assert_eq!(t9.next, ControllerMode::HardwareLizard);
    assert!(t9.enable_hardware_lizard);

    // Starting with VirtualTrackballMouse enters DesktopVirtualMouse immediately.
    let mut vm_policy = FocusPolicy::new(DesktopSwitchMode::VirtualTrackballMouse);
    assert_eq!(vm_policy.mode(), ControllerMode::DesktopVirtualMouse);
    let vm_start = vm_policy.handle(FocusEvent::GameStarted);
    assert_eq!(vm_start.next, ControllerMode::InGame);
    assert!(vm_start.neutralize_virtual_outputs);
    let vm_chord = vm_policy.handle(FocusEvent::UserChordToggle);
    assert_eq!(vm_chord.next, ControllerMode::DesktopVirtualMouse);
    assert!(vm_chord.neutralize_virtual_outputs);
    let vm_back = vm_policy.handle(FocusEvent::UserChordToggle);
    assert_eq!(vm_back.next, ControllerMode::InGame);
    assert!(vm_back.neutralize_virtual_outputs);
}

#[test]
fn imu_flag_bitmask_matches_valve_setting_register() {
    assert_eq!(ImuFlags::OFF.raw(), 0x0000);
    assert_eq!(ImuFlags::QUAT.raw(), 0x0004);
    assert_eq!(ImuFlags::ACCEL.raw(), 0x0008);
    assert_eq!(ImuFlags::GYRO.raw(), 0x0010);
    assert_eq!(
        ImuFlags::ACCEL.raw() | ImuFlags::GYRO.raw(),
        ImuFlags::ACCEL_AND_GYRO.raw()
    );
    assert_eq!(
        ImuFlags::QUAT.raw() | ImuFlags::ACCEL_AND_GYRO.raw(),
        ImuFlags::FULL_6DOF_QUAT.raw()
    );
}

#[test]
fn config_persists_atomically_and_resolves_per_game_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("steam-controller.json");

    let mut cfg = SteamControllerConfig::default();
    assert!(!cfg.native_enabled);
    cfg.native_enabled = true;
    cfg.desktop_switch_mode = DesktopSwitchMode::VirtualTrackballMouse;
    cfg.select_preset(PresetId::ShooterTrackballGyro);
    cfg.game_profiles.insert(
        "steam:400".to_owned(),
        PresetId::GamepadDualStick.id().to_owned(),
    );

    save_config_to(&path, &cfg).unwrap();
    let loaded = load_config_from(&path);
    assert_eq!(loaded, cfg);

    assert_eq!(
        loaded.resolve_profile(Some("steam:400")).id,
        PresetId::GamepadDualStick.id()
    );
    assert_eq!(
        loaded.resolve_profile(Some("gog:999")).id,
        PresetId::ShooterTrackballGyro.id()
    );
    assert_eq!(
        loaded.resolve_profile(None).id,
        PresetId::ShooterTrackballGyro.id()
    );
}

#[test]
fn haptic_batch_stores_up_to_two_pulses_inline_without_heap_alloc() {
    let mut batch = crate::HapticBatch::default();
    assert!(batch.is_empty());
    assert_eq!(batch.len(), 0);
    assert_eq!(batch.iter().count(), 0);

    let left = HapticPulse::confirm(HapticPad::Left);
    let right = HapticPulse::confirm(HapticPad::Right);
    batch.push(left);
    batch.push(right);
    assert!(!batch.is_empty());
    assert_eq!(batch.len(), 2);

    let collected: Vec<HapticPulse> = (&batch).into_iter().copied().collect();
    assert_eq!(collected, vec![left, right]);

    // Pushing beyond 2 is ignored safely without panicking.
    batch.push(left);
    assert_eq!(batch.len(), 2);
}
