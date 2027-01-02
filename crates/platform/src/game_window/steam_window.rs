//! Politely closing Steam's main window back to the system tray on Linux once
//! a launched Steam game has started (for example after Vulkan shader
//! pre-caching finishes), without shutting down or signaling the Steam daemon.

use std::collections::HashSet;
use std::future::Future;
use std::time::Duration;

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;

use super::{OpenWindow, WindowRef};

/// Bounded retry delays after the immediate pass (4 attempts total, `<= 4.5s`).
const RETRY_DELAYS: [Duration; 3] = [Duration::from_millis(1500); 3];

/// Whether `app` is a known Linux Steam client window class / desktop ID
/// (native, Flatpak `com.valvesoftware.Steam`, or Snap), never a game window
/// such as `steam_app_<id>` or `steam_proton`.
fn is_steam_client_class(app: &str) -> bool {
    matches!(
        app.trim().to_ascii_lowercase().as_str(),
        "steam" | "steamwebhelper" | "com.valvesoftware.steam"
    )
}

/// Whether `window` is Steam's main client window (exact `"Steam"` title and
/// client class), excluding Irori, Steam dialogs/chat/Big Picture, and any
/// running game PID.
fn is_steam_main_window(window: &OpenWindow, exclude_pids: &HashSet<u32>) -> bool {
    !window.is_irori
        && is_steam_client_class(&window.app)
        && window.title.trim() == "Steam"
        && window.pid.is_none_or(|pid| !exclude_pids.contains(&pid))
}

/// Select deduplicated Steam main window references in discovery order.
fn select_steam_main_windows(
    windows: &[OpenWindow],
    exclude_pids: &HashSet<u32>,
) -> Vec<WindowRef> {
    let mut seen = HashSet::new();
    windows
        .iter()
        .filter(|w| is_steam_main_window(w, exclude_pids))
        .filter(|w| seen.insert(w.id.clone()))
        .map(|w| w.id.clone())
        .collect()
}

/// Attempt to politely close Steam's main window immediately and then up to
/// `retry_delays.len()` additional times, stopping on the first attempt that
/// closes at least one window or as soon as `cancel` fires.
async fn close_steam_main_windows_with<L, LFut, C, CFut>(
    exclude_pids: &HashSet<u32>,
    cancel: &CancellationToken,
    retry_delays: &[Duration],
    mut list: L,
    mut close: C,
) -> usize
where
    L: FnMut() -> LFut,
    LFut: Future<Output = Vec<OpenWindow>>,
    C: FnMut(WindowRef) -> CFut,
    CFut: Future<Output = Result<()>>,
{
    for attempt in 0..=retry_delays.len() {
        if cancel.is_cancelled() {
            return 0;
        }
        let windows = list().await;
        let targets = select_steam_main_windows(&windows, exclude_pids);
        let mut closed = 0usize;
        for id in targets {
            match close(id.clone()).await {
                Ok(()) => closed += 1,
                Err(e) => {
                    tracing::debug!(?id, "closing Steam main window failed: {e:#}");
                }
            }
        }
        if closed > 0 {
            return closed;
        }
        if let Some(&delay) = retry_delays.get(attempt) {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return 0,
                () = tokio::time::sleep(delay) => {}
            }
        }
    }
    0
}

/// Politely close Steam's main window back to the system tray on Linux,
/// stopping on the first closed window, when `cancel` fires, or after the
/// bounded 4.5s retry window. Never kills the Steam client daemon.
#[cfg(target_os = "linux")]
pub async fn close_steam_main_window(
    exclude_pids: HashSet<u32>,
    cancel: CancellationToken,
) -> usize {
    close_steam_main_windows_with(
        &exclude_pids,
        &cancel,
        &RETRY_DELAYS,
        super::open_linux::list_steam_candidate_windows,
        |id| async move { super::open_linux::close_open(&id).await },
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn win(id: WindowRef, app: &str, title: &str, pid: Option<u32>) -> OpenWindow {
        OpenWindow {
            id,
            title: title.into(),
            app: app.into(),
            pid,
            focused: false,
            is_irori: false,
        }
    }

    #[test]
    fn retry_schedule_is_strictly_bounded() {
        assert_eq!(RETRY_DELAYS.len(), 3);
        let total: Duration = RETRY_DELAYS.iter().copied().sum();
        assert_eq!(total, Duration::from_millis(4500));
    }

    #[test]
    fn matches_only_steam_main_client_windows_across_native_flatpak_and_snap() {
        let exclude = HashSet::from([4242]);

        // Positive matches: native, steamwebhelper, Flatpak desktop ID, padded whitespace, no PID.
        assert!(is_steam_main_window(
            &win(WindowRef::X11(1), "steam", "Steam", Some(100)),
            &exclude
        ));
        assert!(is_steam_main_window(
            &win(
                WindowRef::Hyprland("0x1".into()),
                "Steam",
                " Steam ",
                Some(101)
            ),
            &exclude
        ));
        assert!(is_steam_main_window(
            &win(WindowRef::Sway(7), "steamwebhelper", "Steam", None),
            &exclude
        ));
        assert!(is_steam_main_window(
            &win(
                WindowRef::X11(2),
                "com.valvesoftware.Steam",
                "Steam",
                Some(2)
            ),
            &exclude
        ));

        // Negative matches: games, browsers, Steam secondary dialogs, Big Picture, untitled helpers, Irori, excluded PIDs.
        let rejected = [
            win(WindowRef::X11(10), "steam_app_1091500", "Steam", Some(200)),
            win(WindowRef::X11(11), "steam_proton", "Steam", Some(201)),
            win(WindowRef::X11(12), "firefox", "Steam", Some(202)),
            win(WindowRef::X11(13), "chromium", "Steam", Some(203)),
            win(WindowRef::X11(14), "steam", "Friends List", Some(204)),
            win(
                WindowRef::X11(15),
                "steam",
                "Steam Big Picture Mode",
                Some(205),
            ),
            win(WindowRef::X11(16), "steam", "Steam Settings", Some(206)),
            win(WindowRef::X11(17), "steam", "Sign in to Steam", Some(207)),
            win(
                WindowRef::X11(18),
                "steam",
                "Processing Vulkan shaders",
                Some(208),
            ),
            // Untitled X11 helper windows fall back to lowercase app class (`steam`).
            win(WindowRef::X11(19), "steam", "steam", Some(209)),
            win(
                WindowRef::X11(20),
                "steamwebhelper",
                "steamwebhelper",
                Some(210),
            ),
            // Excluded running game PID.
            win(WindowRef::X11(21), "steam", "Steam", Some(4242)),
            // Irori window flag.
            OpenWindow {
                is_irori: true,
                ..win(WindowRef::X11(22), "steam", "Steam", Some(211))
            },
        ];
        for candidate in &rejected {
            assert!(
                !is_steam_main_window(candidate, &exclude),
                "unexpectedly matched {candidate:?}"
            );
        }
    }

    #[test]
    fn selects_deduplicated_steam_windows_in_order() {
        let windows = vec![
            win(WindowRef::X11(1), "firefox", "Steam", Some(10)),
            win(WindowRef::X11(2), "steam", "Steam", Some(20)),
            win(WindowRef::X11(2), "steam", "Steam", Some(20)),
            win(WindowRef::X11(3), "steam", "Friends List", Some(20)),
            win(WindowRef::X11(4), "steamwebhelper", "Steam", Some(21)),
        ];
        assert_eq!(
            select_steam_main_windows(&windows, &HashSet::new()),
            vec![WindowRef::X11(2), WindowRef::X11(4)]
        );
    }

    #[tokio::test]
    async fn closes_immediately_on_first_attempt_without_extra_polls() {
        let probes = Arc::new(AtomicUsize::new(0));
        let closed_ids = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let cancel = CancellationToken::new();

        let p = probes.clone();
        let c = closed_ids.clone();
        let count = close_steam_main_windows_with(
            &HashSet::new(),
            &cancel,
            &[Duration::from_secs(60); 3],
            move || {
                p.fetch_add(1, Ordering::SeqCst);
                async { vec![win(WindowRef::X11(77), "steam", "Steam", Some(500))] }
            },
            move |id| {
                let c = c.clone();
                async move {
                    c.lock().push(id);
                    Ok(())
                }
            },
        )
        .await;

        assert_eq!(count, 1);
        assert_eq!(probes.load(Ordering::SeqCst), 1);
        assert_eq!(*closed_ids.lock(), vec![WindowRef::X11(77)]);
    }

    #[tokio::test]
    async fn retries_until_steam_window_appears_then_stops() {
        let probes = Arc::new(AtomicUsize::new(0));
        let closed_ids = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let cancel = CancellationToken::new();

        let p = probes.clone();
        let c = closed_ids.clone();
        let count = close_steam_main_windows_with(
            &HashSet::new(),
            &cancel,
            &[Duration::from_millis(1); 3],
            move || {
                let n = p.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n >= 2 {
                        vec![win(
                            WindowRef::Hyprland("0xabc".into()),
                            "steam",
                            "Steam",
                            Some(99),
                        )]
                    } else {
                        vec![win(
                            WindowRef::Hyprland("0x111".into()),
                            "steam_app_620",
                            "Portal 2",
                            Some(100),
                        )]
                    }
                }
            },
            move |id| {
                let c = c.clone();
                async move {
                    c.lock().push(id);
                    Ok(())
                }
            },
        )
        .await;

        assert_eq!(count, 1);
        assert_eq!(probes.load(Ordering::SeqCst), 3);
        assert_eq!(
            *closed_ids.lock(),
            vec![WindowRef::Hyprland("0xabc".into())]
        );
    }

    #[tokio::test]
    async fn stops_immediately_when_cancelled_during_retry_sleep() {
        let probes = Arc::new(AtomicUsize::new(0));
        let cancel = CancellationToken::new();
        let cancel_trigger = cancel.clone();

        let p = probes.clone();
        let count = close_steam_main_windows_with(
            &HashSet::new(),
            &cancel,
            &[Duration::from_secs(60); 3],
            move || {
                p.fetch_add(1, Ordering::SeqCst);
                let trigger = cancel_trigger.clone();
                async move {
                    trigger.cancel();
                    Vec::new()
                }
            },
            |_| async { Ok(()) },
        )
        .await;

        assert_eq!(count, 0);
        assert_eq!(probes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn caps_attempts_and_continues_past_individual_close_errors() {
        // Exhausting all 4 attempts when Steam never maps a window returns 0.
        let probes = Arc::new(AtomicUsize::new(0));
        let p = probes.clone();
        let none = close_steam_main_windows_with(
            &HashSet::new(),
            &CancellationToken::new(),
            &[Duration::from_millis(1); 3],
            move || {
                p.fetch_add(1, Ordering::SeqCst);
                async { Vec::new() }
            },
            |_| async { Ok(()) },
        )
        .await;
        assert_eq!(none, 0);
        assert_eq!(probes.load(Ordering::SeqCst), 4);

        // If the first matched window errors on close, the second is still closed.
        let attempted = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let a = attempted.clone();
        let closed = close_steam_main_windows_with(
            &HashSet::new(),
            &CancellationToken::new(),
            &[Duration::from_millis(1); 3],
            || async {
                vec![
                    win(WindowRef::X11(1), "steam", "Steam", Some(10)),
                    win(WindowRef::X11(2), "steamwebhelper", "Steam", Some(11)),
                ]
            },
            move |id| {
                let a = a.clone();
                async move {
                    a.lock().push(id.clone());
                    if id == WindowRef::X11(1) {
                        anyhow::bail!("stale XID");
                    }
                    Ok(())
                }
            },
        )
        .await;
        assert_eq!(closed, 1);
        assert_eq!(
            *attempted.lock(),
            vec![WindowRef::X11(1), WindowRef::X11(2)]
        );
    }
}
