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

/// Whether a headless silent-launch session should quit after a game exits:
/// true only when Irori started hidden for a silent launch, a game has exited,
/// initial tray setup settled with no tray icon, no main window is open, no
/// games are still running or finishing, and no downloads are active.
pub fn should_quit_after_silent_exit(
    silent_launch_exited: bool,
    tray_settled: bool,
    has_window: bool,
    has_tray: bool,
    has_running_games: bool,
    has_active_downloads: bool,
) -> bool {
    silent_launch_exited
        && tray_settled
        && !has_window
        && !has_tray
        && !has_running_games
        && !has_active_downloads
}

/// Quit cleanly after a trayless silent game launch finishes its session and
/// post-exit teardown, when no window, tray icon, running game, or active
/// download remains.
pub(crate) fn maybe_quit_after_silent_exit(
    app: &Arc<Mutex<AppHandles>>,
    tx: &futures::channel::mpsc::UnboundedSender<crate::ShellCommand>,
    cx: &App,
) {
    let (silent_launch_exited, tray_settled, has_window, has_tray) = {
        let handles = app.lock();
        (
            handles.silent_launch_started && handles.silent_game_exited,
            handles.tray_settled,
            handles.window.is_some(),
            handles.tray.is_some(),
        )
    };
    if !silent_launch_exited || !tray_settled || has_window || has_tray {
        return;
    }
    let b = irori_ui::backend(cx);
    let has_running =
        !b.running_games().is_empty() || models(cx).statuses.read(cx).playing().next().is_some();
    let has_downloads = !b.downloads().active.is_empty();
    if should_quit_after_silent_exit(
        silent_launch_exited,
        tray_settled,
        has_window,
        has_tray,
        has_running,
        has_downloads,
    ) && let Err(e) = tx.unbounded_send(crate::ShellCommand::Quit)
    {
        tracing::debug!("quitting after trayless silent game exit failed: {e}");
    }
}

/// Make hiding to the tray available to the shell and bring the window back
/// when the games it was hidden for end.
pub fn install(
    app: Arc<Mutex<AppHandles>>,
    tx: futures::channel::mpsc::UnboundedSender<crate::ShellCommand>,
    cx: &mut App,
) {
    cx.set_global(TrayHide(app.clone()));
    let statuses = models(cx).statuses.clone();
    let (app_statuses, tx_statuses) = (app.clone(), tx.clone());
    cx.observe(&statuses, move |statuses, cx| {
        let hidden = {
            let mut handles = app_statuses.lock();
            let restore = handles
                .hidden
                .as_ref()
                .is_some_and(|hidden| should_restore(&hidden.games, statuses.read(cx).playing()));
            if restore { handles.hidden.take() } else { None }
        };
        if let Some(hidden) = hidden {
            crate::open_main_window(&app_statuses, cx);
            nav::navigator(cx).update(cx, |n, cx| n.replace(hidden.route, cx));
            return;
        }
        maybe_quit_after_silent_exit(&app_statuses, &tx_statuses, cx);
    })
    .detach();
    let sessions = models(cx).sessions.clone();
    cx.observe(&sessions, move |sessions, cx| {
        // Read without draining so `shell.rs` still sees crash recovery entries
        // if the user later opens the window while Irori stays in the tray.
        if sessions.read(cx).exited.is_empty() {
            return;
        }
        {
            let mut handles = app.lock();
            if !handles.silent_launch_started || handles.window.is_some() {
                return;
            }
            handles.silent_game_exited = true;
        }
        maybe_quit_after_silent_exit(&app, &tx, cx);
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
#[path = "tray_hide_tests.rs"]
mod tests;
