//! "Minimize when a game starts" with "Close to tray": the window closes to
//! the tray while the game plays, as closing it there does, and opens again
//! where it was once that game has ended.
//!
//! Closing to the tray drops the main window and its `AppShell`, so the
//! games the window was hidden for are kept here, beside the window and the
//! tray, and the app follows the "playing" statuses to bring it back. The
//! window is brought back only for a hide this module did: one the user
//! opened meanwhile (the tray, another launch of Irori) forgets it, and a
//! window already in the tray before the launch was never hidden here.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyWindowHandle, App, BackgroundExecutor, Global, Task};
use irori_core::GameId;
use irori_ui::{Route, models::models, nav};
use parking_lot::{Condvar, Mutex};

use crate::AppHandles;

/// What starting a game does to the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnLaunch {
    /// Leave it as it is.
    Stay,
    /// Minimize it to the taskbar or dock.
    Minimize,
    /// Close it to the tray.
    HideToTray,
}

/// What a game starting does with "Minimize when a game starts" (`enabled`).
/// Big Picture stays fullscreen behind the game, so the compositor gives it
/// the focus back when the game exits; a window this already handled for a
/// game stays as it is. The tray is used when `tray_hide` says it can be
/// (see [`can_hide_to_tray`]), else the window minimizes as it always has.
pub fn on_launch(enabled: bool, big_picture: bool, already: bool, tray_hide: bool) -> OnLaunch {
    if !enabled || big_picture || already {
        OnLaunch::Stay
    } else if tray_hide {
        OnLaunch::HideToTray
    } else {
        OnLaunch::Minimize
    }
}

/// Whether the window may close to the tray for a game: the user keeps Irori
/// there on close, a tray icon is running to come back from, and this isn't
/// Steam's Game Mode, which shows no tray.
pub fn can_hide_to_tray(exit_to_tray: bool, tray_running: bool, steam_game_mode: bool) -> bool {
    exit_to_tray && tray_running && !steam_game_mode
}

/// Whether the window hidden for `hidden_for` should open again: none of
/// those games is still playing. Games started while it was hidden don't
/// keep it there; the user started them without the window.
pub fn should_restore<'a>(
    hidden_for: &[GameId],
    mut playing: impl Iterator<Item = &'a GameId>,
) -> bool {
    !hidden_for.is_empty() && !playing.any(|id| hidden_for.contains(id))
}

/// The window closed to the tray for these games, showing `route`.
#[derive(Debug, Clone)]
pub struct Hidden {
    pub games: Vec<GameId>,
    pub route: Route,
}

struct TrayHide(Arc<Mutex<AppHandles>>);

impl Global for TrayHide {}

struct TrayReclaim(Option<Task<()>>);

impl Global for TrayReclaim {}

/// Cancel any pending or active tray-hide memory reclaim sweep.
///
/// Called when reopening the main window (and before scheduling a new sweep)
/// so a pending settle timer does not fire prematurely after a rapid
/// close/reopen cycle and any GPUI workers waiting at the reclaim rendezvous
/// wake immediately.
pub fn cancel_reclaim(cx: &mut App) {
    if cx.try_global::<TrayReclaim>().is_some() {
        cx.global_mut::<TrayReclaim>().0 = None;
    }
}

/// Make hiding to the tray available to the shell and bring the window back
/// when the games it was hidden for end.
pub fn install(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    cx.set_global(TrayHide(app.clone()));
    let statuses = models(cx).statuses.clone();
    cx.observe(&statuses, move |statuses, cx| {
        let hidden = {
            let mut handles = app.lock();
            let restore = handles
                .hidden
                .as_ref()
                .is_some_and(|hidden| should_restore(&hidden.games, statuses.read(cx).playing()));
            if !restore {
                return;
            }
            handles.hidden.take()
        };
        let Some(hidden) = hidden else {
            return;
        };
        crate::open_main_window(&app, cx);
        nav::navigator(cx).update(cx, |n, cx| n.replace(hidden.route, cx));
    })
    .detach();
}

/// Whether a system tray icon is running and usable on this desktop.
pub fn tray_running(cx: &App) -> bool {
    let Some(TrayHide(app)) = cx.try_global::<TrayHide>() else {
        return false;
    };
    app.lock().tray.is_some()
        && !irori_core::platform::in_steam_gamepad_ui()
        && !irori_core::platform::in_standalone_session()
}

/// Whether a game starting may close the window to the tray now.
pub fn available(cx: &App) -> bool {
    let Some(TrayHide(app)) = cx.try_global::<TrayHide>() else {
        return false;
    };
    let tray_running = app.lock().tray.is_some();
    can_hide_to_tray(
        irori_ui::backend(cx).settings.app().exit_to_tray,
        tray_running,
        irori_core::platform::in_steam_gamepad_ui()
            || irori_core::platform::in_standalone_session(),
    )
}

/// Note that the window is closing to the tray for `games`, to open again
/// on `route` when they have ended.
pub fn note(games: Vec<GameId>, route: Route, cx: &App) {
    if let Some(TrayHide(app)) = cx.try_global::<TrayHide>() {
        app.lock().hidden = Some(Hidden { games, route });
    }
}

/// Quit when the main window closes, unless the user keeps Irori in the tray.
/// Other windows (the in-game overlay) come and go without either.
pub fn install_quit_on_close(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    cx.on_window_closed(move |cx, closed| {
        // The quick launcher comes and goes; Irori stays for its games.
        if crate::quick_launch::is_launcher(closed, cx) {
            return;
        }
        let main = app
            .lock()
            .window
            .map(|w| AnyWindowHandle::from(w).window_id());
        if main.is_some_and(|id| id != closed) {
            return;
        }
        let keep = {
            let handles = app.lock();
            handles.tray.is_some() && irori_ui::backend(cx).settings.app().exit_to_tray
        };
        app.lock().window = None;
        if !keep && cx.windows().is_empty() {
            cx.quit();
            return;
        }
        if keep && cx.windows().is_empty() {
            clear_caches_for_tray(cx);
        }
        reclaim_after_tray_hide(cx);
    })
    .detach();
}

/// Drop discardable UI and store caches that outlive `AppShell` while Irori
/// rests in the system tray.
fn clear_caches_for_tray(cx: &mut App) {
    irori_ui::ambient_media::suspend_all(cx);
    #[cfg(feature = "feature-discover")]
    irori_discover::clear_deals_cache(cx);
    #[cfg(feature = "feature-extensions")]
    irori_extensions_ui::clear_volatile_caches(cx);
    irori_ui::models::clear_volatile_caches(cx);
    irori_settings::clear_winetricks_cache();
    irori_ui::backend(cx).clear_volatile_caches();
    #[cfg(feature = "store-steam")]
    if let Some(steam) = crate::stores::STEAM.get() {
        steam.clear_details_cache();
    }
    #[cfg(feature = "store-recomp")]
    if let Some(recomp) = crate::stores::RECOMP.get() {
        recomp.clear_catalog_cache();
    }
    irori_extras::anticheat::clear_cache();
    cx.text_system().clear_caches();
    cx.shrink_arenas();
}

/// Delay before running the deferred tray-hide memory reclaim pass.
const TRAY_RECLAIM_DELAY: Duration = Duration::from_millis(150);
/// One-shot settle delay after initial store load so first-frame paint,
/// shader compilation, and background startup tasks finish before shrinking
/// GPUI arenas and sweeping allocator heaps.
const STARTUP_RECLAIM_DELAY: Duration = Duration::from_secs(2);
/// Settle window after an art burst drains before sweeping allocator arenas,
/// so rapid browsing never stalls the UI thread or GPUI decode workers.
const ART_BURST_RECLAIM_DELAY: Duration = Duration::from_millis(400);
/// Upper bound a GPUI worker waits at the reclaim rendezvous when another
/// worker in the pool is busy, avoiding deadlocks and busy-waiting.
const WORKER_RENDEZVOUS_TIMEOUT: Duration = Duration::from_millis(25);
const MIN_WORKER_SWEEP: usize = 2;
/// Matches `crates/gpui-pre-linux/src/linux/dispatcher.rs`'s `MAX_THREADS = 4`
/// on Linux so the tray-hide rendezvous completes immediately without waiting
/// for `WORKER_RENDEZVOUS_TIMEOUT`.
#[cfg(target_os = "linux")]
const MAX_WORKER_SWEEP: usize = 4;
#[cfg(not(target_os = "linux"))]
const MAX_WORKER_SWEEP: usize = 32;

fn worker_sweep_count() -> usize {
    std::thread::available_parallelism()
        .map_or(MIN_WORKER_SWEEP, std::num::NonZeroUsize::get)
        .clamp(MIN_WORKER_SWEEP, MAX_WORKER_SWEEP)
}

#[derive(Default)]
struct RendezvousState {
    arrived: usize,
    done: bool,
}

struct Rendezvous {
    state: Mutex<RendezvousState>,
    cvar: Condvar,
}

impl Rendezvous {
    fn new() -> Self {
        Self {
            state: Mutex::new(RendezvousState::default()),
            cvar: Condvar::new(),
        }
    }

    fn cancel(&self) {
        let mut guard = self.state.lock();
        if !guard.done {
            guard.done = true;
            self.cvar.notify_all();
        }
    }
}

struct CancelOnDrop(Arc<Rendezvous>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn rendezvous_reclaim(
    rendezvous: &Rendezvous,
    count: usize,
    timeout: Duration,
    reclaim: &dyn Fn(),
) {
    if rendezvous.state.lock().done {
        return;
    }
    reclaim();
    let deadline = Instant::now() + timeout;
    let mut guard = rendezvous.state.lock();
    guard.arrived += 1;
    if guard.arrived >= count {
        guard.done = true;
        rendezvous.cvar.notify_all();
    } else {
        while !guard.done {
            if rendezvous.cvar.wait_until(&mut guard, deadline).timed_out() {
                guard.done = true;
                rendezvous.cvar.notify_all();
                break;
            }
        }
    }
}

/// Dispatch `reclaim` across up to `count` idle GPUI background workers using a
/// bounded condvar rendezvous so each idle worker drains its `mimalloc` v3
/// thread-local heap without spinning or blocking the main thread.
async fn run_worker_sweep(
    bg: &BackgroundExecutor,
    count: usize,
    timeout: Duration,
    reclaim: impl Fn() + Send + Sync + 'static,
) -> usize {
    if count == 0 {
        return 0;
    }
    let rendezvous = Arc::new(Rendezvous::new());
    let reclaim = Arc::new(reclaim);
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let rendezvous = Arc::clone(&rendezvous);
            let reclaim = Arc::clone(&reclaim);
            bg.spawn(async move {
                rendezvous_reclaim(&rendezvous, count, timeout, &*reclaim);
            })
        })
        .collect();
    // Declared after `tasks` so dropping this future cancels the rendezvous
    // first, immediately waking any parked GPUI workers.
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&rendezvous));
    for task in tasks {
        task.await;
    }
    rendezvous.state.lock().arrived
}

/// Dispatch `reclaim` across up to `count` idle Tokio async worker threads on
/// `backend`'s `irori-io` runtime (plus one Tokio blocking-pool thread) using a
/// bounded condvar rendezvous so every async worker drains its `mimalloc` v3
/// thread-local heap without spinning or stalling the UI thread.
async fn run_tokio_worker_sweep(
    backend: &irori_services::Backend,
    count: usize,
    timeout: Duration,
    reclaim: impl Fn() + Send + Sync + 'static,
) -> usize {
    let reclaim = Arc::new(reclaim);
    let (done_tx, done_rx) = futures::channel::oneshot::channel();
    let blocking_reclaim = Arc::clone(&reclaim);
    let worker_backend = backend.clone();
    let rendezvous = Arc::new(Rendezvous::new());
    let sweep_rendezvous = Arc::clone(&rendezvous);
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&rendezvous));

    backend.spawn(async move {
        let blocking = irori_core::task::spawn_blocking(move || blocking_reclaim());
        let mut handles = Vec::with_capacity(count);
        for _ in 0..count {
            let r = Arc::clone(&sweep_rendezvous);
            let f = Arc::clone(&reclaim);
            handles.push(worker_backend.spawn(async move {
                rendezvous_reclaim(&r, count, timeout, &*f);
            }));
        }
        for handle in handles {
            let _ = handle.await;
        }
        let _ = blocking.await;
        let _ = done_tx.send(sweep_rendezvous.state.lock().arrived);
    });

    done_rx.await.unwrap_or(0)
}

async fn sweep_background_pools(
    bg: &BackgroundExecutor,
    backend: &irori_services::Backend,
    label: &'static str,
) {
    let (gpui_swept, tokio_swept) = futures::join!(
        run_worker_sweep(
            bg,
            worker_sweep_count(),
            WORKER_RENDEZVOUS_TIMEOUT,
            irori_core::util::release_freed_memory,
        ),
        run_tokio_worker_sweep(
            backend,
            irori_services::IO_WORKER_THREADS,
            WORKER_RENDEZVOUS_TIMEOUT,
            irori_core::util::release_freed_memory,
        ),
    );
    crate::allocator::advise_nohugepage();
    tracing::debug!(
        label,
        gpui_workers_swept = gpui_swept,
        tokio_workers_swept = tokio_swept,
        "completed executor memory reclaim"
    );
    crate::allocator::log_stats(label);
}

/// Sweep freed `mimalloc` v3 pages across every active executor immediately
/// (main UI thread, GPUI background workers, Tokio async workers, and Tokio
/// blocking pool) with zero timers and zero UI-thread blocking.
pub fn sweep_executors(cx: &mut App, label: &'static str) {
    cancel_reclaim(cx);
    cx.shrink_arenas();
    irori_core::util::release_freed_memory();
    let Some(backend) = cx
        .try_global::<irori_ui::state::AppState>()
        .map(|_| irori_ui::backend(cx))
    else {
        return;
    };
    let bg = cx.background_executor().clone();
    let task = cx.spawn(async move |_cx| sweep_background_pools(&bg, &backend, label).await);
    cx.set_global(TrayReclaim(Some(task)));
}

fn schedule_delayed_reclaim(cx: &mut App, delay: Duration, label: &'static str) {
    cancel_reclaim(cx);
    let Some(backend) = cx
        .try_global::<irori_ui::state::AppState>()
        .map(|_| irori_ui::backend(cx))
    else {
        return;
    };
    let bg = cx.background_executor().clone();
    let task = cx.spawn(async move |cx| {
        bg.timer(delay).await;
        cx.update(|cx| cx.shrink_arenas());
        irori_core::util::release_freed_memory();
        sweep_background_pools(&bg, &backend, label).await;
    });
    cx.set_global(TrayReclaim(Some(task)));
}

/// Schedule a one-shot post-startup memory reclaim after initial paint,
/// shader compilation, and startup background tasks settle. Cancels cleanly on
/// tray hide, route leave, or art-burst reclaim and leaves zero timers once done.
pub fn schedule_startup_reclaim(cx: &mut App) {
    schedule_delayed_reclaim(cx, STARTUP_RECLAIM_DELAY, "startup_settled");
}

/// Schedule a one-shot allocator sweep after an art burst settles so rapid
/// scrolling/hero switching is never interrupted by `mi_collect` or worker
/// rendezvous barriers. Cancels any pending reclaim and leaves zero timers once done.
pub fn schedule_art_burst_reclaim(cx: &mut App) {
    schedule_delayed_reclaim(cx, ART_BURST_RECLAIM_DELAY, "art_burst_done");
}

/// Reclaim freed allocator pages after the main window closes to the tray:
/// once right after the close drops `Window`/`AppShell`, and again after ~150 ms
/// across all executors if still hidden.
fn reclaim_after_tray_hide(cx: &mut App) {
    cancel_reclaim(cx);
    let bg = cx.background_executor().clone();
    let backend = irori_ui::backend(cx).clone();
    let task = cx.spawn(async move |cx| {
        cx.update(|cx| {
            if cx.windows().is_empty() {
                cx.shrink_arenas();
            }
        });
        irori_core::util::release_freed_memory();
        crate::allocator::advise_nohugepage();
        crate::allocator::log_stats("tray_hide_main");

        bg.timer(TRAY_RECLAIM_DELAY).await;
        if !cx.update(|cx| cx.windows().is_empty()) {
            return;
        }
        irori_core::util::release_freed_memory();
        sweep_background_pools(&bg, &backend, "tray_hide_workers").await;
    });
    cx.set_global(TrayReclaim(Some(task)));
}

#[cfg(test)]
mod tests {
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
    fn startup_reclaim_fires_once_after_settle_and_is_cancellable(
        cx: &mut gpui_kit::TestAppContext,
    ) {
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
}
