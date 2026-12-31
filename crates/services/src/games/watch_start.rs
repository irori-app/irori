//! Deferred `Launching` -> `Playing` transition helpers for client-owned
//! launches (such as Steam starting silently in the system tray).

use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use irori_core::{CancellationToken, GameId, GameInfo, GameWatch, StatusKind, util};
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
    pub backend: Backend,
    pub id: GameId,
    pub game: Arc<GameInfo>,
    pub discord: Option<String>,
    pub discord_active: Arc<AtomicBool>,
    pub started_timing: Arc<Mutex<(Instant, String)>>,
    pub max_recent_games: usize,
    pub guard: Option<StatusGuard>,
}

/// Whether `DeferredPlayStart::activate` should politely close Steam's main
/// window back to the system tray once a launched Steam game starts on Linux.
#[cfg(any(target_os = "linux", test))]
fn should_auto_close_steam_window(
    is_linux: bool,
    reset_clock: bool,
    runner: &irori_core::Runner,
    isolated: bool,
    enabled: bool,
    in_gamepad_ui: bool,
) -> bool {
    is_linux
        && reset_clock
        && *runner == irori_core::Runner::Steam
        && !isolated
        && enabled
        && !in_gamepad_ui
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
            let presence = self.backend.hw.presence.clone();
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

    pub(super) fn into_callback(
        self,
        session_ended: CancellationToken,
    ) -> Box<dyn FnOnce() + Send> {
        Box::new(move || {
            let backend = self.backend.clone();
            let runner = self.id.runner.clone();
            self.activate(true);
            maybe_auto_close_steam_window(backend, runner, session_ended);
        })
    }
}

#[cfg(target_os = "linux")]
fn maybe_auto_close_steam_window(
    backend: Backend,
    runner: irori_core::Runner,
    session_ended: CancellationToken,
) {
    if should_auto_close_steam_window(
        true,
        true,
        &runner,
        backend.isolated,
        backend.settings.app().steam_auto_close_window,
        irori_core::platform::in_steam_gamepad_ui(),
    ) {
        let spawn_backend = backend.clone();
        spawn_backend.spawn(async move {
            let exclude_pids =
                irori_core::task::spawn_blocking(move || backend.running_game_pids())
                    .await
                    .unwrap_or_default();
            let closed =
                irori_platform::game_window::close_steam_main_window(exclude_pids, session_ended)
                    .await;
            if closed > 0 {
                tracing::debug!(closed, "auto-closed Steam main window after game start");
            }
        });
    }
}

#[cfg(not(target_os = "linux"))]
fn maybe_auto_close_steam_window(
    _backend: Backend,
    _runner: irori_core::Runner,
    _session_ended: CancellationToken,
) {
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
    let session_ended = CancellationToken::new();
    let result = match follow.probe {
        Some(probe) if follow.child.is_watchable() => {
            let cancel_on_exit = session_ended.clone();
            let on_started = follow
                .deferred_start
                .take()
                .map(|start| start.into_callback(cancel_on_exit));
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
    session_ended.cancel();
    drop(follow.deferred_start);
    result
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::should_auto_close_steam_window;

    #[test]
    fn steam_auto_close_window_guard_checks_all_conditions() {
        assert!(should_auto_close_steam_window(
            true,
            true,
            &Runner::Steam,
            false,
            true,
            false
        ));
        assert!(!should_auto_close_steam_window(
            false,
            true,
            &Runner::Steam,
            false,
            true,
            false
        ));
        assert!(!should_auto_close_steam_window(
            true,
            false,
            &Runner::Steam,
            false,
            true,
            false
        ));
        assert!(!should_auto_close_steam_window(
            true,
            true,
            &Runner::Gog,
            false,
            true,
            false
        ));
        assert!(!should_auto_close_steam_window(
            true,
            true,
            &Runner::Steam,
            true,
            true,
            false
        ));
        assert!(!should_auto_close_steam_window(
            true,
            true,
            &Runner::Steam,
            false,
            false,
            false
        ));
        assert!(!should_auto_close_steam_window(
            true,
            true,
            &Runner::Steam,
            false,
            true,
            true
        ));
    }
}
