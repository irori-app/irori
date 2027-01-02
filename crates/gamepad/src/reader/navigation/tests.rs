use super::*;
use GamepadInput::{Down, Left, Right, Up};

#[test]
fn diagonal_reports_have_one_direction_and_do_not_restart_on_noise() {
    let mut stick = DesktopStick::default();
    let now = Instant::now();
    stick.sample(true, 0.65);
    stick.sample(false, -0.75);
    assert_eq!(stick.settle(now), Some((None, Some(Down))));
    stick.sample(true, 0.80);
    assert_eq!(stick.settle(now + Duration::from_secs(1)), None);
    assert_eq!(stick.active, Some((Down, now)));
    stick.sample(false, -0.52);
    assert_eq!(stick.settle(now), Some((Some(Down), Some(Right))));
    stick.sample(true, -0.95);
    assert_eq!(stick.settle(now), Some((Some(Right), Some(Left))));
    stick.sample(false, 0.8);
    stick.sample(true, 0.1);
    assert_eq!(stick.settle(now), Some((Some(Left), Some(Up))));
    stick.sample(false, 0.39);
    assert_eq!(stick.settle(now), None);
    stick.sample(false, 0.3);
    assert_eq!(stick.settle(now), Some((Some(Up), None)));
    stick.sample(false, f32::NAN);
    assert_eq!(stick.settle(now), None);
}

#[test]
fn acceleration_respects_pressure_reversal_and_fast_custom_timing() {
    let mut stick = DesktopStick::default();
    let now = Instant::now();
    let later = now + Duration::from_secs(1);
    let base = Duration::from_millis(50);
    stick.sample(false, -0.5);
    assert!(stick.settle(now).is_some());
    assert_eq!(stick.interval(base, later).as_millis(), 125);
    stick.sample(false, -1.);
    assert!(stick.settle(later).is_none());
    assert_eq!(stick.interval(base, later), Duration::from_millis(42));
    let fast = Duration::from_millis(20);
    assert_eq!(stick.interval(fast, later), fast);
    stick.sample(false, 1.);
    assert!(stick.settle(later).is_some());
    assert_eq!(stick.interval(base, later), base);
}

#[test]
fn focus_loss_capture_and_mode_switch_cancel_pending_repeats() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicU8;

    use super::super::{Chords, SharedConfig};

    let shared = Arc::new(SharedConfig::new(
        false,
        300,
        50,
        Chords::default(),
        Arc::new(AtomicU8::new(CAPTURE_NONE)),
    ));
    let (tx, _rx) = futures::channel::mpsc::unbounded();
    let mut reader = Reader::new(shared.clone(), tx);
    shared.desktop_navigation.store(true, Ordering::Relaxed);
    reader.sync_navigation();
    assert!(reader.desktop);
    reader.repeater.press(Down, Instant::now());
    reader.sync_navigation();
    assert_eq!(reader.repeater.held(), Some(Down));
    shared.focus_changes.fetch_add(1, Ordering::Relaxed);
    reader.sync_navigation();
    assert_eq!(reader.repeater.deadline(), None);
    reader.repeater.press(Right, Instant::now());
    shared
        .capturing
        .store(crate::CAPTURE_CALIBRATED, Ordering::Release);
    reader.sync_navigation();
    assert!(reader.nav_blocked);
    assert_eq!(reader.repeater.deadline(), None);
    shared.capturing.store(CAPTURE_NONE, Ordering::Release);
    reader.sync_navigation();
    reader.repeater.press(Up, Instant::now());
    shared.big_picture.store(true, Ordering::Relaxed);
    reader.sync_navigation();
    assert!(!reader.desktop);
    assert_eq!(reader.repeater.deadline(), None);
}

#[test]
fn held_stick_cannot_reactivate_after_focus_loss_until_centered() {
    let mut stick = DesktopStick::default();
    let now = Instant::now();
    stick.sample(false, -1.);
    assert_eq!(stick.settle(now), Some((None, Some(Down))));
    stick.cancel();
    for value in [-0.96, -0.4, -0.51, -0.1] {
        stick.sample(false, value);
        assert_eq!(stick.settle(now), None);
        assert!(stick.active.is_none());
    }
    stick.sample(false, 0.8);
    assert_eq!(stick.settle(now), Some((None, Some(Up))));
}

#[test]
fn all_stick_quadrants_obey_dead_zone_and_sustain_a_single_direction() {
    let now = Instant::now();
    for x in -100_i32..=100 {
        for y in -100_i32..=100 {
            let mut stick = DesktopStick::default();
            stick.sample(true, x as f32 / 100.);
            stick.sample(false, y as f32 / 100.);
            let expected = if x.abs().max(y.abs()) < 50 {
                None
            } else if x.abs() > y.abs() {
                Some(if x > 0 { Right } else { Left })
            } else {
                Some(if y > 0 { Up } else { Down })
            };
            assert_eq!(stick.direction(), expected, "({x},{y})");
            assert_eq!(stick.settle(now), expected.map(|d| (None, Some(d))));
            assert_eq!(stick.settle(now), None);
            stick.sample(true, 0.);
            stick.sample(false, 0.);
            assert_eq!(stick.settle(now), expected.map(|d| (Some(d), None)));
        }
    }
}

#[test]
fn sustained_tilt_has_monotonic_speed_and_preserves_fast_preferences() {
    let start = Instant::now();
    for ms in [20, 42, 50, 75, 150] {
        let base = Duration::from_millis(ms);
        for elapsed in [0, 100, 300, 600, 900, 2000] {
            let mut previous = Duration::MAX;
            for strength in 50..=100 {
                let mut stick = DesktopStick::default();
                stick.sample(false, strength as f32 / 100.);
                assert!(stick.settle(start).is_some());
                let repeat = stick.interval(base, start + Duration::from_millis(elapsed));
                assert!(repeat <= previous);
                assert!(repeat >= base.min(Duration::from_millis(42)));
                previous = repeat;
            }
        }
    }
}
