use super::*;

#[test]
fn spinning_stick_through_midrange_does_not_flag_false_rest_drift() {
    let mut tracker = StickTracker::default();
    let t0 = Instant::now();
    // Move stick out to the edge through 0.33 and return cleanly to center.
    tracker.record((0.0, 0.0), t0);
    tracker.record((0.33, 0.0), t0 + Duration::from_millis(16));
    tracker.record((1.0, 0.0), t0 + Duration::from_millis(32));
    tracker.record((0.32, 0.0), t0 + Duration::from_millis(48));
    tracker.record((0.0, 0.0), t0 + Duration::from_millis(64));

    // Centered stick has zero rest drift.
    assert_eq!(
        tracker.rest_drift((0.0, 0.0), t0 + Duration::from_millis(400)),
        0.0
    );

    // Actively moving through 0.12 does not flag drift before settling.
    tracker.record((0.12, 0.0), t0 + Duration::from_millis(420));
    assert_eq!(
        tracker.rest_drift((0.12, 0.0), t0 + Duration::from_millis(450)),
        0.0
    );

    // Staying stuck at 0.12 past the settle window flags real rest drift.
    let drift = tracker.rest_drift((0.12, 0.0), t0 + Duration::from_millis(700));
    assert!((drift - 0.12).abs() < 1e-4, "expected 0.12, got {drift}");
}

#[test]
fn accuracy_converts_rms_circularity_error_to_intuitive_score() {
    let mut state = CalibrateState::default();
    let now = Instant::now();
    // Perfect unit circle across all 72 sectors -> 100.0% accuracy.
    for i in 0..CIRCULARITY_SECTORS {
        let a = (i as f32 / CIRCULARITY_SECTORS as f32) * TAU;
        state.left_stick.record((a.cos(), a.sin()), now);
    }
    let acc = state.left_accuracy_pct().expect("sampled sectors");
    assert!((acc - 100.0).abs() < 0.2, "expected ~100%, got {acc}");

    // Uniform 5% overshoot across all sectors -> 95.0% RMS accuracy.
    let mut overshoot = CalibrateState::default();
    for i in 0..CIRCULARITY_SECTORS {
        let a = (i as f32 / CIRCULARITY_SECTORS as f32) * TAU;
        overshoot
            .left_stick
            .record((a.cos() * 1.05, a.sin() * 1.05), now);
    }
    let acc_over = overshoot.left_accuracy_pct().expect("sampled sectors");
    assert!(
        (acc_over - 95.0).abs() < 0.2,
        "expected ~95%, got {acc_over}"
    );

    // RMS penalizes sharp corner spikes more than mean absolute error:
    // half sectors at 1.00 and half at 1.20 -> mean abs = 10%, RMS = sqrt(0.5 * 0.04) = 14.14%.
    let mut spiky = [1.0f32; CIRCULARITY_SECTORS];
    for r in spiky.iter_mut().step_by(2) {
        *r = 1.20;
    }
    let rms_err = circularity_error_pct(&spiky).expect("rms error");
    assert!(
        (rms_err - 14.14).abs() < 0.1,
        "expected ~14.14% RMS error, got {rms_err}"
    );
}

#[test]
fn reset_with_epoch_ignores_stale_in_flight_sector_peaks() {
    let mut state = CalibrateState::default();
    state.reset_with_epoch(2);

    let mut stale = LivePadSnapshot {
        reset_epoch: 1,
        ..LivePadSnapshot::default()
    };
    stale.left_sectors.fill(1.1);
    state.absorb(&stale);
    assert!(
        state.left_accuracy_pct().is_none(),
        "stale pre-reset sectors must be ignored"
    );

    let mut fresh = LivePadSnapshot {
        reset_epoch: 2,
        ..LivePadSnapshot::default()
    };
    fresh.left_sectors.fill(1.0);
    state.absorb(&fresh);
    let acc = state.left_accuracy_pct().expect("fresh sectors merged");
    assert!((acc - 100.0).abs() < 0.1, "expected 100%, got {acc}");
}

#[test]
fn replacing_a_pad_clears_tested_buttons_but_battery_changes_do_not() {
    let mut state = CalibrateState::default();
    let mut pad = ControllerInfo::new("first", gamepad::ControllerKind::Xbox, None, None);
    state.track_device(&pad);
    state.absorb(&LivePadSnapshot {
        pressed_mask: button_bit(PadButton::LeftShoulder),
        left_trigger: 0.7,
        ..Default::default()
    });
    pad.battery = gamepad::Battery::Discharging(70);
    state.track_device(&pad);
    assert_eq!(state.tested_count(), 1);
    pad.name = "second".into();
    state.track_device(&pad);
    assert_eq!(state.tested_count(), 0);
    assert_eq!(state.left_trigger_peak(), 0.);
}
