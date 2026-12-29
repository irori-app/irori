use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::{ExitStatus, Probe, Proc, WaitableChild, descendants, follow_with_start};

#[tokio::test]
async fn follow_with_start_defers_callback_until_started_probe_is_true() {
    let mut child = tokio::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .args(if cfg!(windows) {
            &["/d", "/c", "exit 0"][..]
        } else {
            &[][..]
        })
        .spawn()
        .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let started_flag = Arc::new(AtomicBool::new(false));
    let callback_fired = Arc::new(AtomicBool::new(false));

    // Probe 1: preparing (running=true, started=false);
    // Probe 2: game live (running=true, started=true);
    // Probe 3: game exited (running=false).
    let c = calls.clone();
    let s = started_flag.clone();
    let probe: Probe = Arc::new(move || match c.fetch_add(1, Ordering::SeqCst) {
        0 => true,
        1 => {
            s.store(true, Ordering::SeqCst);
            true
        }
        _ => false,
    });
    let s2 = started_flag.clone();
    let started_probe: Probe = Arc::new(move || s2.load(Ordering::SeqCst));
    let cb_flag = callback_fired.clone();
    let outcome = follow_with_start(
        &mut child,
        probe,
        Some(started_probe),
        None,
        None,
        Some(Box::new(move || {
            cb_flag.store(true, Ordering::SeqCst);
        })),
    )
    .await;
    assert!(outcome.started);
    assert!(callback_fired.load(Ordering::SeqCst));
}

#[tokio::test]
async fn follow_with_start_stops_immediately_when_cancelled_before_start() {
    let mut child = tokio::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .args(if cfg!(windows) {
            &["/d", "/c", "exit 0"][..]
        } else {
            &[][..]
        })
        .spawn()
        .unwrap();
    let cancel = irori_core::process::CancellationToken::new();
    cancel.cancel();
    let callback_fired = Arc::new(AtomicBool::new(false));
    let cb_flag = callback_fired.clone();
    let probe: Probe = Arc::new(|| false);
    let outcome = follow_with_start(
        &mut child,
        probe,
        None,
        None,
        Some(cancel),
        Some(Box::new(move || {
            cb_flag.store(true, Ordering::SeqCst);
        })),
    )
    .await;
    assert!(!outcome.started);
    assert!(!callback_fired.load(Ordering::SeqCst));
}

#[tokio::test]
async fn follow_with_start_supports_oneshot_waitable_child() {
    struct OneshotChild {
        rx: Option<tokio::sync::oneshot::Receiver<Option<ExitStatus>>>,
        cached: Option<Option<ExitStatus>>,
    }
    impl WaitableChild for OneshotChild {
        fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
            if let Some(s) = self.cached {
                return Some(s);
            }
            let rx = self.rx.as_mut()?;
            match rx.try_recv() {
                Ok(s) => {
                    self.rx = None;
                    self.cached = Some(s);
                    Some(s)
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                    self.rx = None;
                    self.cached = Some(None);
                    Some(None)
                }
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
            }
        }
        async fn wait_exit(&mut self) -> Option<ExitStatus> {
            if let Some(s) = self.cached {
                return s;
            }
            let rx = self.rx.as_mut()?;
            let s = rx.await.ok().flatten();
            self.rx = None;
            self.cached = Some(s);
            s
        }
    }

    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut child = OneshotChild {
        rx: Some(rx),
        cached: None,
    };
    let _ = tx.send(None);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let probe: Probe = Arc::new(move || c.fetch_add(1, Ordering::SeqCst) == 0);
    let outcome = follow_with_start(&mut child, probe, None, None, None, None).await;
    assert!(outcome.started);
}

#[tokio::test]
async fn follow_with_start_ends_when_game_exits_while_launcher_stays_open() {
    struct NeverExitingLauncher;
    impl WaitableChild for NeverExitingLauncher {
        fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
            None
        }
        async fn wait_exit(&mut self) -> Option<ExitStatus> {
            std::future::pending().await
        }
    }
    let mut launcher = NeverExitingLauncher;
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    // Poll 0: launcher open, game not started yet.
    // Poll 1: game running -> started=true.
    // Poll 2: game exited while launcher stays open -> returns immediately.
    let probe: Probe = Arc::new(move || matches!(c.fetch_add(1, Ordering::SeqCst), 1));
    let outcome = follow_with_start(&mut launcher, probe, None, None, None, None).await;
    assert!(outcome.started);
    assert!(outcome.exit.is_none());
}

fn proc(pid: u32, parent: u32, start: u64) -> Proc {
    Proc {
        pid,
        parent: Some(parent),
        start,
    }
}

#[test]
fn descendants_follow_a_chain_through_steps_that_exited() {
    // Launcher 10 started loader 11, which started the game 12; the game
    // later starts a helper 13, after the loader has exited.
    let mut known = HashMap::from([(10, None)]);
    let first = [proc(11, 10, 100), proc(500, 1, 50), proc(12, 11, 101)];
    assert_eq!(descendants(&first, &mut known, 99), [11, 12]);
    let later = [proc(12, 11, 101), proc(13, 12, 102), proc(500, 1, 50)];
    assert_eq!(descendants(&later, &mut known, 99), [12, 13]);
    assert!(descendants(&[proc(500, 1, 50)], &mut known, 99).is_empty());
}

#[test]
fn descendants_leave_out_reused_pids_and_older_processes() {
    let mut known = HashMap::from([(10, None)]);
    // 20 names the launcher as parent but started before it: its real
    // parent's pid was reused by the launcher.
    let table = [proc(20, 10, 90), proc(21, 10, 100)];
    assert_eq!(descendants(&table, &mut known, 99), [21]);
    // 21 exited and another program got its pid.
    assert!(descendants(&[proc(21, 1, 300)], &mut known, 99).is_empty());
    // The launcher's own pid, reused, isn't the game.
    assert!(descendants(&[proc(10, 1, 400)], &mut known, 99).is_empty());
}

#[test]
fn parse_stat_pgrp_handles_parens_spaces_and_non_utf8_comm() {
    use super::parse_stat_pgrp;

    assert_eq!(
        parse_stat_pgrp(b"42 (wine64-preloader) S 10 42 10 0 -1\n"),
        Some(42)
    );
    assert_eq!(
        parse_stat_pgrp(b"99 (Game (DX12) Main) R 12 777 12 0\n"),
        Some(777)
    );
    let mut non_utf8 = b"123 (".to_vec();
    non_utf8.extend_from_slice(&[
        0xff, 0xfe, b')', b' ', b'S', b' ', b'1', b' ', b'5', b'5', b'5', b' ', b'1',
    ]);
    assert_eq!(parse_stat_pgrp(&non_utf8), Some(555));
    assert_eq!(parse_stat_pgrp(b"123 (broken"), None);
    assert_eq!(parse_stat_pgrp(b"123 (ok) S 1 notanumber"), None);
}

#[tokio::test]
async fn first_gap_keeps_the_session_for_the_successor() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Launcher;
    impl WaitableChild for Launcher {
        fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
            None
        }
        async fn wait_exit(&mut self) -> Option<ExitStatus> {
            std::future::pending().await
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let probe: Probe = Arc::new(move || {
        [true, false, true, false]
            .get(c.fetch_add(1, Ordering::SeqCst))
            .copied()
            .unwrap_or(false)
    });
    let outcome = follow_with_start(&mut Launcher, probe, None, None, None, None).await;
    assert!(outcome.started);
    assert!(calls.load(Ordering::SeqCst) >= 4);
    assert!(outcome.ended_at.elapsed() >= std::time::Duration::from_secs(3));
}

#[test]
fn descendants_reject_children_of_recycled_processes() {
    let mut known = HashMap::from([(10, None), (11, Some(100))]);
    let table = [proc(11, 1, 150), proc(12, 11, 153), proc(13, 10, 90)];
    assert!(descendants(&table, &mut known, 99).is_empty());
    assert!(descendants(&[proc(12, 11, 153)], &mut known, 99).is_empty());
}

#[test]
fn folder_matching_checks_boundaries_and_birth_time() {
    let root = "/games/Hades";
    assert!(!super::runs_in(
        root,
        None,
        &["/games/Hades II/game".into()]
    ));
    assert!(super::runs_in(
        root,
        None,
        &[r"Z:\games\Hades\game.exe".into()]
    ));
    let mut evidence = super::Evidence {
        since: 90,
        ..Default::default()
    };
    let id = |started| super::ProcessId { pid: 11, started };
    assert!(!evidence.accept(id(80)));
    assert!(evidence.accept(id(100)));
    assert!(!evidence.accept(id(110)));
}
