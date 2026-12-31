use super::*;
use irori_core::Runner;

#[test]
fn launch_hides_to_the_tray_only_when_it_can() {
    assert_eq!(on_launch(true, false, false, true), OnLaunch::HideToTray);
    assert_eq!(on_launch(true, false, false, false), OnLaunch::Minimize);
    assert_eq!(on_launch(false, false, false, true), OnLaunch::Stay);
    assert_eq!(on_launch(true, false, true, true), OnLaunch::Stay);
    assert_eq!(on_launch(true, false, true, false), OnLaunch::Stay);
}

#[test]
fn big_picture_is_never_hidden_or_minimized() {
    assert_eq!(on_launch(true, true, false, true), OnLaunch::Stay);
    assert_eq!(on_launch(true, true, false, false), OnLaunch::Stay);
}

#[test]
fn the_tray_needs_close_to_tray_and_a_running_tray() {
    assert!(can_hide_to_tray(true, true, false));
    assert!(!can_hide_to_tray(false, true, false));
    assert!(!can_hide_to_tray(true, false, false));
    assert!(!can_hide_to_tray(true, true, true));
}

#[test]
fn trayless_silent_launch_quits_only_when_completely_idle() {
    assert!(should_quit_after_silent_exit(
        true, true, false, false, false, false
    ));
    // Stays resident when tray is available or still initializing.
    assert!(!should_quit_after_silent_exit(
        true, true, false, true, false, false
    ));
    assert!(!should_quit_after_silent_exit(
        true, false, false, false, false, false
    ));
    // Never quits before the game exited, while a window is open, while
    // another game is playing/finishing, or while downloads are active.
    assert!(!should_quit_after_silent_exit(
        false, true, false, false, false, false
    ));
    assert!(!should_quit_after_silent_exit(
        true, true, true, false, false, false
    ));
    assert!(!should_quit_after_silent_exit(
        true, true, false, false, true, false
    ));
    assert!(!should_quit_after_silent_exit(
        true, true, false, false, false, true
    ));
}

#[test]
fn the_window_returns_once_every_game_it_hid_for_has_ended() {
    let a = GameId::new(Runner::Gog, "a");
    let b = GameId::new(Runner::Legendary, "b");
    let other = GameId::new(Runner::Steam, "other");

    assert!(!should_restore(std::slice::from_ref(&a), [&a].into_iter()));
    assert!(should_restore(std::slice::from_ref(&a), [].into_iter()));
    // A game started from the tray meanwhile doesn't hold it back.
    assert!(should_restore(
        std::slice::from_ref(&a),
        [&other].into_iter()
    ));
    let both = [a.clone(), b.clone()];
    assert!(!should_restore(&both, [&b].into_iter()));
    assert!(should_restore(&both, [&other].into_iter()));
    // Nothing hidden, nothing to bring back.
    assert!(!should_restore(&[], [].into_iter()));
}

#[test]
fn worker_rendezvous_reclaims_all_parallel_workers_without_waiting_for_timeout() {
    use std::collections::HashSet;
    use std::thread::ThreadId;

    let count = 4;
    let rendezvous = Arc::new(Rendezvous::new());
    let seen = Arc::new(Mutex::new(HashSet::<ThreadId>::new()));
    let start = Instant::now();
    let handles: Vec<_> = (0..count)
        .map(|_| {
            let rendezvous = Arc::clone(&rendezvous);
            let seen = Arc::clone(&seen);
            std::thread::spawn(move || {
                rendezvous_reclaim(&rendezvous, count, Duration::from_secs(2), &|| {
                    seen.lock().insert(std::thread::current().id());
                });
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("worker thread should join cleanly");
    }
    assert_eq!(seen.lock().len(), count);
    assert_eq!(rendezvous.state.lock().arrived, count);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "full rendezvous should wake immediately without waiting for timeout"
    );
}

#[test]
fn worker_rendezvous_times_out_cleanly_when_fewer_workers_are_idle() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let rendezvous = Arc::new(Rendezvous::new());
    let calls = Arc::new(AtomicUsize::new(0));
    // Only 1 thread arrives when expecting 3; must time out cleanly and mark done.
    rendezvous_reclaim(&rendezvous, 3, Duration::from_millis(10), &|| {
        calls.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(rendezvous.state.lock().done);

    // Late tasks observe `done` and return without running reclaim or waiting.
    let start = Instant::now();
    rendezvous_reclaim(&rendezvous, 3, Duration::from_secs(2), &|| {
        calls.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(start.elapsed() < Duration::from_millis(200));
}

#[test]
fn worker_rendezvous_wakes_immediately_when_cancelled_on_drop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    let rendezvous = Arc::new(Rendezvous::new());
    let arrived = Arc::new(AtomicUsize::new(0));
    let cancel_guard = CancelOnDrop(Arc::clone(&rendezvous));
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();

    let handles: Vec<_> = (0..2)
        .map(|_| {
            let rendezvous = Arc::clone(&rendezvous);
            let arrived = Arc::clone(&arrived);
            let tx = tx.clone();
            std::thread::spawn(move || {
                rendezvous_reclaim(&rendezvous, 4, Duration::from_secs(5), &|| {
                    arrived.fetch_add(1, Ordering::SeqCst);
                    let _ = tx.send(());
                });
            })
        })
        .collect();

    // Wait for both workers to run reclaim and enter the rendezvous wait.
    rx.recv_timeout(Duration::from_secs(1))
        .expect("first worker should run reclaim");
    rx.recv_timeout(Duration::from_secs(1))
        .expect("second worker should run reclaim");
    let deadline = Instant::now() + Duration::from_secs(1);
    while rendezvous.state.lock().arrived < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rendezvous.state.lock().arrived, 2);
    assert!(!rendezvous.state.lock().done);

    // Cancelling the rendezvous (e.g. window reopen) must wake all parked
    // workers immediately without waiting for the 5 s timeout.
    drop(cancel_guard);

    for handle in handles {
        handle.join().expect("worker thread should join cleanly");
    }
    assert_eq!(arrived.load(Ordering::SeqCst), 2);
    assert!(rendezvous.state.lock().done);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "cancelled rendezvous should wake parked workers immediately"
    );
}

#[gpui_kit::test]
fn cancel_reclaim_drops_pending_task_before_timer_fires(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::atomic::{AtomicBool, Ordering};

    let fired = Arc::new(AtomicBool::new(false));
    let fired_clone = Arc::clone(&fired);
    cx.update(|cx| {
        let bg = cx.background_executor().clone();
        let task = cx.spawn(async move |_cx| {
            bg.timer(TRAY_RECLAIM_DELAY).await;
            fired_clone.store(true, Ordering::SeqCst);
        });
        cx.set_global(TrayReclaim(Some(task)));
        cancel_reclaim(cx);
    });
    cx.background_executor
        .advance_clock(TRAY_RECLAIM_DELAY + Duration::from_millis(50));
    cx.run_until_parked();
    assert!(
        !fired.load(Ordering::SeqCst),
        "cancelled reclaim task must not fire after reopen"
    );
}

#[test]
fn worker_sweep_count_is_bounded() {
    let count = worker_sweep_count();
    assert!((MIN_WORKER_SWEEP..=MAX_WORKER_SWEEP).contains(&count));
    #[cfg(target_os = "linux")]
    assert!(count <= 4);
}

#[test]
fn tokio_worker_sweep_reclaims_every_async_worker_and_blocking_thread() {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::ThreadId;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(irori_services::IO_WORKER_THREADS)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .expect("test tokio runtime");

    let count = irori_services::IO_WORKER_THREADS;
    let rendezvous = Arc::new(Rendezvous::new());
    let seen = Arc::new(Mutex::new(HashSet::<ThreadId>::new()));
    let total_calls = Arc::new(AtomicUsize::new(0));

    let arrived = rt.block_on(async {
        let blocking_calls = Arc::clone(&total_calls);
        let blocking = tokio::task::spawn_blocking(move || {
            blocking_calls.fetch_add(1, Ordering::SeqCst);
        });
        let mut handles = Vec::with_capacity(count);
        for _ in 0..count {
            let r = Arc::clone(&rendezvous);
            let s = Arc::clone(&seen);
            let c = Arc::clone(&total_calls);
            handles.push(tokio::spawn(async move {
                rendezvous_reclaim(&r, count, Duration::from_secs(2), &|| {
                    s.lock().insert(std::thread::current().id());
                    c.fetch_add(1, Ordering::SeqCst);
                });
            }));
        }
        for handle in handles {
            handle.await.expect("worker task");
        }
        blocking.await.expect("blocking task");
        rendezvous.state.lock().arrived
    });

    assert_eq!(arrived, count);
    assert_eq!(seen.lock().len(), count);
    assert_eq!(total_calls.load(Ordering::SeqCst), count + 1);
}

#[gpui_kit::test]
fn shrink_arenas_and_clear_text_caches_allow_subsequent_window_draw(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        cx.text_system().clear_caches();
        cx.shrink_arenas();
    });
    // Opening and drawing a window after shrinking arenas must recreate
    // arena chunks cleanly without panicking on empty chunks.
    let vcx = cx.add_empty_window();
    vcx.update(|window, cx| {
        cx.text_system().clear_caches();
        window.refresh();
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn startup_reclaim_fires_once_after_settle_and_is_cancellable(cx: &mut gpui_kit::TestAppContext) {
    use std::sync::OnceLock;

    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    ROOT.get_or_init(|| {
        let tmp = tempfile::tempdir().expect("tempdir");
        let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
        tmp
    });

    cx.executor().allow_parking();
    let backend = irori_services::Backend::start_for_tests(|_, _| Vec::new())
        .expect("backend for startup reclaim test");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        schedule_startup_reclaim(cx);
        assert!(
            cx.try_global::<TrayReclaim>()
                .is_some_and(|r| r.0.is_some()),
            "startup reclaim should schedule one-shot task"
        );
        cancel_reclaim(cx);
        assert!(
            cx.try_global::<TrayReclaim>()
                .is_some_and(|r| r.0.is_none()),
            "cancel_reclaim must drop pending startup reclaim task"
        );
        // Re-schedule and verify it completes cleanly after STARTUP_RECLAIM_DELAY.
        schedule_startup_reclaim(cx);
    });
    cx.background_executor
        .advance_clock(STARTUP_RECLAIM_DELAY + Duration::from_millis(50));
    cx.run_until_parked();
    let vcx = cx.add_empty_window();
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}
