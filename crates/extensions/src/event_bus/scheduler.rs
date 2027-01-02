//! Zero-idle-CPU `Notify`-based background (`every >= 15m`, `while_playing`)
//! and in-game (`playing 10s..=10m`) extension scheduler.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use irori_addon_options::MIN_BACKGROUND_EVERY_SECS;
use irori_core::cmd_spec::CancellationToken;
use parking_lot::Mutex;
use serde_json::json;
use tokio::sync::Notify;

use crate::ext_host::{ExtHostManager, ExtensionManifest, WorkerKey};

type DueTick = (String, ScheduleKind, Vec<String>, CancellationToken);
type PollDueOutcome = (Vec<DueTick>, Option<Instant>, bool);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ScheduleKind {
    Every,
    Playing,
}

#[derive(Debug, Clone)]
pub(super) struct ScheduleEntry {
    pub(super) ext_id: String,
    pub(super) every: Option<Duration>,
    pub(super) while_playing: bool,
    pub(super) playing: Option<Duration>,
    pub(super) next_every: Option<Instant>,
    pub(super) next_playing: Option<Instant>,
}

pub(super) struct SchedulerState {
    pub(super) entries: BTreeMap<String, ScheduleEntry>,
    pub(super) running_games: BTreeSet<String>,
    pub(super) in_flight: BTreeSet<(String, ScheduleKind)>,
    pub(super) playing_cancel: CancellationToken,
    pub(super) shutdown: bool,
}

impl Default for SchedulerState {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            running_games: BTreeSet::new(),
            in_flight: BTreeSet::new(),
            playing_cancel: CancellationToken::new(),
            shutdown: false,
        }
    }
}

/// Zero-idle-CPU `Notify`-based background (`every >= 15m`, `while_playing`)
/// and in-game (`playing 10s..=10m`) extension scheduler.
pub struct ExtensionScheduler {
    pub(super) state: Mutex<SchedulerState>,
    notify: Notify,
    loop_running: AtomicBool,
}

impl Default for ExtensionScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtensionScheduler {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(SchedulerState::default()),
            notify: Notify::new(),
            loop_running: AtomicBool::new(false),
        }
    }

    /// True when the scheduler task is currently active.
    pub fn is_loop_running(&self) -> bool {
        self.loop_running.load(Ordering::Acquire)
    }

    /// Synchronize active schedule entries from the currently enabled manifests.
    /// Returns a loop future to spawn only when at least one schedule exists
    /// and the loop is not already running.
    pub fn sync_manifests(
        self: &Arc<Self>,
        host: &Arc<ExtHostManager>,
        manifests: &[ExtensionManifest],
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let now = Instant::now();
        let has_work = {
            let mut st = self.state.lock();
            if st.shutdown {
                return None;
            }
            let has_running = !st.running_games.is_empty();
            let mut next_entries = BTreeMap::new();
            for m in manifests {
                let bg = &m.permissions.background;
                let every = bg
                    .every_secs
                    .filter(|&s| {
                        s >= MIN_BACKGROUND_EVERY_SECS && m.events.accepts("background.tick")
                    })
                    .map(Duration::from_secs);
                let playing = bg
                    .playing_secs
                    .filter(|s| (10..=600).contains(s) && m.events.accepts("background.playing"))
                    .map(Duration::from_secs);
                if every.is_none() && playing.is_none() {
                    continue;
                }
                let prev = st.entries.get(&m.id);
                let next_every = every.map(|d| {
                    prev.filter(|p| p.every == Some(d))
                        .and_then(|p| p.next_every)
                        .unwrap_or(now + d)
                });
                let next_playing = playing.and_then(|d| {
                    has_running.then(|| {
                        prev.filter(|p| p.playing == Some(d))
                            .and_then(|p| p.next_playing)
                            .unwrap_or(now + d)
                    })
                });
                next_entries.insert(
                    m.id.clone(),
                    ScheduleEntry {
                        ext_id: m.id.clone(),
                        every,
                        while_playing: bg.while_playing,
                        playing,
                        next_every,
                        next_playing,
                    },
                );
            }
            st.entries = next_entries;
            !st.entries.is_empty()
        };
        self.notify.notify_one();
        if has_work && !host.is_suppressed() {
            self.maybe_start(host)
        } else {
            None
        }
    }

    /// Record a visible running game start; arms `playing` schedules immediately.
    pub fn notify_game_started(
        self: &Arc<Self>,
        host: &Arc<ExtHostManager>,
        game_key: String,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let now = Instant::now();
        let has_work = {
            let mut st = self.state.lock();
            if st.shutdown {
                return None;
            }
            let was_empty = st.running_games.is_empty();
            st.running_games.insert(game_key);
            if was_empty {
                st.playing_cancel = CancellationToken::new();
                for entry in st.entries.values_mut() {
                    if let Some(d) = entry.playing {
                        entry.next_playing = Some(now + d);
                    }
                }
            }
            !st.entries.is_empty()
        };
        self.notify.notify_one();
        if has_work && !host.is_suppressed() {
            self.maybe_start(host)
        } else {
            None
        }
    }

    /// Record a running game stop; immediately cancels `playing` ticks when the
    /// last visible game exits.
    pub fn notify_game_stopped(&self, game_key: &str) {
        let mut st = self.state.lock();
        st.running_games.remove(game_key);
        if st.running_games.is_empty() {
            st.playing_cancel.cancel();
            for entry in st.entries.values_mut() {
                entry.next_playing = None;
            }
        }
        drop(st);
        self.notify.notify_one();
    }

    /// Cancel all active schedules and stop the scheduler loop.
    pub fn shutdown(&self) {
        let mut st = self.state.lock();
        st.shutdown = true;
        st.entries.clear();
        st.running_games.clear();
        st.playing_cancel.cancel();
        drop(st);
        self.notify.notify_one();
    }

    fn maybe_start(
        self: &Arc<Self>,
        host: &Arc<ExtHostManager>,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        if self
            .loop_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }
        let sched = Arc::clone(self);
        let host = Arc::clone(host);
        Some(async move {
            sched.run_loop(host).await;
        })
    }

    async fn run_loop(self: Arc<Self>, host: Arc<ExtHostManager>) {
        loop {
            let (due, next_wake, stop) = self.poll_due(Instant::now(), host.is_suppressed());
            if stop {
                self.loop_running.store(false, Ordering::Release);
                let has_more = {
                    let st = self.state.lock();
                    !st.shutdown && !st.entries.is_empty() && !host.is_suppressed()
                };
                if has_more
                    && self
                        .loop_running
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    continue;
                }
                return;
            }

            for (ext_id, kind, running_keys, cancel) in due {
                let sched = Arc::clone(&self);
                let host = Arc::clone(&host);
                tokio::spawn(async move {
                    let hook = match kind {
                        ScheduleKind::Every => "background.tick",
                        ScheduleKind::Playing => "background.playing",
                    };
                    let payload = match kind {
                        ScheduleKind::Every => json!({ "kind": "every" }),
                        ScheduleKind::Playing => json!({
                            "kind": "playing",
                            "running": running_keys,
                        }),
                    };
                    let key = WorkerKey::default_slot(&ext_id);
                    if let Err(err) = host
                        .invoke_hook_for_slot(&key, hook, payload, None, Some(5_000), cancel)
                        .await
                    {
                        tracing::debug!(ext_id = %ext_id, hook, "scheduled tick failed: {err:#}");
                    }
                    sched.state.lock().in_flight.remove(&(ext_id, kind));
                    sched.notify.notify_one();
                });
            }

            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(wake_at) = next_wake {
                tokio::select! {
                    biased;
                    () = notified => {}
                    () = tokio::time::sleep_until(tokio::time::Instant::from_std(wake_at)) => {}
                }
            } else {
                notified.await;
            }
        }
    }

    fn poll_due(&self, now: Instant, suppressed: bool) -> PollDueOutcome {
        let mut st = self.state.lock();
        if st.shutdown || st.entries.is_empty() || suppressed {
            return (Vec::new(), None, true);
        }
        let has_running = !st.running_games.is_empty();
        let running_keys: Vec<String> = st.running_games.iter().cloned().collect();
        let playing_cancel = st.playing_cancel.clone();
        let in_flight = st.in_flight.clone();
        let mut due = Vec::new();
        let mut next_wake: Option<Instant> = None;

        for entry in st.entries.values_mut() {
            if let Some(period) = entry.every
                && (!has_running || entry.while_playing)
            {
                let target = entry.next_every.unwrap_or(now + period);
                if now >= target {
                    if !in_flight.contains(&(entry.ext_id.clone(), ScheduleKind::Every)) {
                        due.push((
                            entry.ext_id.clone(),
                            ScheduleKind::Every,
                            Vec::new(),
                            CancellationToken::new(),
                        ));
                    }
                    let next = now + period;
                    entry.next_every = Some(next);
                    next_wake = Some(next_wake.map_or(next, |c| c.min(next)));
                } else {
                    next_wake = Some(next_wake.map_or(target, |c| c.min(target)));
                }
            }
            if has_running
                && let Some(period) = entry.playing
                && let Some(target) = entry.next_playing
            {
                if now >= target {
                    if !in_flight.contains(&(entry.ext_id.clone(), ScheduleKind::Playing)) {
                        due.push((
                            entry.ext_id.clone(),
                            ScheduleKind::Playing,
                            running_keys.clone(),
                            playing_cancel.child_token(),
                        ));
                    }
                    let next = now + period;
                    entry.next_playing = Some(next);
                    next_wake = Some(next_wake.map_or(next, |c| c.min(next)));
                } else {
                    next_wake = Some(next_wake.map_or(target, |c| c.min(target)));
                }
            }
        }
        for (ext_id, kind, _, _) in &due {
            st.in_flight.insert((ext_id.clone(), *kind));
        }
        (due, next_wake, false)
    }
}
