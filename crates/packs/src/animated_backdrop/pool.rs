//! Bounded multi-slot [`AnimatedArtPool`] multiplexing concurrent animated
//! game artwork streams onto a single on-demand worker thread (`irori-anim-art`).
//!
//! Enforces both a concurrent slot ceiling (`DEFAULT_MAX_CONCURRENT_SLOTS`) and
//! a global single-frame RGBA byte budget (`DEFAULT_POOL_FRAME_BUDGET_BYTES`),
//! prioritizing focused/hovered/hero slots over ambient `Always` tiles. The
//! worker thread exits immediately whenever all slots are evicted or any global
//! [`BackdropPauseReason`] is active, preserving 0% idle CPU.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use image::RgbaImage;

use super::{
    AnimatedBackdropController, BackdropConfig, BackdropPauseReason, BackdropPauseSet, BackdropStep,
};

/// Default maximum concurrent animated artwork slots across all visible surfaces.
pub const DEFAULT_MAX_CONCURRENT_SLOTS: usize = 16;
/// Default global single-frame RGBA byte budget across all active pool slots (16 MiB).
pub const DEFAULT_POOL_FRAME_BUDGET_BYTES: usize = 16 * 1024 * 1024;

type PoolReply = Result<(BackdropStep, usize)>;

enum PoolCmd {
    Step {
        key: String,
        path: PathBuf,
        config: BackdropConfig,
        resume_idx: usize,
        reply: mpsc::SyncSender<PoolReply>,
    },
    Evict {
        key: String,
    },
}

type PoolWorkerHandle = (mpsc::Sender<PoolCmd>, Option<JoinHandle<()>>);

struct PoolSlot {
    path: PathBuf,
    config: BackdropConfig,
    priority: bool,
    frame_bytes: usize,
    resume_frame_index: usize,
    finished: bool,
    last_touched: u64,
}

struct PoolState {
    max_slots: usize,
    max_budget_bytes: usize,
    global_pauses: BackdropPauseSet,
    generation: u64,
    seq: u64,
    slots: HashMap<String, PoolSlot>,
    worker: Option<PoolWorkerHandle>,
}

/// Outcome of registering or refreshing a slot in [`AnimatedArtPool`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolSlotOutcome {
    pub admitted: bool,
    pub start_step: bool,
    pub finished: bool,
    pub evicted: Vec<String>,
}

/// Bounded multi-slot streaming pool for animated game artwork.
#[derive(Clone)]
pub struct AnimatedArtPool(Arc<Mutex<PoolState>>);

impl Default for AnimatedArtPool {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl AnimatedArtPool {
    pub fn new(max_slots: usize, max_budget_bytes: usize) -> Self {
        Self(Arc::new(Mutex::new(PoolState {
            max_slots,
            max_budget_bytes,
            global_pauses: BackdropPauseSet::default(),
            generation: 0,
            seq: 0,
            slots: HashMap::new(),
            worker: None,
        })))
    }

    pub fn with_defaults() -> Self {
        Self::new(
            DEFAULT_MAX_CONCURRENT_SLOTS,
            DEFAULT_POOL_FRAME_BUDGET_BYTES,
        )
    }

    pub fn global_pauses(&self) -> BackdropPauseSet {
        self.0.lock().map_or_else(
            |_| {
                let mut set = BackdropPauseSet::default();
                set.insert(BackdropPauseReason::ImmediateTeardown);
                set
            },
            |s| s.global_pauses,
        )
    }

    pub fn is_paused(&self) -> bool {
        !self.global_pauses().is_empty()
    }

    pub fn has_live_worker(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.worker.is_some())
    }

    pub fn active_slot_count(&self) -> usize {
        self.0.lock().map_or(0, |s| s.slots.len())
    }

    pub fn active_frame_bytes(&self) -> usize {
        self.0
            .lock()
            .map_or(0, |s| s.slots.values().map(|slot| slot.frame_bytes).sum())
    }

    pub fn active_keys(&self) -> Vec<String> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |s| s.slots.keys().cloned().collect())
    }

    pub fn is_slot_finished(&self, key: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|s| s.slots.get(key).is_some_and(|slot| slot.finished))
    }

    /// Update a global pause reason.
    ///
    /// Pausing immediately shuts down the shared worker thread (dropping every
    /// decoder and OS file handle). Clearing the last active pause reason
    /// returns `true` so callers can restart slot timers.
    pub fn set_global_pause(&self, reason: BackdropPauseReason, paused: bool) -> bool {
        let worker_to_drop = {
            let Ok(mut s) = self.0.lock() else {
                return false;
            };
            let was_paused = !s.global_pauses.is_empty();
            if paused {
                s.global_pauses.insert(reason);
                s.generation = s.generation.saturating_add(1);
                if reason == BackdropPauseReason::ImmediateTeardown {
                    s.slots.clear();
                }
                s.worker.take()
            } else {
                s.global_pauses.remove(reason);
                return was_paused && s.global_pauses.is_empty() && !s.slots.is_empty();
            }
        };
        drop(worker_to_drop);
        false
    }

    /// Admit or refresh `key` under slot and byte budgets.
    ///
    /// Priority slots (hovered, focused, selected, or hero) may evict older
    /// ambient slots when full; ambient overflow slots are cleanly rejected so
    /// the caller keeps rendering their static thumbnail.
    pub fn register_slot(
        &self,
        key: String,
        path: PathBuf,
        config: BackdropConfig,
        priority: bool,
        estimated_frame_bytes: usize,
    ) -> PoolSlotOutcome {
        let Ok(mut s) = self.0.lock() else {
            return PoolSlotOutcome::default();
        };
        s.seq = s.seq.saturating_add(1);
        let touch = s.seq;
        if let Some(existing) = s.slots.get_mut(&key) {
            existing.priority |= priority;
            existing.last_touched = touch;
            return PoolSlotOutcome {
                admitted: true,
                start_step: false,
                finished: existing.finished,
                evicted: Vec::new(),
            };
        }
        if s.max_slots == 0 || estimated_frame_bytes > s.max_budget_bytes {
            return PoolSlotOutcome::default();
        }
        let mut evicted = Vec::new();
        while s.slots.len() >= s.max_slots
            || total_bytes(&s.slots).saturating_add(estimated_frame_bytes) > s.max_budget_bytes
        {
            let victim = pick_eviction_victim(&s.slots, priority);
            let Some(victim_key) = victim else {
                return PoolSlotOutcome {
                    admitted: false,
                    start_step: false,
                    finished: false,
                    evicted,
                };
            };
            s.slots.remove(&victim_key);
            if let Some((tx, _)) = &s.worker {
                drop(tx.send(PoolCmd::Evict {
                    key: victim_key.clone(),
                }));
            }
            evicted.push(victim_key);
        }
        s.slots.insert(
            key,
            PoolSlot {
                path,
                config,
                priority,
                frame_bytes: estimated_frame_bytes,
                resume_frame_index: 0,
                finished: false,
                last_touched: touch,
            },
        );
        PoolSlotOutcome {
            admitted: true,
            start_step: s.global_pauses.is_empty(),
            finished: false,
            evicted,
        }
    }

    /// Remove a single slot, evicting its worker controller and shutting down
    /// the worker thread if no active slots remain.
    pub fn remove_slot(&self, key: &str) -> bool {
        let worker_to_drop = {
            let Ok(mut s) = self.0.lock() else {
                return false;
            };
            if s.slots.remove(key).is_none() {
                return false;
            }
            if let Some((tx, _)) = &s.worker {
                drop(tx.send(PoolCmd::Evict {
                    key: key.to_owned(),
                }));
            }
            if s.slots.is_empty() {
                s.worker.take()
            } else {
                None
            }
        };
        drop(worker_to_drop);
        true
    }

    /// Keep only slots in `keep`, returning every evicted slot key.
    pub fn retain_slots(&self, keep: &HashSet<String>) -> Vec<String> {
        let (evicted, worker_to_drop) = {
            let Ok(mut s) = self.0.lock() else {
                return Vec::new();
            };
            let to_drop: Vec<String> = s
                .slots
                .keys()
                .filter(|k| !keep.contains(*k))
                .cloned()
                .collect();
            for key in &to_drop {
                s.slots.remove(key);
                if let Some((tx, _)) = &s.worker {
                    drop(tx.send(PoolCmd::Evict { key: key.clone() }));
                }
            }
            let worker = if s.slots.is_empty() {
                s.worker.take()
            } else {
                None
            };
            (to_drop, worker)
        };
        drop(worker_to_drop);
        evicted
    }

    /// Evict all slots and immediately shut down the shared worker thread.
    pub fn clear_all(&self) -> Vec<String> {
        let (evicted, worker_to_drop) = {
            let Ok(mut s) = self.0.lock() else {
                return Vec::new();
            };
            s.generation = s.generation.saturating_add(1);
            let keys: Vec<String> = s.slots.drain().map(|(k, _)| k).collect();
            (keys, s.worker.take())
        };
        drop(worker_to_drop);
        evicted
    }

    /// Synchronous teardown waiting for the worker thread so OS file handles close.
    pub fn teardown_and_wait(&self) {
        let worker = {
            let Ok(mut s) = self.0.lock() else {
                return;
            };
            s.global_pauses
                .insert(BackdropPauseReason::ImmediateTeardown);
            s.generation = s.generation.saturating_add(1);
            s.slots.clear();
            s.worker.take()
        };
        if let Some((tx, mut join)) = worker {
            drop(tx);
            if let Some(h) = join.take()
                && let Err(e) = h.join()
            {
                tracing::warn!("animated art pool worker panicked during teardown: {e:?}");
            }
        }
    }

    /// Decode strictly one next frame for `key` on the shared worker thread.
    pub fn step_slot_frame(&self, key: &str) -> Result<BackdropStep> {
        let (tx, path, config, resume_idx, epoch) = {
            let Ok(mut s) = self.0.lock() else {
                bail!("animated art pool lock poisoned");
            };
            if !s.global_pauses.is_empty() {
                return Ok(BackdropStep::Paused);
            }
            let Some(slot) = s.slots.get(key) else {
                return Ok(BackdropStep::Finished);
            };
            if slot.finished {
                return Ok(BackdropStep::Finished);
            }
            let (path, config, resume_idx) = (
                slot.path.clone(),
                slot.config.clone(),
                slot.resume_frame_index,
            );
            if s.worker.is_none() {
                s.worker = Some(spawn_pool_worker()?);
            }
            let Some((tx, _)) = s.worker.as_ref() else {
                return Ok(BackdropStep::Paused);
            };
            (tx.clone(), path, config, resume_idx, s.generation)
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let cmd = PoolCmd::Step {
            key: key.to_owned(),
            path,
            config,
            resume_idx,
            reply: reply_tx,
        };
        let Some(worker_res) = tx.send(cmd).ok().and_then(|()| reply_rx.recv().ok()) else {
            return Ok(BackdropStep::Paused);
        };
        let (step, worker_to_drop) = {
            let Ok(mut s) = self.0.lock() else {
                return Ok(BackdropStep::Paused);
            };
            if s.generation != epoch || !s.global_pauses.is_empty() {
                return Ok(BackdropStep::Paused);
            }
            let (step, next_idx) = match worker_res {
                Ok(v) => v,
                Err(err) => {
                    s.slots.remove(key);
                    let w = s.slots.is_empty().then(|| s.worker.take()).flatten();
                    drop(s);
                    drop(w);
                    return Err(err);
                }
            };
            let ended = matches!(step, BackdropStep::Finished)
                || matches!(
                    step,
                    BackdropStep::Frame {
                        next_delay: None,
                        ..
                    }
                );
            if let Some(slot) = s.slots.get_mut(key) {
                slot.resume_frame_index = next_idx;
                if let BackdropStep::Frame { ref bgra, .. } = step {
                    slot.frame_bytes = bgra.len();
                }
                if ended {
                    slot.finished = true;
                }
            }
            let all_done = s.slots.values().all(|slot| slot.finished);
            let w = all_done.then(|| s.worker.take()).flatten();
            (step, w)
        };
        drop(worker_to_drop);
        Ok(step)
    }

    pub fn step_slot_image(&self, key: &str) -> Option<(image::Frame, Option<Duration>)> {
        match self.step_slot_frame(key) {
            Ok(BackdropStep::Frame {
                width,
                height,
                bgra,
                next_delay,
                ..
            }) => {
                RgbaImage::from_raw(width, height, bgra).map(|b| (image::Frame::new(b), next_delay))
            }
            Ok(BackdropStep::Paused | BackdropStep::Finished) => None,
            Err(err) => {
                tracing::warn!("animated art decode failed for {key}: {err:#}");
                None
            }
        }
    }

    pub fn step_slot_future(
        &self,
        key: String,
    ) -> impl Future<Output = Option<(image::Frame, Option<Duration>)>> + Send + 'static {
        let pool = self.clone();
        async move { pool.step_slot_image(&key) }
    }
}

fn total_bytes(slots: &HashMap<String, PoolSlot>) -> usize {
    slots.values().map(|s| s.frame_bytes).sum()
}

fn pick_eviction_victim(
    slots: &HashMap<String, PoolSlot>,
    incoming_priority: bool,
) -> Option<String> {
    let non_priority = slots
        .iter()
        .filter(|(_, s)| !s.priority)
        .min_by_key(|(_, s)| s.last_touched)
        .map(|(k, _)| k.clone());
    if non_priority.is_some() || !incoming_priority {
        return non_priority;
    }
    slots
        .iter()
        .min_by_key(|(_, s)| s.last_touched)
        .map(|(k, _)| k.clone())
}

fn pool_worker_step(ctrl: &mut AnimatedBackdropController) -> (PoolReply, bool) {
    match ctrl.advance_and_take_frame() {
        Ok(Some((f, next_delay))) => {
            let done = next_delay.is_none();
            let (width, height, frame_index) = (f.width, f.height, f.frame_index);
            let step = BackdropStep::Frame {
                width,
                height,
                frame_index,
                bgra: f.into_bgra(),
                next_delay,
            };
            (Ok((step, ctrl.resume_frame_index())), done)
        }
        Ok(None) => (
            Ok((BackdropStep::Finished, ctrl.resume_frame_index())),
            true,
        ),
        Err(e) => (Err(e), true),
    }
}

fn spawn_pool_worker() -> Result<PoolWorkerHandle> {
    let (tx, rx) = mpsc::channel::<PoolCmd>();
    let join = thread::Builder::new()
        .name("irori-anim-art".to_string())
        .spawn(move || {
            let mut controllers: HashMap<String, AnimatedBackdropController> = HashMap::new();
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    PoolCmd::Evict { key } => {
                        if let Some(mut ctrl) = controllers.remove(&key) {
                            ctrl.teardown();
                        }
                    }
                    PoolCmd::Step {
                        key,
                        path,
                        config,
                        resume_idx,
                        reply,
                    } => {
                        let ctrl = controllers.entry(key.clone()).or_insert_with(|| {
                            let mut c = AnimatedBackdropController::with_config(path, config);
                            (c.resume_frame_index, c.pending_resume_skip) =
                                (resume_idx, resume_idx);
                            c
                        });
                        let (res, done) = pool_worker_step(ctrl);
                        if done && let Some(mut c) = controllers.remove(&key) {
                            c.teardown();
                        }
                        drop(reply.send(res));
                    }
                }
            }
            for (_, mut ctrl) in controllers {
                ctrl.teardown();
            }
        })
        .context("spawn animated art pool worker thread")?;
    Ok((tx, Some(join)))
}
