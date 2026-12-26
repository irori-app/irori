use std::fs::File;
use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};

use super::*;

fn write_test_gif(path: &Path, frame_count: usize, delay_ms: u32) {
    write_test_gif_repeat(path, frame_count, delay_ms, Repeat::Infinite);
}

fn write_test_gif_repeat(path: &Path, frame_count: usize, delay_ms: u32, repeat: Repeat) {
    let file = File::create(path).expect("create test gif");
    let mut enc = GifEncoder::new_with_speed(file, 30);
    enc.set_repeat(repeat).expect("repeat");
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

#[gpui_kit::test]
fn hub_respects_mode_pauses_with_zero_idle_wakeups_and_evicts_unrendered_slots(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::install(cx);
    });
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("cover.gif");
    write_test_gif(&path, 4, 50);
    let url = path.to_string_lossy().into_owned();

    // Seed probe result directly so test runs deterministically without a Backend.
    cx.update(|cx| {
        let h = super::hub(cx).expect("hub installed");
        h.update(cx, |h, _| {
            assert!(h.engine.finish_probe(
                url.clone(),
                Some(
                    irori_services_media_tuning::animated_art::AnimatedArtProbe::Animated {
                        path: path.clone(),
                        width: 16,
                        height: 16,
                        format: irori_packs::animated_backdrop::BackdropFormat::Gif,
                        allow_symlinks: true,
                    }
                ),
            ));
        });
    });

    // Mode Off -> never starts a slot or worker thread.
    let off = cx.update(|cx| animated_art_frame(&url, (160, 240), true, cx));
    assert!(off.is_none());
    cx.read(|cx| {
        let h = super::hub(cx).expect("hub").read(cx);
        assert!(h.tasks.is_empty());
        assert!(!h.engine.pool.has_live_worker());
    });

    // Mode HoverOrSelection -> inactive tile stays static; active tile animates.
    cx.update(|cx| sync_settings(false, AnimatedArtworkMode::HoverOrSelection, cx));
    assert!(
        cx.update(|cx| animated_art_frame(&url, (160, 240), false, cx))
            .is_none()
    );
    assert!(
        cx.update(|cx| animated_art_frame(&url, (160, 240), true, cx))
            .is_none()
    );
    cx.run_until_parked();
    let frame0 = cx
        .update(|cx| animated_art_frame(&url, (160, 240), true, cx))
        .expect("frame 0 ready");
    assert_eq!(frame0.frame_count(), 1);

    // Advancing clock by 50 ms delivers frame 1.
    cx.background_executor
        .advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    let frame1 = cx
        .update(|cx| animated_art_frame(&url, (160, 240), true, cx))
        .expect("frame 1 ready");
    assert!(!Arc::ptr_eq(&frame0, &frame1));

    // Pause on WindowBlurred / HiddenToTray / GameRunning / ReducedMotion -> 0 tasks, 0 frames, 0 workers.
    for reason in [
        BackdropPauseReason::WindowBlurred,
        BackdropPauseReason::HiddenToTray,
        BackdropPauseReason::GameRunning,
        BackdropPauseReason::ReducedMotion,
    ] {
        cx.update(|cx| set_paused(reason, true, cx));
        cx.run_until_parked();
        cx.read(|cx| {
            let h = super::hub(cx).expect("hub").read(cx);
            assert!(h.tasks.is_empty());
            assert!(h.frames.is_empty());
            assert!(!h.engine.pool.has_live_worker());
        });
        // Advancing clock while paused wakes nothing.
        cx.background_executor.advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.read(|cx| {
            let h = super::hub(cx).expect("hub").read(cx);
            assert!(h.tasks.is_empty());
            assert!(h.frames.is_empty());
        });
        cx.update(|cx| set_paused(reason, false, cx));
        cx.run_until_parked();
    }

    // Stop touching the slot (simulating scroll offscreen / unmount): after 2 ticks it auto-evicts.
    cx.background_executor
        .advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    cx.read(|cx| {
        let h = super::hub(cx).expect("hub").read(cx);
        assert!(h.frames.is_empty(), "unrendered slot evicted");
        assert!(h.tasks.is_empty(), "timer stopped on eviction");
        assert!(!h.engine.pool.has_live_worker(), "worker exited at 0 slots");
    });
}

#[gpui_kit::test]
fn art_store_clear_memory_cache_does_not_reenter_art_store(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::art::install(cx);
        super::install(cx);
    });
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("clear-cache.gif");
    write_test_gif(&path, 3, 50);
    let url = path.to_string_lossy().into_owned();

    cx.update(|cx| {
        sync_settings(false, AnimatedArtworkMode::Always, cx);
        let h = super::hub(cx).expect("hub installed");
        h.update(cx, |h, _| {
            assert!(h.engine.finish_probe(
                url.clone(),
                Some(
                    irori_services_media_tuning::animated_art::AnimatedArtProbe::Animated {
                        path: path.clone(),
                        width: 16,
                        height: 16,
                        format: irori_packs::animated_backdrop::BackdropFormat::Gif,
                        allow_symlinks: true,
                    }
                ),
            ));
        });
        drop(animated_art_frame(&url, (160, 240), true, cx));
    });
    cx.run_until_parked();
    assert!(
        cx.update(|cx| animated_art_frame(&url, (160, 240), true, cx))
            .is_some()
    );

    // Must not panic with re-entrant GPUI Entity::update while ArtStore is leased.
    cx.update(|cx| {
        crate::art::art_store(cx).update(cx, |store, cx| store.clear_memory_cache(cx));
    });
    cx.run_until_parked();

    cx.read(|cx| {
        let h = super::hub(cx).expect("hub").read(cx);
        assert!(h.frames.is_empty());
        assert!(h.tasks.is_empty());
        assert!(!h.engine.pool.has_live_worker());
    });
}

#[gpui_kit::test]
fn hub_does_not_respawn_task_for_finished_non_looping_gif(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::install(cx);
    });
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("finite.gif");
    write_test_gif_repeat(&path, 2, 50, Repeat::Finite(1));
    let url = path.to_string_lossy().into_owned();

    cx.update(|cx| {
        sync_settings(false, AnimatedArtworkMode::Always, cx);
        let h = super::hub(cx).expect("hub installed");
        h.update(cx, |h, _| {
            assert!(h.engine.finish_probe(
                url.clone(),
                Some(
                    irori_services_media_tuning::animated_art::AnimatedArtProbe::Animated {
                        path: path.clone(),
                        width: 16,
                        height: 16,
                        format: irori_packs::animated_backdrop::BackdropFormat::Gif,
                        allow_symlinks: true,
                    }
                ),
            ));
        });
        drop(animated_art_frame(&url, (160, 240), true, cx));
    });
    cx.run_until_parked();

    // Advance through frame 1 and EOF so the finite animation finishes cleanly.
    for _ in 0..3 {
        cx.background_executor
            .advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        drop(cx.update(|cx| animated_art_frame(&url, (160, 240), true, cx)));
    }
    cx.run_until_parked();

    cx.read(|cx| {
        let h = super::hub(cx).expect("hub").read(cx);
        assert!(h.tasks.is_empty(), "task exited after finite animation");
        assert!(!h.engine.pool.has_live_worker(), "worker exited when done");
    });

    // Subsequent repaints keep rendering the final frame without respawning any task or worker.
    let kept = cx.update(|cx| animated_art_frame(&url, (160, 240), true, cx));
    assert!(kept.is_some(), "final frame stays cached");
    cx.read(|cx| {
        let h = super::hub(cx).expect("hub").read(cx);
        assert!(
            h.tasks.is_empty(),
            "finished slot must not respawn throwaway task on repaint"
        );
        assert!(!h.engine.pool.has_live_worker());
    });
}
