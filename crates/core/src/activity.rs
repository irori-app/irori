//! Live game activity. The backend holds the writer. Stores and UI only need a
//! cheap read handle. A session lives from preparation through the last save,
//! even if there is no window, no PID yet, or no remaining controllable PID.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::{OnceCell, watch};
use tokio::time::{Duration, Instant};

/// Give the returning window priority over automatic disk and network work.
/// One lazy timer per idle interval, shared by all interested queues.
const RESUME_DELAY: Duration = Duration::from_millis(2500);

#[derive(Debug)]
struct Resume {
    at: Instant,
    timer: OnceCell<()>,
}

use crate::GameId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Launch,
    Recovered,
    CountedAction,
    Steam,
    External,
}

impl Origin {
    pub fn observed(self) -> bool {
        matches!(self, Self::Steam | Self::External)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Playing,
    Handoff,
    Finishing,
}

/// Local, read-only observers. Only the service may publish a match.
/// Full passes run on startup, explicit events or bounded recovery for a missing source.
/// A liveness pass should inspect just the previously reported processes.
pub trait Observer: Send {
    fn scan(&mut self, full: bool) -> Vec<(GameId, ProcessId)>;

    /// Recover missing event coverage. A source can skip stable negative matches.
    fn recover(&mut self) -> Vec<(GameId, ProcessId)> {
        self.scan(true)
    }

    /// An OS event can carry a specific target. Untargeted sources use a full pass.
    fn signal(&mut self, _targets: &[u32]) -> Vec<(GameId, ProcessId)> {
        self.scan(true)
    }

    /// A Windows registry indication has no process authority.
    #[cfg(windows)]
    fn running_apps(&mut self, _apps: &[u32]) {}

    /// Only enabled sources with incomplete coverage request a recovery deadline.
    fn degraded(&self) -> bool {
        false
    }
}

pub struct ObserverOptions {
    pub wake: Arc<tokio::sync::Notify>,
    /// Convert a local wall-clock timestamp, rejecting ambiguous times.
    pub local_time: fn(&str) -> Option<u64>,
}

/// A recycled PID is never sufficient evidence of continuity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessId {
    pub pid: u32,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub game: GameId,
    pub generation: u64,
    pub phase: Phase,
    pub origin: Origin,
    pub process: Option<ProcessId>,
}

impl Entry {
    pub fn controls(&self) -> bool {
        self.phase == Phase::Playing && matches!(self.origin, Origin::Launch | Origin::Recovered)
    }

    pub fn playing(&self) -> bool {
        matches!(self.phase, Phase::Playing | Phase::Handoff)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub revision: u64,
    recovering: bool,
    entries: Vec<Entry>,
    resume: Option<Arc<Resume>>,
}

impl Snapshot {
    pub fn busy(&self) -> bool {
        self.recovering || !self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, game: &GameId) -> Option<&Entry> {
        self.entries.iter().find(|e| &e.game == game)
    }

    pub fn controlled(&self) -> impl Iterator<Item = &GameId> {
        self.entries
            .iter()
            .filter(|e| e.controls())
            .map(|e| &e.game)
    }

    // A launch may only learn its process after another adapter recognized
    // it. Retire the passive alias in the same publication as confirmation.
    fn claim(&mut self, generation: u64, origin: Origin, process: Option<ProcessId>) -> bool {
        let Some(process) = process else { return true };
        let same = |e: &Entry| e.generation != generation && e.process == Some(process);
        if origin.observed() {
            return !self.entries.iter().any(same);
        }
        self.entries.retain(|e| !e.origin.observed() || !same(e));
        true
    }

    /// Keyboard shortcuts without a known foreground target must not guess.
    pub fn unique_target(&self) -> Option<GameId> {
        self.unique_entry().map(|e| e.game.clone())
    }

    pub fn unique_entry(&self) -> Option<&Entry> {
        let [entry] = self.entries.as_slice() else {
            return None;
        };
        entry.controls().then_some(entry)
    }
}

#[derive(Clone, Debug)]
pub struct Activity(watch::Receiver<Arc<Snapshot>>);

impl Activity {
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.0.borrow().clone()
    }

    pub fn busy(&self) -> bool {
        self.0.borrow().busy()
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.0.clone()
    }

    /// Mark an optional read with the idle interval in which it was requested.
    pub fn speculate(&self) -> Option<Speculation> {
        let current = self.0.borrow();
        (!current.busy()).then(|| Speculation {
            activity: self.clone(),
            revision: current.revision,
            visible: Arc::default(),
        })
    }

    /// Interactive reads, including visible artwork, don't use this gate.
    pub fn maintenance_ready(&self) -> bool {
        let s = self.0.borrow();
        !s.busy() && s.resume.as_ref().is_none_or(|r| Instant::now() >= r.at)
    }

    /// Never hold queue guards or scarce slots across this wait. A new
    /// launch drops the previous timer, even if a new idle interval begins
    /// before the worker wakes. The UI sees the idle transition immediately.
    pub async fn wait_maintenance(&self) {
        if self.maintenance_ready() {
            return;
        }
        crate::activity_metrics::count(|m| &m.deferred);
        let mut rx = self.subscribe();
        loop {
            let s = rx.borrow_and_update().clone();
            if !s.busy() {
                let Some(resume) = &s.resume else { return };
                if Instant::now() >= resume.at {
                    return;
                }
                tokio::select! {
                    biased;
                    changed = rx.changed() => if changed.is_err() { return; },
                    () = async {
                        resume.timer.get_or_init(|| async {
                            tokio::time::sleep_until(resume.at).await;
                            crate::activity_metrics::mark("maintenance_resume");
                        }).await;
                    } => {}
                }
            } else if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// Re-check the current value before waiting. A complete launch and
    /// exit between two polls cannot leave a worker asleep.
    pub async fn wait_idle(&self) {
        if self.busy() {
            crate::activity_metrics::count(|m| &m.deferred);
            let mut rx = self.subscribe();
            if rx.wait_for(|s| !s.busy()).await.is_err() {
                tracing::debug!("activity publisher closed");
            }
        }
    }
}

/// A speculative request is valid for one idle interval. If the item becomes
/// visible, all holders (including a worker waiting for a slot) see the upgrade.
#[derive(Clone, Debug)]
pub struct Speculation {
    activity: Activity,
    revision: u64,
    visible: Arc<AtomicBool>,
}

#[derive(Debug, thiserror::Error)]
#[error("optional work superseded by game activity")]
pub struct Deferred;

impl Speculation {
    pub fn promote(&self) {
        self.visible.store(true, Ordering::Release);
    }

    pub fn valid(&self) -> bool {
        self.visible.load(Ordering::Acquire) || self.activity.0.borrow().revision == self.revision
    }

    pub fn check(&self) -> Result<(), Deferred> {
        if self.valid() {
            Ok(())
        } else {
            crate::activity_metrics::count(|m| &m.deferred);
            Err(Deferred)
        }
    }

    /// Only for disposable, exclusive reads. Shared transfers and writes
    /// finish their current unit and use `check` at the next boundary.
    pub async fn read<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut rx = self.activity.subscribe();
        tokio::select! {
            biased;
            _ = rx.wait_for(|s| s.revision != self.revision) => None,
            result = work => self.valid().then_some(result),
        }
    }
}

#[derive(Clone)]
pub struct Publisher(watch::Sender<Arc<Snapshot>>);

impl Publisher {
    pub fn new(recovering: bool) -> (Self, Activity) {
        let (tx, rx) = watch::channel(Arc::new(Snapshot {
            recovering,
            ..Default::default()
        }));
        (Self(tx), Activity(rx))
    }

    fn change(&self, edit: impl FnOnce(&mut Snapshot) -> bool) -> bool {
        self.0.send_if_modified(|current| {
            let snapshot = Arc::make_mut(current);
            if !edit(snapshot) {
                return false;
            }
            snapshot.revision = snapshot.revision.wrapping_add(1);
            true
        })
    }

    pub fn recovered(&self) {
        self.change(|s| std::mem::take(&mut s.recovering));
    }

    /// Reserve a game atomically. A late observation cannot take over a
    /// local launch or cause a second history record for a recovered game.
    pub fn begin(
        &self,
        game: &GameId,
        origin: Origin,
        process: Option<ProcessId>,
    ) -> Option<Session> {
        let mut generation = 0;
        self.change(|s| {
            generation = s.revision.wrapping_add(1);
            if s.get(game).is_some()
                || (origin.observed() && (s.recovering || process.is_none()))
                || !s.claim(generation, origin, process)
            {
                return false;
            }
            s.resume = None;
            s.entries.insert(
                0,
                Entry {
                    game: game.clone(),
                    generation,
                    phase: if matches!(origin, Origin::Launch | Origin::CountedAction) {
                        Phase::Starting
                    } else {
                        Phase::Playing
                    },
                    origin,
                    process,
                },
            );
            true
        })
        .then(|| {
            crate::activity_metrics::session(
                match origin {
                    Origin::Steam => "observed_steam",
                    Origin::External => "observed_program",
                    Origin::Launch => "preparing",
                    Origin::Recovered => "recovered",
                    Origin::CountedAction => "counted_action",
                },
                generation,
            );
            Session(Update {
                publisher: self.clone(),
                generation,
            })
        })
    }
}

/// A transition callback cannot prolong the lease. Once its generation has
/// ended, queued callbacks cannot act on another launch of the same title.
#[derive(Clone)]
pub struct Update {
    publisher: Publisher,
    generation: u64,
}

impl Update {
    pub fn transition(&self, phase: Phase, process: Option<ProcessId>) {
        let changed = self.publisher.change(|s| {
            let Some(entry) = s
                .entries
                .iter_mut()
                .find(|e| e.generation == self.generation)
            else {
                return false;
            };
            if entry.phase == Phase::Finishing
                || phase == Phase::Starting
                || (phase == entry.phase && process == entry.process)
            {
                return false;
            }
            let origin = entry.origin;
            entry.phase = phase;
            entry.process = process;
            if !s.claim(self.generation, origin, process) {
                s.entries.retain(|e| e.generation != self.generation);
            }
            true
        });
        if changed {
            crate::activity_metrics::session(
                match phase {
                    Phase::Handoff => "handoff",
                    Phase::Finishing => "process_exit",
                    Phase::Playing => "confirmed",
                    Phase::Starting => "starting",
                },
                self.generation,
            );
        }
    }
}

#[must_use = "the session ends when this lease is dropped"]
pub struct Session(Update);

impl Session {
    pub fn updater(&self) -> Update {
        self.0.clone()
    }

    pub fn generation(&self) -> u64 {
        self.0.generation
    }

    /// An observation may have been superseded by a confirmed local game.
    pub fn current(&self) -> bool {
        self.0
            .publisher
            .0
            .borrow()
            .entries
            .iter()
            .any(|e| e.generation == self.generation())
    }

    pub fn finishing(&self) {
        self.0.transition(Phase::Finishing, None);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let released = self.0.publisher.change(|s| {
            let Some(index) = s
                .entries
                .iter()
                .position(|e| e.generation == self.0.generation)
            else {
                return false;
            };
            let entry = s.entries.remove(index);
            if s.entries.is_empty() && entry.phase != Phase::Starting {
                s.resume = Some(Arc::new(Resume {
                    at: Instant::now() + RESUME_DELAY,
                    timer: OnceCell::new(),
                }));
            }
            true
        });
        if released {
            crate::activity_metrics::session("released", self.generation());
        }
    }
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;
