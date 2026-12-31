use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div};
use irori_core::{GameId, Runner};

use super::*;

struct DummyWindow;

impl Render for DummyWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn setup_playing_game(cx: &mut TestAppContext) -> (irori_services::Backend, GameId) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = GameId::new(Runner::Sideload, "guide-overlay-test");
    backend.statuses.set(&game, irori_core::StatusKind::Playing);
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
    });
    (backend, game)
}

/// Drive the GPUI test executor while waiting on work running on `irori-io`
/// (Tokio) without blocking the GPUI main thread.
fn pump_until(
    cx: &mut TestAppContext,
    timeout: Duration,
    mut pred: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + timeout;
    loop {
        cx.run_until_parked();
        if pred(cx) || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui_kit::test]
fn switch_to_big_picture_skips_background_mute_when_compositor_denies_activation(
    cx: &mut TestAppContext,
) {
    let (_backend, game) = setup_playing_game(cx);
    let window = cx.add_window(|_, _| DummyWindow);
    VisualTestContext::from_window(window.into(), cx).deactivate_window();

    let applied = Arc::new(AtomicUsize::new(0));
    let applied_hook = Arc::clone(&applied);
    let hooks = SwitchHooks {
        minimize_window: Box::new(|_, _| Box::pin(async {})),
        // Simulate GNOME Mutter / plain Gamescope ignoring activation requests.
        activate_windows: Box::new(|_| {}),
        apply_background: Box::new(move |_, _| {
            applied_hook.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
        restore_on_blur: Box::new(|_| Box::pin(async {})),
    };

    cx.update(|cx| {
        irori_ui_bigpicture::overlay_state::set_pending_bp_dest(Some(PendingBpDest::Home), cx);
        request_compose_osk(cx);
        switch_to_big_picture_with(game, Duration::from_millis(20), hooks, cx);
    });
    // Wait until the activation observer is installed after minimize_window finishes.
    pump_until(cx, Duration::from_secs(2), |cx| {
        cx.update(|cx| !state(cx).switch_subs.is_empty())
    });
    cx.executor().advance_clock(Duration::from_millis(40));
    pump_until(cx, Duration::from_secs(2), |cx| {
        cx.update(|cx| state(cx).switch_subs.is_empty())
    });

    assert_eq!(
        applied.load(Ordering::SeqCst),
        0,
        "background mute/cap must never run when the compositor refuses to activate Irori"
    );
    cx.update(|cx| {
        assert!(
            !take_pending_ingame_return(cx),
            "stale pending_ingame_return must clear on denied activation"
        );
        assert_eq!(take_pending_bp_dest(cx), None);
        assert!(!take_pending_compose_osk(cx));
        assert!(state(cx).switch_subs.is_empty());
        assert!(state(cx).switch_probe.is_none());
    });
}

#[gpui_kit::test]
fn switch_to_big_picture_applies_background_state_when_window_activates_async(
    cx: &mut TestAppContext,
) {
    let (_backend, game) = setup_playing_game(cx);
    let window = cx.add_window(|_, _| DummyWindow);
    VisualTestContext::from_window(window.into(), cx).deactivate_window();

    let applied = Arc::new(AtomicUsize::new(0));
    let applied_hook = Arc::clone(&applied);
    let hooks = SwitchHooks {
        minimize_window: Box::new(|_, _| Box::pin(async {})),
        // Leave inactive initially to exercise the event-driven observer path.
        activate_windows: Box::new(|_| {}),
        apply_background: Box::new(move |_, _| {
            applied_hook.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
        restore_on_blur: Box::new(|_| Box::pin(async {})),
    };

    cx.update(|cx| {
        switch_to_big_picture_with(game, Duration::from_millis(500), hooks, cx);
    });
    pump_until(cx, Duration::from_secs(2), |cx| {
        cx.update(|cx| !state(cx).switch_subs.is_empty())
    });
    assert_eq!(applied.load(Ordering::SeqCst), 0);

    // Compositor asynchronously grants focus to Irori's window.
    cx.update_window(window.into(), |_, w, _| w.activate_window())
        .unwrap();
    pump_until(cx, Duration::from_secs(2), |_| {
        applied.load(Ordering::SeqCst) > 0
    });

    assert_eq!(
        applied.load(Ordering::SeqCst),
        1,
        "background mute/cap must apply once the compositor activates Irori"
    );
    cx.update(|cx| {
        assert!(state(cx).switch_subs.is_empty());
        assert!(state(cx).switch_probe.is_none());
    });
}

#[gpui_kit::test]
fn switch_to_big_picture_applies_immediately_when_already_active(cx: &mut TestAppContext) {
    let (_backend, game) = setup_playing_game(cx);
    let window = cx.add_window(|_, _| DummyWindow);
    cx.update_window(window.into(), |_, w, _| w.activate_window())
        .unwrap();

    let applied = Arc::new(AtomicUsize::new(0));
    let applied_hook = Arc::clone(&applied);
    let hooks = SwitchHooks {
        minimize_window: Box::new(|_, _| Box::pin(async {})),
        activate_windows: Box::new(|cx| {
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, w, _| w.activate_window());
            }
        }),
        apply_background: Box::new(move |_, _| {
            applied_hook.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
        restore_on_blur: Box::new(|_| Box::pin(async {})),
    };

    cx.update(|cx| {
        switch_to_big_picture_with(game, Duration::from_millis(500), hooks, cx);
    });
    pump_until(cx, Duration::from_secs(2), |_| {
        applied.load(Ordering::SeqCst) > 0
    });
    assert_eq!(applied.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn switch_to_big_picture_restores_if_window_blurs_during_async_apply(cx: &mut TestAppContext) {
    let (_backend, game) = setup_playing_game(cx);
    let window = cx.add_window(|_, _| DummyWindow);
    cx.update_window(window.into(), |_, w, _| w.activate_window())
        .unwrap();

    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
    let started = Arc::new(AtomicUsize::new(0));
    let started_hook = Arc::clone(&started);
    let restored = Arc::new(AtomicUsize::new(0));
    let restored_hook = Arc::clone(&restored);
    let hooks = SwitchHooks {
        minimize_window: Box::new(|_, _| Box::pin(async {})),
        activate_windows: Box::new(|_| {}),
        apply_background: Box::new(move |_, _| {
            Box::pin(async move {
                started_hook.fetch_add(1, Ordering::SeqCst);
                let _ = gate_rx.await;
            })
        }),
        restore_on_blur: Box::new(move |_| {
            restored_hook.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
    };

    cx.update(|cx| {
        switch_to_big_picture_with(game, Duration::from_millis(500), hooks, cx);
    });
    // Pump GPUI until apply_background begins on `irori-io`, then blur before it finishes.
    pump_until(cx, Duration::from_secs(2), |_| {
        started.load(Ordering::SeqCst) > 0
    });
    assert_eq!(started.load(Ordering::SeqCst), 1);

    VisualTestContext::from_window(window.into(), cx).deactivate_window();
    let _ = gate_tx.send(());
    pump_until(cx, Duration::from_secs(2), |_| {
        restored.load(Ordering::SeqCst) > 0
    });

    assert_eq!(
        restored.load(Ordering::SeqCst),
        1,
        "blurring during async background apply must trigger blur restore so audio never stays muted"
    );
}

#[gpui_kit::test]
fn repeated_switch_cancels_prior_activation_wait_without_double_apply(cx: &mut TestAppContext) {
    let (_backend, game) = setup_playing_game(cx);
    let window = cx.add_window(|_, _| DummyWindow);
    VisualTestContext::from_window(window.into(), cx).deactivate_window();

    let applied = Arc::new(AtomicUsize::new(0));
    let make_hooks = |applied: &Arc<AtomicUsize>| {
        let count = Arc::clone(applied);
        SwitchHooks {
            minimize_window: Box::new(|_, _| Box::pin(async {})),
            activate_windows: Box::new(|_| {}),
            apply_background: Box::new(move |_, _| {
                count.fetch_add(1, Ordering::SeqCst);
                Box::pin(async {})
            }),
            restore_on_blur: Box::new(|_| Box::pin(async {})),
        }
    };

    let first_hooks = make_hooks(&applied);
    let second_hooks = make_hooks(&applied);
    cx.update(|cx| {
        switch_to_big_picture_with(game.clone(), Duration::from_millis(500), first_hooks, cx);
        switch_to_big_picture_with(game, Duration::from_millis(500), second_hooks, cx);
    });
    pump_until(cx, Duration::from_secs(2), |cx| {
        cx.update(|cx| !state(cx).switch_subs.is_empty())
    });

    cx.update_window(window.into(), |_, w, _| w.activate_window())
        .unwrap();
    pump_until(cx, Duration::from_secs(2), |_| {
        applied.load(Ordering::SeqCst) > 0
    });

    assert_eq!(
        applied.load(Ordering::SeqCst),
        1,
        "superseding switch must cancel the previous activation waiter cleanly"
    );
}
