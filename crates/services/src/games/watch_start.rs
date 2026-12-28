//! Deferred `Launching` -> `Playing` transition helpers for client-owned
//! launches (such as Steam starting silently in the system tray).

use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, GameWatch, StatusKind, util};
use parking_lot::Mutex;

use super::append_log;
use super::sandbox_spawn::LaunchedChild;
use crate::Backend;
use crate::follow::{Handoff, Probe, WaitFn};
use crate::status::StatusGuard;

/// Build `(running_probe, started_probe, wait_fn)` for a store's [`GameWatch`]
/// or a third-party launcher's install folder.
pub(super) fn session_watch_probes(
    watch: Option<&Arc<dyn GameWatch>>,
    id: &GameId,
    game: &GameInfo,
) -> (Option<Probe>, Option<Probe>, Option<WaitFn>) {
    match watch {
        Some(watch) => {
            let w1 = watch.clone();
            let w2 = watch.clone();
            let w3 = watch.clone();
            (
                Some(Arc::new(move || w1.running())),
                Some(Arc::new(move || w2.started())),
                Some(Arc::new(move |timeout| w3.wait_for_exit(timeout))),
            )
        }
        None => match (id.runner == irori_core::Runner::Launchers)
            .then(|| game.install.as_ref().map(|i| i.install_path.clone()))
            .flatten()
            .filter(|p| !p.is_empty())
        {
            Some(folder) => {
                let (probe, wait) = crate::follow::folder_watch(folder);
                (Some(probe), None, wait)
            }
            None => (None, None, None),
        },
    }
}

/// Inputs required to promote a deferred launch from `Launching` to `Playing`
/// once the game process first appears.
pub(super) struct DeferredPlayStart {
    pub update: irori_core::activity::Update,
    pub process: Option<irori_core::activity::ProcessId>,
    pub backend: Backend,
    pub id: GameId,
    pub game: Arc<GameInfo>,
    pub discord: Option<String>,
    pub discord_active: Arc<AtomicBool>,
    pub started_timing: Arc<Mutex<(Instant, String)>>,
    pub max_recent_games: usize,
    pub guard: Option<StatusGuard>,
}

impl DeferredPlayStart {
    /// Transition the session to `Playing`, record launch recency, and start
    /// Discord Rich Presence. When `reset_clock` is true (deferred external
    /// launcher start), resets the session clock to now so launcher boot time
    /// is not counted as playtime.
    pub(super) fn activate(mut self, reset_clock: bool) {
        if reset_clock {
            let now = Instant::now();
            let now_rfc3339 = util::now_rfc3339();
            *self.started_timing.lock() = (now, now_rfc3339);
            if let Some(running) = self.backend.running.lock().get_mut(&self.id) {
                running.started = now;
            }
        }
        self.update
            .transition(irori_core::activity::Phase::Playing, self.process);
        irori_core::activity_metrics::mark("playing");
        self.backend.statuses.set(&self.id, StatusKind::Playing);
        if let Some(guard) = self.guard.take() {
            guard.hand_off();
        }
        self.backend
            .userdata
            .record_launch(&self.id, self.max_recent_games);
        if let Some(revert) = self.backend.userdata.auto_mark_playing(&self.id)
            && let Some(running) = self.backend.running.lock().get_mut(&self.id)
        {
            running.auto_play_revert = Some(revert);
        }
        if let Some(application) = self.discord {
            let presence = self.backend.presence.clone();
            let started_ms = (util::unix_now() as i64).saturating_mul(1000);
            let shown = crate::discord::Shown::with_cover_fallback(
                application,
                &self.id,
                &self.game,
                started_ms,
                || {
                    self.backend
                        .store(&self.id.runner)
                        .and_then(|store| store.remote_cover_url(&self.id.app_name))
                },
            );
            let presence_id = self.id.clone();
            self.discord_active.store(true, Ordering::Relaxed);
            self.backend
                .spawn(async move { presence.playing(presence_id, shown) });
        }
    }

    pub(super) fn into_callback(self) -> Box<dyn FnOnce() + Send> {
        Box::new(move || self.activate(true))
    }
}

/// Inputs for [`wait_for_session`].
pub(super) struct SessionFollow<'a> {
    pub child: &'a mut LaunchedChild,
    pub probe: Option<Probe>,
    pub started_probe: Option<Probe>,
    pub wait: Option<WaitFn>,
    pub handoff: Option<Arc<Handoff>>,
    pub defer_playing: bool,
    pub cancel: CancellationToken,
    pub deferred_start: Option<DeferredPlayStart>,
    pub log_file: &'a Path,
}

/// Wait for a launched game session to end, following either its watch/folder
/// probe or handoff descendants. Returns `(exit_status, record_session)`.
pub(super) async fn wait_for_session(mut follow: SessionFollow<'_>) -> (Option<ExitStatus>, bool) {
    let result = match follow.probe {
        Some(probe) if follow.child.is_watchable() => {
            let on_started = follow
                .deferred_start
                .take()
                .map(DeferredPlayStart::into_callback);
            let outcome = crate::follow::follow_with_start(
                follow.child,
                probe,
                follow.started_probe,
                follow.wait,
                follow.defer_playing.then_some(follow.cancel),
                on_started,
            )
            .await;
            (outcome.exit, !follow.defer_playing || outcome.started)
        }
        _ => {
            let status = follow.child.wait().await;
            // A launcher that handed over: the game it started is the session.
            if let Some(handoff) = follow.handoff {
                let h = handoff.clone();
                let left = irori_core::task::spawn_blocking(move || h.running())
                    .await
                    .unwrap_or(false);
                if left {
                    append_log(
                        follow.log_file,
                        "\nThe started program exited and left the game running; following it.\n",
                    );
                    crate::follow::wait_while_with(handoff.probe(), handoff.wait_fn()).await;
                }
            }
            (status, true)
        }
    };
    drop(follow.deferred_start);
    result
}

impl Backend {
    pub(super) async fn reserve_launch(
        &self,
        id: &GameId,
    ) -> anyhow::Result<irori_core::activity::Session> {
        use anyhow::Context as _;
        if self.is_running(id) {
            anyhow::bail!("already running");
        }
        let activity = self
            .session_events
            .begin(id, irori_core::activity::Origin::Launch, None)
            .context("already running")?;
        // "Start when ready": if first-launch preparation is already running
        // for this game, wait for it to finish rather than refusing the click.
        if let Some(notify) = self.preparing_waiter(id) {
            self.statuses.context(id, "Starting once setup finishes");
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .preparing_waiter(id)
                .is_some_and(|cur| Arc::ptr_eq(&cur, &notify))
            {
                notified.await;
            }
            if self.is_running(id) {
                anyhow::bail!("already running");
            }
        }
        if self.statuses.is_busy(id) {
            anyhow::bail!("another operation is in progress");
        }
        Ok(activity)
    }
}
