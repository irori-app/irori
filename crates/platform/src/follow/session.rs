//! Bounded process handoffs. Keep the original session and clock while
//! waiting for a possible successor. A confirmed final exit is timestamped
//! at the first missing sample, before any waits or teardown.

use super::{
    FolderWatcher, KERNEL_WAIT, POLL, Probe, START_GRACE, START_POLL, WaitFn, WaitableChild,
};
use irori_core::activity::{Phase, ProcessId, Update};
use irori_core::process::CancellationToken;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Sample {
    present: bool,
    confirmed: bool,
    failed: bool,
    restarting: bool,
    process: Option<ProcessId>,
}

pub struct SessionProbe {
    sample: Arc<dyn Fn(bool) -> Sample + Send + Sync>,
    wait: Option<WaitFn>,
}

impl SessionProbe {
    pub fn store(watch: Arc<dyn irori_core::GameWatch>) -> Self {
        let waiter = watch.clone();
        Self {
            sample: Arc::new(move |playing| {
                let present = watch.running();
                Sample {
                    present,
                    confirmed: present && (playing || watch.started()),
                    failed: watch.probe_failed(),
                    restarting: watch.restarting(),
                    process: watch.process(),
                }
            }),
            wait: Some(Arc::new(move |d| waiter.wait_for_exit(d))),
        }
    }

    pub fn folder(folder: String) -> Self {
        let watcher = FolderWatcher::new(folder);
        watcher.evidence.lock().since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs().saturating_sub(3));
        #[cfg(target_os = "linux")]
        let wait = {
            let w = watcher.clone();
            Some(Arc::new(move |d| w.wait_for_exit(d)) as WaitFn)
        };
        #[cfg(not(target_os = "linux"))]
        let wait = None;
        Self {
            sample: Arc::new(move |_| {
                let present = watcher.is_running();
                let evidence = watcher.evidence.lock();
                Sample {
                    present,
                    confirmed: present,
                    process: evidence.current,
                    failed: evidence.failed,
                    ..Default::default()
                }
            }),
            wait,
        }
    }
}

pub struct Signals {
    pub activity: Update,
    pub stopping: Probe,
}

pub struct FollowOutcome {
    pub exit: Option<ExitStatus>,
    pub started: bool,
    pub ended_at: Instant,
}

/// Early wrappers and uncertain observations get another chance. Once
/// established, a clean game exit never incurs a fixed grace period.
fn grace(age: Option<Duration>, failed: bool, restarting: bool, stopping: bool) -> Duration {
    if stopping {
        Duration::ZERO
    } else if restarting {
        Duration::from_secs(30)
    } else if failed || age.is_none() {
        Duration::from_secs(9)
    } else if age.is_some_and(|elapsed| elapsed < Duration::from_secs(30)) {
        Duration::from_secs(3)
    } else {
        Duration::ZERO
    }
}

pub async fn follow_with_start<C: WaitableChild>(
    child: &mut C,
    probe: Probe,
    started_probe: Option<Probe>,
    wait: Option<WaitFn>,
    cancel: Option<CancellationToken>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
) -> FollowOutcome {
    let sample = Arc::new(move |playing: bool| {
        let present = probe();
        Sample {
            present,
            confirmed: present && (playing || started_probe.as_ref().is_none_or(|f| f())),
            ..Default::default()
        }
    });
    follow_session(
        child,
        SessionProbe { sample, wait },
        cancel,
        on_started,
        None,
    )
    .await
}

pub async fn follow_session<C: WaitableChild>(
    child: &mut C,
    probe: SessionProbe,
    cancel: Option<CancellationToken>,
    on_started: Option<Box<dyn FnOnce() + Send>>,
    signals: Option<Signals>,
) -> FollowOutcome {
    follow_with_timeout(child, probe, cancel, on_started, signals, START_GRACE).await
}

async fn follow_with_timeout<C: WaitableChild>(
    child: &mut C,
    probe: SessionProbe,
    cancel: Option<CancellationToken>,
    mut on_started: Option<Box<dyn FnOnce() + Send>>,
    signals: Option<Signals>,
    start_timeout: Duration,
) -> FollowOutcome {
    let started = Instant::now();
    let mut seen = false;
    let mut confirmed = None;
    let mut launcher: Option<(Option<ExitStatus>, Instant)> = None;
    let mut gap: Option<(Instant, Duration)> = None;
    loop {
        let playing = confirmed.is_some();
        let stable = playing && gap.is_none();
        let waited = if stable && let Some(w) = probe.wait.clone() {
            irori_core::task::spawn_blocking(move || w(KERNEL_WAIT))
                .await
                .unwrap_or(false)
        } else {
            false
        };
        if waited {
            if launcher.is_none()
                && let Some(status) = child.try_wait_exit()
            {
                launcher = Some((status, Instant::now()));
            }
        } else {
            let poll = if stable { POLL } else { START_POLL };
            let cancelled = async {
                if let Some(token) = &cancel {
                    token.cancelled().await;
                } else {
                    std::future::pending::<()>().await;
                }
            };
            tokio::select! {
                biased;
                ()=cancelled, if !playing => {
                    return FollowOutcome{exit:launcher.and_then(|(s,_)|s),started:false,ended_at:Instant::now()};
                }
                status=child.wait_exit(),if launcher.is_none()=>launcher=Some((status,Instant::now())),
                ()=tokio::time::sleep(poll)=>{}
            }
        }
        let sample = probe.sample.clone();
        let s = irori_core::task::spawn_blocking(move || sample(playing))
            .await
            .unwrap_or_else(|_| Sample {
                failed: true,
                ..Default::default()
            });
        let now = Instant::now();
        if s.present && !s.failed {
            seen = true;
            gap = None;
            if s.confirmed {
                if confirmed.is_none() {
                    confirmed = Some(now);
                    if let Some(cb) = on_started.take() {
                        cb();
                    }
                }
                if let Some(signals) = &signals {
                    signals.activity.transition(Phase::Playing, s.process);
                }
                continue;
            }
            if started.elapsed() < start_timeout {
                continue;
            }
        }
        if seen {
            let stopping = signals.as_ref().is_some_and(|s| (s.stopping)());
            let (lost, delay) = *gap.get_or_insert_with(|| {
                (
                    now,
                    grace(
                        confirmed.map(|t| now.saturating_duration_since(t)),
                        s.failed,
                        s.restarting,
                        stopping,
                    ),
                )
            });
            if !stopping && lost.elapsed() < delay && (playing || started.elapsed() < start_timeout)
            {
                if playing && let Some(signals) = &signals {
                    signals.activity.transition(Phase::Handoff, None);
                }
                continue;
            }
            let exit = launcher
                .map(|(s, _)| s)
                .or_else(|| child.try_wait_exit())
                .flatten();
            return FollowOutcome {
                exit,
                started: playing,
                ended_at: lost,
            };
        }
        // A client may stay open indefinitely even when it never starts
        // the game. Exhausting the preparation window does not confirm play.
        if started.elapsed() >= start_timeout {
            return FollowOutcome {
                exit: launcher.and_then(|(status, _)| status),
                started: false,
                ended_at: now,
            };
        }
        if let Some((status, exited_at)) = launcher {
            let interactive = exited_at.duration_since(started) >= POLL * 2;
            let after = exited_at.elapsed();
            if after >= POLL * 2 && (interactive || status.is_some_and(|s| !s.success())) {
                return FollowOutcome {
                    exit: status,
                    started: false,
                    ended_at: now,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct PersistentClient;
    impl WaitableChild for PersistentClient {
        fn try_wait_exit(&mut self) -> Option<Option<ExitStatus>> {
            None
        }
        async fn wait_exit(&mut self) -> Option<ExitStatus> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn client_alone_expires_without_starting_a_session() {
        let probe = SessionProbe {
            sample: Arc::new(|_| Sample::default()),
            wait: None,
        };
        let result = tokio::time::timeout(
            START_POLL * 4,
            follow_with_timeout(
                &mut PersistentClient,
                probe,
                None,
                Some(Box::new(|| panic!("the client never launched a game"))),
                None,
                Duration::ZERO,
            ),
        )
        .await
        .expect("a persistent client must not pin the launcher");
        assert!(!result.started);
        assert!(result.exit.is_none());
    }

    #[test]
    fn no_exit_tax_for_stable_play_or_explicit_stops() {
        let old = Some(Duration::from_secs(60));
        assert_eq!(grace(old, false, false, false), Duration::ZERO);
        assert_eq!(grace(None, true, true, true), Duration::ZERO);
        assert_eq!(grace(old, true, false, false), Duration::from_secs(9));
        assert_eq!(grace(old, false, true, false), Duration::from_secs(30));
        assert_eq!(
            grace(Some(POLL), false, false, false),
            Duration::from_secs(3)
        );
    }
}
