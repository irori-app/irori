//! System sleep/resume orchestration (`org.freedesktop.login1`
//! `PrepareForSleep` on Linux) for safe game muting, opt-in offline game
//! pause/resume (`SIGSTOP`/`SIGCONT`), and post-wake hardware re-probing.

use irori_core::{Event, GameId, GameInfo, GameMode, Runner};

use crate::Backend;
use crate::audio::VolumeTarget;

/// State tracked across a system suspend -> resume cycle so only actions Irori
/// took on suspend are undone on wake.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SleepResumeState {
    /// Whether the system is currently between `PrepareForSleep(true)` and
    /// `PrepareForSleep(false)`.
    pub suspending: bool,
    /// Games whose process group was paused with `SIGSTOP` on suspend.
    pub paused_games: Vec<(GameId, u32)>,
    /// Games whose audio stream was muted by Irori specifically for suspend.
    pub muted_games: Vec<GameId>,
}

/// Pure eligibility check for opt-in `SIGSTOP` game pause on system suspend.
///
/// Never pauses games when the opt-in preference is off, when the game is
/// online/multiplayer, when active anti-cheat is detected, or when an external
/// launcher owns the process tree (`delegated_launch`).
fn should_pause_game_on_sleep(
    pause_pref: bool,
    is_online_mode: bool,
    has_anticheat: bool,
    delegated_launch: bool,
) -> bool {
    pause_pref && !is_online_mode && !has_anticheat && !delegated_launch
}

/// Inspect cached metadata for `game` to decide whether it is an online or
/// anti-cheat title that must never receive `SIGSTOP`.
fn game_is_online_or_anticheat(game: Option<&GameInfo>) -> (bool, bool) {
    let Some(info) = game else {
        return (false, false);
    };
    let is_online = info
        .game_modes
        .iter()
        .any(|m| matches!(m, GameMode::Online | GameMode::Mmo));
    let steam_app_id = (info.runner() == Runner::Steam).then_some(info.app_name.as_str());
    let has_anticheat =
        !irori_extras::anticheat::cached_active_anticheat(&info.title, steam_app_id).is_empty();
    (is_online, has_anticheat)
}

impl SleepResumeState {
    /// Record entering suspend; returns `false` if already suspending.
    fn begin_suspend(&mut self) -> bool {
        if self.suspending {
            return false;
        }
        self.suspending = true;
        true
    }

    /// Record exiting suspend and return `(paused_games, muted_games)` to restore.
    fn finish_resume(&mut self) -> (Vec<(GameId, u32)>, Vec<GameId>) {
        self.suspending = false;
        let paused = std::mem::take(&mut self.paused_games);
        let muted = std::mem::take(&mut self.muted_games);
        (paused, muted)
    }
}

impl Backend {
    /// Start the event-driven `org.freedesktop.login1.Manager.PrepareForSleep`
    /// watcher on Linux (0% idle CPU via `zbus` `async-io`).
    pub(crate) fn start_sleep_watcher(&self) {
        #[cfg(windows)]
        {
            // GPUI delivers WM_POWERBROADCAST even with the shell hidden.
            let mut rx = self.subscribe();
            let b = self.clone();
            self.spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(Event::SystemSuspending) => b.session_sleep(true),
                        Ok(Event::SystemResumed)
                        | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            b.session_sleep(false);
                            b.activity_refresh.notify_waiters();
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            });
        }
        if !cfg!(target_os = "linux") {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        self.spawn(async move {
            irori_platform::sleep_watch::watch_prepare_for_sleep(tx).await;
        });
        let b = self.clone();
        self.spawn(async move {
            while let Some(suspending) = rx.recv().await {
                b.handle_prepare_for_sleep(suspending).await;
            }
        });
    }

    /// Process one `PrepareForSleep(suspending)` transition.
    async fn handle_prepare_for_sleep(&self, suspending: bool) {
        if suspending {
            self.on_system_suspending().await;
        } else {
            self.on_system_resumed().await;
        }
    }

    fn session_sleep(&self, entering: bool) {
        let now = std::time::Instant::now();
        for game in self.running.lock().values_mut() {
            game.background.sleep(entering, now);
        }
    }

    async fn on_system_suspending(&self) {
        {
            let mut state = self.sleep_state.lock();
            if !state.begin_suspend() {
                return;
            }
        }
        self.session_sleep(true);
        self.bus.emit(Event::SystemSuspending);

        let pause_pref = self.settings.app().big_picture.pause_game_on_sleep;
        let snapshot: Vec<(GameId, u32, bool)> = {
            let running = self.running.lock();
            running
                .iter()
                .map(|(id, g)| (id.clone(), g.pid, g.watch.is_some()))
                .collect()
        };

        let mut muted_games = Vec::new();
        let mut paused_games = Vec::new();
        for (id, pid, delegated) in snapshot {
            if let Ok(audio) = self.audio(&id).await
                && audio.game.is_some_and(|v| !v.muted)
                && self.toggle_mute(&id, VolumeTarget::Game).await.is_ok()
            {
                muted_games.push(id.clone());
            }
            let info = self.game(&id);
            let (is_online, has_anticheat) = game_is_online_or_anticheat(info.as_deref());
            if should_pause_game_on_sleep(pause_pref, is_online, has_anticheat, delegated)
                && irori_platform::sleep_watch::pause_process_group(pid)
            {
                tracing::info!("paused offline game {id} (pgid {pid}) before suspend");
                paused_games.push((id, pid));
            }
        }

        let mut state = self.sleep_state.lock();
        state.muted_games = muted_games;
        state.paused_games = paused_games;
    }

    async fn on_system_resumed(&self) {
        self.session_sleep(false);
        self.activity_refresh.notify_waiters();
        let (paused_games, muted_games) = {
            let mut state = self.sleep_state.lock();
            state.finish_resume()
        };

        for (id, pid) in paused_games {
            if irori_platform::sleep_watch::resume_process_group(pid) {
                tracing::info!("resumed game {id} (pgid {pid}) after wake");
            }
        }
        for id in muted_games {
            if self.is_running(&id)
                && let Ok(audio) = self.audio(&id).await
                && audio.game.is_some_and(|v| v.muted)
                && let Err(err) = self.toggle_mute(&id, VolumeTarget::Game).await
            {
                tracing::debug!("unmuting {id} after wake failed: {err:#}");
            }
        }

        self.bus.emit(Event::SystemResumed);

        // Trigger a single async display cache refresh on wake (no polling).
        if !self.isolated {
            let b = self.clone();
            self.spawn(async move {
                let report = b.displays(true).await;
                tracing::debug!(
                    displays = report.displays.len(),
                    "re-probed displays after system wake"
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_eligibility_respects_opt_in_online_anticheat_and_delegated_flags() {
        assert!(!should_pause_game_on_sleep(false, false, false, false));
        assert!(should_pause_game_on_sleep(true, false, false, false));
        assert!(!should_pause_game_on_sleep(true, true, false, false));
        assert!(!should_pause_game_on_sleep(true, false, true, false));
        assert!(!should_pause_game_on_sleep(true, false, false, true));
    }

    #[test]
    fn sleep_resume_state_deduplicates_suspend_and_drains_on_wake() {
        let mut st = SleepResumeState::default();
        assert!(st.begin_suspend());
        assert!(!st.begin_suspend(), "duplicate suspend signal ignored");
        let game = GameId::new(Runner::Gog, "1");
        st.paused_games.push((game.clone(), 1234));
        st.muted_games.push(game.clone());

        let (paused, muted) = st.finish_resume();
        assert!(!st.suspending);
        assert_eq!(paused, vec![(game.clone(), 1234)]);
        assert_eq!(muted, vec![game]);
        assert!(st.paused_games.is_empty());
        assert!(st.muted_games.is_empty());
    }

    #[test]
    fn detects_online_and_mmo_game_modes() {
        let mut info = GameInfo {
            runner: Some(Runner::Gog),
            app_name: "a".to_owned(),
            title: "Offline RPG".to_owned(),
            ..GameInfo::default()
        };
        assert!(!game_is_online_or_anticheat(Some(&info)).0);

        info.game_modes = vec![GameMode::Single, GameMode::Online];
        assert!(game_is_online_or_anticheat(Some(&info)).0);

        info.game_modes = vec![GameMode::Mmo];
        assert!(game_is_online_or_anticheat(Some(&info)).0);
    }
}
