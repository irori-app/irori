//! Viewport-prioritized download scheduler and transient-error cooldown tracker
//! for [`super::ArtStore`].
//!
//! Scrolling rapidly across a library of thousands of games flashes hundreds of
//! off-screen covers through the render tree. A strict FIFO semaphore lets
//! those off-screen downloads starve the currently visible rows. [`ArtScheduler`]
//! instead pops newest visible requests first (LIFO), keeps prefetch traffic
//! below visible covers, and prunes unstarted off-screen requests at the end of
//! each render pass while letting already-active HTTP transfers finish to
//! preserve warm keep-alive connections and populate the disk cache.

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::SharedString;
use parking_lot::Mutex;
use tokio::sync::oneshot;

/// Cooldown before automatically retrying a transient network/CDN error when
/// the tile is rendered again.
const TRANSIENT_COOLDOWN: Duration = Duration::from_secs(15);
/// Maximum automatic retries after transient errors before treating the URL as
/// missing for the rest of the session (until `retry_failed`).
const MAX_TRANSIENT_RETRIES: u8 = 2;

/// Priority tier for an art download request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ArtPriority {
    /// Speculative warm-up (such as adjacent Big Picture hero backdrops).
    Prefetch = 0,
    /// Currently rendered in the active viewport.
    Visible = 1,
}

/// Identifies a pending job in [`super::ArtStore`] so [`ArtScheduler::prune_stale`]
/// can tell `ArtStore` exactly which pending entries were cancelled.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum JobKey {
    Thumb {
        url: SharedString,
        width: u32,
        alpha: bool,
    },
    Cover {
        url: SharedString,
        alpha: bool,
    },
    Ambient,
}

/// Sentinel error returned when a queued art job is pruned after scrolling off-screen.
#[derive(Debug)]
pub(crate) struct JobCancelled;

impl fmt::Display for JobCancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("art job cancelled after scrolling off-screen")
    }
}

impl std::error::Error for JobCancelled {}

/// The pending entry outlives the network permit. A tile may become
/// visible while waiting for a disk probe, a shared transfer or a decoder.
#[derive(Clone, Default)]
pub(super) struct Pending {
    pub id: u64,
    budget: Option<irori_core::activity::Speculation>,
}

impl Pending {
    pub fn touch(&self, priority: ArtPriority) {
        if priority == ArtPriority::Visible
            && let Some(budget) = &self.budget
        {
            budget.promote();
        }
    }

    pub async fn run<T>(&self, work: impl Future<Output = T>) -> T {
        match &self.budget {
            Some(b) => {
                irori_services::art_cache::pipeline::PREFETCH
                    .scope(b.clone(), work)
                    .await
            }
            None => work.await,
        }
    }

    pub fn discard<T>(&self, result: &anyhow::Result<T>) -> bool {
        self.budget.as_ref().is_some_and(|b| !b.valid())
            || result
                .as_ref()
                .is_err_and(|e| e.is::<irori_core::activity::Deferred>() || e.is::<JobCancelled>())
    }
}

#[derive(Debug, Clone, Copy)]
enum FailureEntry {
    Permanent,
    Transient { retry_after: Instant, attempts: u8 },
}

/// Tracks permanent failures and temporary cooldowns for transient errors.
#[derive(Debug)]
pub(crate) struct FailureTracker<K> {
    entries: HashMap<K, FailureEntry>,
}

impl<K> Default for FailureTracker<K> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash> FailureTracker<K> {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        self.entries.shrink_to_fit();
    }

    pub(crate) fn retain(&mut self, f: impl FnMut(&K) -> bool) {
        let mut f = f;
        self.entries.retain(|k, _| f(k));
    }

    /// Whether `key` should currently be treated as missing (permanent error,
    /// exhausted transient retries, or active transient cooldown).
    pub(crate) fn is_blocked<Q>(&self, key: &Q, now: Instant) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        match self.entries.get(key) {
            None => false,
            Some(FailureEntry::Permanent) => true,
            Some(FailureEntry::Transient {
                retry_after,
                attempts,
            }) => *attempts > MAX_TRANSIENT_RETRIES || now < *retry_after,
        }
    }

    /// Record a failure for `key` using `irori_services::art_cache::is_permanent_art_error`.
    pub(crate) fn record_error(&mut self, key: K, err: &anyhow::Error, now: Instant) {
        self.record(
            key,
            irori_services::art_cache::is_permanent_art_error(err),
            now,
        );
    }

    pub(crate) fn record(&mut self, key: K, permanent: bool, now: Instant) {
        if permanent {
            self.entries.insert(key, FailureEntry::Permanent);
            return;
        }
        let next_attempts = match self.entries.get(&key) {
            Some(FailureEntry::Transient { attempts, .. }) => attempts.saturating_add(1),
            Some(FailureEntry::Permanent) => return,
            None => 1,
        };
        self.entries.insert(
            key,
            FailureEntry::Transient {
                retry_after: now + TRANSIENT_COOLDOWN,
                attempts: next_attempts,
            },
        );
    }
}

struct RegisteredJob {
    key: JobKey,
    priority: ArtPriority,
    last_seen_gen: u64,
    seq: u64,
}

struct Waiter {
    id: u64,
    priority: ArtPriority,
    last_seen_gen: u64,
    seq: u64,
    tx: oneshot::Sender<DownloadPermit>,
}

struct SchedulerState {
    limit: usize,
    active: usize,
    next_id: u64,
    next_seq: u64,
    /// Jobs registered by `ArtStore` that have not yet acquired a download slot.
    registered: HashMap<u64, RegisteredJob>,
    /// Lookup from `JobKey` to the latest registered `job_id` for O(1) `touch()`.
    by_key: HashMap<JobKey, u64>,
    /// Unstarted jobs awaiting a download slot.
    waiters: Vec<Waiter>,
}

impl SchedulerState {
    fn maybe_shrink(&mut self) {
        if self.active == 0 && self.registered.is_empty() && self.waiters.is_empty() {
            shrink_if_empty!(self.registered, self.by_key, self.waiters);
        }
    }
}

/// Bounded LIFO priority concurrency limiter for network art downloads.
#[derive(Clone)]
pub(crate) struct ArtScheduler {
    state: Arc<Mutex<SchedulerState>>,
}

impl Default for ArtScheduler {
    fn default() -> Self {
        Self::new(super::MAX_DOWNLOADS)
    }
}

/// RAII permit representing one active download slot in [`ArtScheduler`].
pub(crate) struct DownloadPermit {
    scheduler: ArtScheduler,
}

impl Drop for DownloadPermit {
    fn drop(&mut self) {
        self.scheduler.release();
    }
}

impl ArtScheduler {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(SchedulerState {
                limit: limit.max(1),
                active: 0,
                next_id: 1,
                next_seq: 1,
                registered: HashMap::new(),
                by_key: HashMap::new(),
                waiters: Vec::new(),
            })),
        }
    }

    pub(super) fn schedule(
        &self,
        key: JobKey,
        priority: ArtPriority,
        render_gen: u64,
        activity: &irori_core::activity::Activity,
    ) -> Option<Pending> {
        let budget = match priority {
            ArtPriority::Prefetch => Some(activity.speculate()?),
            ArtPriority::Visible => None,
        };
        Some(Pending {
            id: self.register(key, priority, render_gen),
            budget,
        })
    }

    /// Register a newly spawned job before it starts running, returning its
    /// unique `job_id` to pass to [`Self::acquire`].
    pub(crate) fn register(&self, key: JobKey, priority: ArtPriority, render_gen: u64) -> u64 {
        let mut s = self.state.lock();
        if priority == ArtPriority::Prefetch {
            irori_core::activity_metrics::count(|m| &m.prefetch);
        }
        let id = s.next_id;
        s.next_id = s.next_id.wrapping_add(1).max(1);
        let seq = s.next_seq;
        s.next_seq = s.next_seq.wrapping_add(1);
        if key != JobKey::Ambient {
            s.by_key.insert(key.clone(), id);
        }
        s.registered.insert(
            id,
            RegisteredJob {
                key,
                priority,
                last_seen_gen: render_gen,
                seq,
            },
        );
        id
    }

    /// Refresh an already-queued job's frame stamp and priority when its tile is
    /// rendered again in a newer frame (e.g. upgrading a `Prefetch` to `Visible`).
    pub(crate) fn touch(&self, key: &JobKey, priority: ArtPriority, render_gen: u64) {
        let mut s = self.state.lock();
        let Some(&id) = s.by_key.get(key) else {
            return;
        };
        let next_seq = s.next_seq;
        s.next_seq = s.next_seq.wrapping_add(1);
        if let Some(reg) = s.registered.get_mut(&id) {
            reg.priority = reg.priority.max(priority);
            reg.last_seen_gen = reg.last_seen_gen.max(render_gen);
            reg.seq = next_seq;
        }
        if let Some(waiter) = s.waiters.iter_mut().find(|w| w.id == id) {
            waiter.priority = waiter.priority.max(priority);
            waiter.last_seen_gen = waiter.last_seen_gen.max(render_gen);
            waiter.seq = next_seq;
        }
    }

    /// Remove a finished job that never needed a download slot (for example,
    /// a disk cache hit or local file).
    pub(crate) fn complete_without_download(&self, id: u64) {
        let mut s = self.state.lock();
        if let Some(reg) = s.registered.remove(&id)
            && s.by_key.get(&reg.key) == Some(&id)
        {
            s.by_key.remove(&reg.key);
        }
        s.waiters.retain(|w| w.id != id);
        s.maybe_shrink();
    }

    /// Prune all unstarted `Visible` jobs whose `last_seen_gen < current_gen`
    /// (scrolled off-screen before acquiring a download slot), waking their
    /// awaiting tasks with `None` and returning their keys so `ArtStore` can
    /// remove them from its pending sets immediately.
    pub(crate) fn prune_stale(&self, current_gen: u64) -> Vec<JobKey> {
        let mut s = self.state.lock();
        let stale_ids: Vec<u64> = s
            .registered
            .iter()
            .filter_map(|(&id, reg)| {
                (reg.key != JobKey::Ambient
                    && reg.priority == ArtPriority::Visible
                    && reg.last_seen_gen < current_gen)
                    .then_some(id)
            })
            .collect();
        if stale_ids.is_empty() {
            return Vec::new();
        }
        let mut pruned_keys = Vec::with_capacity(stale_ids.len());
        for id in &stale_ids {
            if let Some(reg) = s.registered.remove(id) {
                if s.by_key.get(&reg.key) == Some(id) {
                    s.by_key.remove(&reg.key);
                }
                pruned_keys.push(reg.key);
            }
        }
        // Dropping matching `Waiter` entries drops their `oneshot::Sender`,
        // immediately waking any awaiting `acquire()` call with `None`.
        s.waiters.retain(|w| !stale_ids.contains(&w.id));
        s.maybe_shrink();
        pruned_keys
    }

    /// Acquire a download slot for `id`, waiting in LIFO priority order if all
    /// slots are busy. Returns `None` if `id` was pruned off-screen before a
    /// slot became available.
    pub(crate) async fn acquire(&self, id: u64) -> Option<DownloadPermit> {
        let rx = {
            let mut s = self.state.lock();
            let (priority, last_seen_gen, seq) = s
                .registered
                .get(&id)
                .map(|r| (r.priority, r.last_seen_gen, r.seq))?;
            if s.active < s.limit {
                s.active += 1;
                if let Some(removed) = s.registered.remove(&id)
                    && s.by_key.get(&removed.key) == Some(&id)
                {
                    s.by_key.remove(&removed.key);
                }
                return Some(DownloadPermit {
                    scheduler: self.clone(),
                });
            }
            let (tx, rx) = oneshot::channel();
            s.waiters.push(Waiter {
                id,
                priority,
                last_seen_gen,
                seq,
                tx,
            });
            rx
        };
        rx.await.ok()
    }

    fn release(&self) {
        let mut s = self.state.lock();
        loop {
            let best_ix = s
                .waiters
                .iter()
                .enumerate()
                .max_by_key(|(_, w)| (w.priority, w.last_seen_gen, w.seq))
                .map(|(ix, _)| ix);
            let Some(ix) = best_ix else {
                s.active = s.active.saturating_sub(1);
                s.maybe_shrink();
                return;
            };
            let waiter = s.waiters.swap_remove(ix);
            if let Some(reg) = s.registered.remove(&waiter.id)
                && s.by_key.get(&reg.key) == Some(&waiter.id)
            {
                s.by_key.remove(&reg.key);
            }
            let permit = DownloadPermit {
                scheduler: self.clone(),
            };
            if waiter.tx.send(permit).is_ok() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
