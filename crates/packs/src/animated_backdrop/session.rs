//! On-demand worker session and RAII owner for [`AnimatedBackdropController`].

use std::future::Future;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use image::RgbaImage;

use super::{
    AnimatedBackdropController, BackdropConfig, BackdropPauseReason, BackdropPauseSet, BackdropStep,
};

type WorkerReply = Result<(BackdropStep, usize)>;
type WorkerHandle = (
    mpsc::SyncSender<mpsc::SyncSender<WorkerReply>>,
    Option<JoinHandle<()>>,
);

#[derive(Default)]
struct SessionState {
    path: PathBuf,
    config: BackdropConfig,
    pause_reasons: BackdropPauseSet,
    resume_frame_index: usize,
    generation: u64,
    finished: bool,
    worker: Option<WorkerHandle>,
}

/// `Send + Sync` handle driving [`AnimatedBackdropController`] on an on-demand
/// worker thread that exits immediately whenever paused, static/finished, or dropped.
#[derive(Clone)]
pub struct BackdropSession(Arc<Mutex<SessionState>>);

impl BackdropSession {
    pub fn new(path: PathBuf, config: BackdropConfig) -> Self {
        Self(Arc::new(Mutex::new(SessionState {
            path,
            config,
            ..SessionState::default()
        })))
    }

    pub fn is_paused(&self) -> bool {
        self.0.lock().map_or(true, |s| !s.pause_reasons.is_empty())
    }

    pub fn has_live_worker(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.worker.is_some())
    }

    fn pause_and_take_worker(&self, reason: BackdropPauseReason) -> Option<WorkerHandle> {
        self.0.lock().ok().and_then(|mut s| {
            s.pause_reasons.insert(reason);
            s.generation = s.generation.saturating_add(1);
            if reason == BackdropPauseReason::ImmediateTeardown {
                (s.resume_frame_index, s.finished) = (0, false);
            }
            s.worker.take()
        })
    }

    pub fn pause(&self, reason: BackdropPauseReason) {
        drop(self.pause_and_take_worker(reason));
    }

    /// Cancel caller timer slot and pause/evict the session atomically.
    pub fn pause_and_cancel<T>(&self, reason: BackdropPauseReason, timer: &mut Option<T>) {
        *timer = None;
        self.pause(reason);
    }

    /// Synchronous teardown waiting for the worker thread so the OS file handle is closed.
    pub fn teardown_and_wait(&self) {
        if let Some((tx, mut join)) =
            self.pause_and_take_worker(BackdropPauseReason::ImmediateTeardown)
        {
            drop(tx);
            if let Some(h) = join.take()
                && let Err(e) = h.join()
            {
                tracing::warn!("animated backdrop worker panicked during teardown: {e:?}");
            }
        }
    }

    pub fn resume(&self, reason: BackdropPauseReason) -> bool {
        self.0.lock().ok().is_some_and(|mut s| {
            s.pause_reasons.remove(reason);
            s.pause_reasons.is_empty() && !s.finished
        })
    }

    pub fn resume_session(&self, reason: BackdropPauseReason, idle_timer: bool) -> Option<Self> {
        (self.resume(reason) && idle_timer).then(|| self.clone())
    }

    pub fn step_next_frame(&self) -> Result<BackdropStep> {
        let (tx, epoch) = {
            let Ok(mut s) = self.0.lock() else {
                bail!("backdrop session lock poisoned")
            };
            if !s.pause_reasons.is_empty() {
                return Ok(BackdropStep::Paused);
            }
            if s.finished {
                return Ok(BackdropStep::Finished);
            }
            if s.worker.is_none() {
                let w =
                    spawn_backdrop_worker(s.path.clone(), s.config.clone(), s.resume_frame_index)?;
                s.worker = Some(w);
            }
            let Some((tx, _)) = s.worker.as_ref() else {
                return Ok(BackdropStep::Paused);
            };
            (tx.clone(), s.generation)
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let Some(worker_res) = tx.send(reply_tx).ok().and_then(|()| reply_rx.recv().ok()) else {
            return Ok(BackdropStep::Paused);
        };
        let Ok(mut s) = self.0.lock() else {
            return Ok(BackdropStep::Paused);
        };
        if s.generation != epoch || !s.pause_reasons.is_empty() {
            return Ok(BackdropStep::Paused);
        }
        let (step, next_idx) = match worker_res {
            Ok(v) => v,
            Err(err) => {
                s.finished = true;
                drop(s.worker.take());
                return Err(err);
            }
        };
        s.resume_frame_index = next_idx;
        let ended = matches!(step, BackdropStep::Finished)
            || matches!(
                step,
                BackdropStep::Frame {
                    next_delay: None,
                    ..
                }
            );
        if ended {
            s.finished = true;
            drop(s.worker.take());
        }
        Ok(step)
    }

    pub fn step_next_image(&self) -> Option<(image::Frame, Option<Duration>)> {
        match self.step_next_frame() {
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
                tracing::warn!("animated backdrop decode failed: {err:#}");
                None
            }
        }
    }

    pub fn step_future(
        &self,
    ) -> impl Future<Output = Option<(image::Frame, Option<Duration>)>> + Send + 'static {
        let session = self.clone();
        async move { session.step_next_image() }
    }
}

/// Non-`Clone` RAII owner guaranteeing immediate teardown on drop.
pub struct BackdropOwner(BackdropSession);

impl BackdropOwner {
    pub fn new(path: PathBuf, config: BackdropConfig) -> Self {
        Self(BackdropSession::new(path, config))
    }

    pub fn with_defaults(path: PathBuf) -> Self {
        Self::new(path, BackdropConfig::default())
    }

    pub fn session(&self) -> BackdropSession {
        self.0.clone()
    }
}

impl Deref for BackdropOwner {
    type Target = BackdropSession;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for BackdropOwner {
    fn drop(&mut self) {
        self.0.pause(BackdropPauseReason::ImmediateTeardown);
    }
}

fn worker_step(ctrl: &mut AnimatedBackdropController) -> (WorkerReply, bool) {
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

fn spawn_backdrop_worker(path: PathBuf, cfg: BackdropConfig, idx: usize) -> Result<WorkerHandle> {
    let (tx, rx) = mpsc::sync_channel::<mpsc::SyncSender<WorkerReply>>(1);
    let join = thread::Builder::new()
        .name("irori-backdrop".to_string())
        .spawn(move || {
            let mut ctrl = AnimatedBackdropController::with_config(path, cfg);
            (ctrl.resume_frame_index, ctrl.pending_resume_skip) = (idx, idx);
            while let Ok(reply_tx) = rx.recv() {
                let (reply, exit) = worker_step(&mut ctrl);
                if reply_tx.send(reply).is_err() || exit {
                    break;
                }
            }
            ctrl.teardown();
        })
        .context("spawn animated backdrop worker thread")?;
    Ok((tx, Some(join)))
}
