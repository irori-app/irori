use std::time::UNIX_EPOCH;

use super::super::ConnectionKind;
use super::*;

#[test]
fn only_unmapped_xpad_pads_swap_their_top_and_left_buttons() {
    assert!(swaps_north_west(true, Some("xpad")));
    // SDL's database already maps the pad.
    assert!(!swaps_north_west(false, Some("xpad")));
    // Other drivers report positions as the kernel names them.
    assert!(!swaps_north_west(true, Some("playstation")));
    assert!(!swaps_north_west(true, Some("nintendo")));
    assert!(!swaps_north_west(true, None));
}

#[test]
fn a_swapped_pad_reads_x_on_the_left_and_y_on_top() {
    assert_eq!(face_fix(PadButton::North, true), PadButton::West);
    assert_eq!(face_fix(PadButton::West, true), PadButton::North);
    assert_eq!(face_fix(PadButton::South, true), PadButton::South);
    assert_eq!(face_fix(PadButton::East, true), PadButton::East);
    assert_eq!(face_fix(PadButton::North, false), PadButton::North);
    assert_eq!(face_fix(PadButton::West, false), PadButton::West);
}

#[test]
fn detects_bluetooth_wireless_24ghz_and_wired_connections() {
    // Bluetooth via Linux BUS_BLUETOOTH or SDL GUID header "0500".
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_BLUETOOTH),
            has_bluetooth_addr: false,
            driver: Some("hid-playstation"),
            name: "DualSense Wireless Controller",
            usb_product: None,
            vendor: Some(0x054c),
            product: Some(0x0ce6),
            sdl_guid: None,
            battery: Battery::Discharging(80),
        }),
        ConnectionKind::Bluetooth
    );
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: None,
            has_bluetooth_addr: false,
            driver: None,
            name: "Xbox Wireless Controller",
            usb_product: None,
            vendor: Some(0x045e),
            product: Some(0x0b13),
            sdl_guid: Some("050000005e040000130b000009050000"),
            battery: Battery::Discharging(65),
        }),
        ConnectionKind::Bluetooth
    );

    // 2.4 GHz via xone_dongle driver, known VID:PID, marker, or discharging on USB.
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("xone_dongle"),
            name: "Xbox Wireless Controller",
            usb_product: None,
            vendor: Some(0x045e),
            product: Some(0x0b12),
            sdl_guid: None,
            battery: Battery::Full,
        }),
        ConnectionKind::Wireless24GHz
    );
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("xpad"),
            name: "8BitDo Ultimate 2.4G Wireless Controller",
            usb_product: None,
            vendor: Some(0x2dc8),
            product: Some(0x3106),
            sdl_guid: None,
            battery: Battery::Unknown,
        }),
        ConnectionKind::Wireless24GHz
    );
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("hid-generic"),
            name: "GuliKit Controller",
            usb_product: Some("GuliKit Wireless Adapter"),
            vendor: Some(0x1234),
            product: Some(0x5678),
            sdl_guid: None,
            battery: Battery::Unknown,
        }),
        ConnectionKind::Wireless24GHz
    );
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("xpad"),
            name: "Generic Pad",
            usb_product: None,
            vendor: Some(0x1234),
            product: Some(0x5678),
            sdl_guid: None,
            battery: Battery::Discharging(50),
        }),
        ConnectionKind::Wireless24GHz
    );

    // Wired USB (including DualSense charging on a USB cable).
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("hid-playstation"),
            name: "DualSense Wireless Controller",
            usb_product: Some("DualSense Wireless Controller"),
            vendor: Some(0x054c),
            product: Some(0x0ce6),
            sdl_guid: None,
            battery: Battery::Charging(40),
        }),
        ConnectionKind::Wired
    );
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(BUS_USB),
            has_bluetooth_addr: false,
            driver: Some("xpad"),
            name: "Microsoft Xbox Series S|X Controller",
            usb_product: None,
            vendor: Some(0x045e),
            product: Some(0x0b12),
            sdl_guid: None,
            battery: Battery::Wired,
        }),
        ConnectionKind::Wired
    );

    // Virtual devices stay Unknown.
    assert_eq!(
        detect_connection_kind(&ConnectionProbe {
            bus_type: Some(0x0006),
            has_bluetooth_addr: false,
            driver: None,
            name: "Virtual Gamepad",
            usb_product: None,
            vendor: None,
            product: None,
            sdl_guid: None,
            battery: Battery::Unknown,
        }),
        ConnectionKind::Unknown
    );
}

#[test]
fn stick_sample_batch_coalesces_same_timestamp_xy_without_phantom_spike() {
    let mut batch = StickSampleBatch::default();
    let mut left = [0.0; CIRCULARITY_SECTORS];
    let mut right = [0.0; CIRCULARITY_SECTORS];
    let t1 = UNIX_EPOCH + Duration::from_millis(100);
    let t2 = UNIX_EPOCH + Duration::from_millis(102);

    // Simulated evdev SYN_REPORT at t1: ABS_X updates to 0.707 while ABS_Y is
    // still 1.0 (phantom radius 1.225), then ABS_Y updates to 0.707 at the
    // same timestamp (true unit radius 1.0).
    batch.push(0, t1, (0.707, 1.0), (0.0, 0.0), &mut left, &mut right);
    batch.push(0, t1, (0.707, 0.707), (0.0, 0.0), &mut left, &mut right);

    // Next hardware packet at t2 (2ms later) commits t1's true (0.707, 0.707)
    // and buffers t2's (1.0, 0.0).
    batch.push(0, t2, (1.0, 0.0), (0.0, 0.0), &mut left, &mut right);
    batch.flush(&mut left, &mut right);

    let peak = left.iter().copied().fold(0.0f32, f32::max);
    assert!(
        peak <= 1.01,
        "same-timestamp split X/Y must not create phantom >1.0 spike, got {peak}"
    );
    // Both t1 (~45°) and t2 (0°) packets were recorded.
    let sampled = left.iter().filter(|&&r| r >= 0.95).count();
    assert_eq!(sampled, 2, "expected both distinct packets to be recorded");
}

#[test]
fn mode_button_maps_to_guide_and_telemetry_bit() {
    assert_eq!(pad_button(Button::Mode), Some(PadButton::Guide));
    let bit = super::super::telemetry::button_bit(PadButton::Guide);
    assert_ne!(bit, 0, "Guide must have a non-zero telemetry mask bit");
    let snap = LivePadSnapshot {
        pressed_mask: bit,
        ..LivePadSnapshot::default()
    };
    assert!(snap.is_pressed(PadButton::Guide));
    assert!(!snap.is_pressed(PadButton::Start));
}

#[test]
fn trigger_latch_fires_once_per_pull_for_analog_dual_and_digital_pads() {
    // Pure analog trigger (Xbox / Steam Deck): full pull + release across 0.65 fires once.
    let mut xbox = TriggerLatch::default();
    let abs = 0x0003_0002;
    assert_eq!(xbox.update(0.10, abs), None);
    assert_eq!(xbox.update(0.50, abs), Some(true));
    assert_eq!(xbox.update(0.75, abs), None);
    assert_eq!(xbox.update(1.00, abs), None);
    assert_eq!(xbox.update(0.65, abs), None);
    assert_eq!(xbox.update(0.30, abs), None);
    assert_eq!(xbox.update(0.20, abs), Some(false));
    assert_eq!(xbox.update(0.00, abs), None);

    // Dual-source trigger (DualSense emitting BTN_TL2 + ABS_Z): fires once on pull #1 and #2.
    let mut ds = TriggerLatch::default();
    let key = 0x0001_0138;
    assert_eq!(ds.update(1.00, key), Some(true));
    assert_eq!(ds.update(0.03, abs), None);
    assert_eq!(ds.update(0.55, abs), None);
    assert_eq!(ds.update(1.00, abs), None);
    assert_eq!(ds.update(0.10, abs), None);
    assert_eq!(ds.update(0.00, key), Some(false));
    // Pull #2 locks onto analog axis and ignores digital key.
    assert_eq!(ds.update(1.00, key), None);
    assert_eq!(ds.update(0.50, abs), Some(true));
    assert_eq!(ds.update(0.20, abs), Some(false));
    assert_eq!(ds.update(0.00, key), None);

    // Digital-only trigger (Switch Pro ZL/ZR): 1.0 -> press, 0.0 -> release.
    let mut pro = TriggerLatch::default();
    assert_eq!(pro.update(1.00, key), Some(true));
    assert_eq!(pro.update(0.00, key), Some(false));
}

#[test]
fn pulse_envelope_stays_strictly_below_duration_for_all_ms() {
    for ms in (100..=1600).step_by(5) {
        let (play_for, ramp) = events::pulse_envelope_ticks(ms);
        assert!(
            ramp < play_for,
            "fade_length ({ramp:?}) must be strictly < play_for ({play_for:?}) at {ms}ms"
        );
        assert!(
            ramp + ramp < play_for,
            "attack + fade ({:?}) must be strictly < play_for ({play_for:?}) at {ms}ms",
            ramp + ramp
        );
    }
}

#[test]
fn telemetry_deadline_sleeps_indefinitely_when_waker_supported_and_idle() {
    let now = Instant::now();
    let last_sent = now;

    // Telemetry off -> never schedules a wake deadline.
    assert_eq!(telemetry_deadline(false, false, last_sent, now, true), None);
    assert_eq!(telemetry_deadline(false, true, last_sent, now, false), None);

    // Linux (has_waker = true): idle sleeps indefinitely (0 wakeups/s), dirty throttles to 60Hz.
    assert_eq!(telemetry_deadline(true, false, last_sent, now, true), None);
    assert_eq!(
        telemetry_deadline(true, true, last_sent, now, true),
        Some(last_sent + TELEMETRY_INTERVAL)
    );

    // Non-Linux (has_waker = false): retains bounded fallback wake while idle.
    assert_eq!(
        telemetry_deadline(true, false, last_sent, now, false),
        Some(now + TELEMETRY_WAKE)
    );
    assert_eq!(
        telemetry_deadline(true, true, last_sent, now, false),
        Some(last_sent + TELEMETRY_INTERVAL)
    );
}
