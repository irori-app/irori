use std::fs::File;
use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};

use super::*;

fn write_test_gif(path: &Path, frame_count: usize, delay_ms: u32) {
    let file = File::create(path).expect("create test gif");
    let mut enc = GifEncoder::new_with_speed(file, 30);
    enc.set_repeat(Repeat::Infinite).expect("repeat");
    for i in 0..frame_count {
        let color = [
            ((i * 60) % 256) as u8,
            ((i * 90 + 30) % 256) as u8,
            180,
            255,
        ];
        let img = RgbaImage::from_pixel(16, 16, Rgba(color));
        enc.encode_frame(Frame::from_parts(
            img,
            0,
            0,
            Delay::from_numer_denom_ms(delay_ms, 1),
        ))
        .expect("encode frame");
    }
}

#[gpui_kit::test]
fn player_advances_via_exact_timer_and_cancels_on_pause_and_teardown(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("ui-anim.gif");
    write_test_gif(&path, 4, 50);

    let player =
        cx.new(|cx| AnimatedBackdropPlayer::new(BackdropOwner::with_defaults(path.clone()), cx));
    cx.run_until_parked();

    // Active playback decoded 1 single frame slot and armed an exact background timer.
    let first_frame = player.read_with(cx, |p, _| {
        assert!(!p.0.is_paused());
        assert!(p.2.is_some());
        let f = p.1.as_ref().expect("frame 0 loaded");
        assert_eq!(f.frame_count(), 1);
        Arc::clone(f)
    });

    // Advancing the GPUI test clock by 50 ms fires the exact timer and swaps the single slot.
    cx.background_executor
        .advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    let second_frame = player.read_with(cx, |p, _| {
        let f = p.1.as_ref().expect("frame 1 loaded");
        assert_eq!(f.frame_count(), 1);
        Arc::clone(f)
    });
    assert!(!Arc::ptr_eq(&first_frame, &second_frame));

    // Pause on WindowBlurred: immediately cancels timer, drops frame slot, shuts down worker.
    player.update(cx, |p, cx| {
        p.set_paused(BackdropPauseReason::WindowBlurred, true, cx);
    });
    cx.run_until_parked();
    player.read_with(cx, |p, _| {
        assert!(p.0.is_paused());
        assert!(p.2.is_none());
        assert!(p.1.is_none());
        assert!(!p.0.session().has_live_worker());
    });

    // Advancing clock by 5 seconds while paused must trigger ZERO wakeups / ZERO frames.
    cx.background_executor.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    player.read_with(cx, |p, _| {
        assert!(p.2.is_none());
        assert!(p.1.is_none());
    });

    // Pause reasons stack: adding GameRunning then clearing WindowBlurred stays paused.
    player.update(cx, |p, cx| {
        p.set_paused(BackdropPauseReason::GameRunning, true, cx);
        p.set_paused(BackdropPauseReason::WindowBlurred, false, cx);
    });
    cx.run_until_parked();
    player.read_with(cx, |p, _| {
        assert!(p.0.is_paused());
        assert!(p.2.is_none());
        assert!(p.1.is_none());
    });

    // Clearing GameRunning resumes playback cleanly.
    player.update(cx, |p, cx| {
        p.set_paused(BackdropPauseReason::GameRunning, false, cx);
    });
    cx.run_until_parked();
    player.read_with(cx, |p, _| {
        assert!(!p.0.is_paused());
        assert!(p.2.is_some());
        assert!(p.1.is_some());
    });

    // HiddenToTray and ReducedMotion also cancel timer and evict frame immediately.
    for reason in [
        BackdropPauseReason::HiddenToTray,
        BackdropPauseReason::ReducedMotion,
    ] {
        player.update(cx, |p, cx| p.set_paused(reason, true, cx));
        cx.run_until_parked();
        player.read_with(cx, |p, _| {
            assert!(p.0.is_paused());
            assert!(p.2.is_none());
            assert!(p.1.is_none());
        });
        player.update(cx, |p, cx| p.set_paused(reason, false, cx));
        cx.run_until_parked();
        player.read_with(cx, |p, _| assert!(p.1.is_some()));
    }

    // ImmediateTeardown cancels timer, drops GPU frame slot, and releases file handle.
    player.update(cx, |p, cx| {
        p.set_paused(BackdropPauseReason::ImmediateTeardown, true, cx);
        p.0.teardown_and_wait();
    });
    std::fs::remove_file(&path).expect("remove file after GPUI teardown");
}

#[gpui_kit::test]
fn player_stops_timer_permanently_for_static_single_frame_gif(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("static-ui.gif");
    write_test_gif(&path, 1, 50);

    let player = cx.new(|cx| AnimatedBackdropPlayer::new(BackdropOwner::with_defaults(path), cx));
    cx.run_until_parked();
    // Frame 0 loaded; advance clock once so GIF EOF is detected and timer terminates.
    cx.background_executor
        .advance_clock(Duration::from_millis(60));
    cx.run_until_parked();

    player.read_with(cx, |p, _| {
        assert!(p.1.is_some(), "static frame stays rendered");
        assert!(p.2.is_none(), "zero timers after static detection");
        assert!(!p.0.session().has_live_worker());
    });
}
