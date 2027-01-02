//! Safe background minimization of running games without process freezing.
//!
//! Instead of sending `SIGSTOP` / `NtSuspendProcess` (which breaks anti-cheat,
//! online sessions, and GPU drivers), minimizing a game to Big Picture:
//! - asks the window manager/compositor to minimize or move the game window
//!   (best-effort; Wayland compositors without programmatic minimize still let
//!   Irori come to the front);
//! - optionally mutes the game's own audio stream and restores it on resume;
//! - optionally applies a low temporary MangoHud FPS cap (when MangoHud owns
//!   the frame limiter, never fighting Gamescope or DXVK);
//! - optionally pauses Irori's session playtime accounting while minimized.

use std::time::{Duration, Instant};

use anyhow::Result;
use irori_core::GameId;

use crate::Backend;
use crate::audio::VolumeTarget;
use crate::game_window::{Minimized, Raised};

/// Per-running-game background minimization state.
#[derive(Debug, Default, Clone)]
pub(crate) struct BackgroundState {
    /// Whether the user minimized this game to Big Picture.
    pub(crate) minimized: bool,
    /// When playtime pausing started (only set when `pause_playtime_when_minimized` is enabled).
    pub(crate) paused_since: Option<Instant>,
    /// Total duration already paused across prior minimize/resume cycles.
    pub(crate) paused_total: Duration,
    /// True if Irori muted the game on minimize (so resume restores unmuted).
    pub(crate) muted_by_background: bool,
    /// Previous MangoHud `fps_limit` before applying the background cap.
    pub(crate) saved_fps_limit: Option<Option<u32>>,
}

impl BackgroundState {
    /// Total duration excluded from playtime so far (completed pauses plus any
    /// active pause right now).
    pub(crate) fn total_paused(&self, now: Instant) -> Duration {
        self.paused_total
            + self
                .paused_since
                .map(|since| now.saturating_duration_since(since))
                .unwrap_or_default()
    }

    /// Record entering the minimized state; returns true if newly minimized.
    pub(crate) fn enter_minimized(&mut self, pause_playtime: bool, now: Instant) -> bool {
        if self.minimized {
            return false;
        }
        self.minimized = true;
        if pause_playtime {
            self.paused_since = Some(now);
        }
        true
    }

    /// Record leaving the minimized state; returns `(was_muted, saved_fps_limit)`.
    pub(crate) fn leave_minimized(&mut self, now: Instant) -> (bool, Option<Option<u32>>) {
        self.minimized = false;
        if let Some(since) = self.paused_since.take() {
            self.paused_total += now.saturating_duration_since(since);
        }
        let unmute = std::mem::take(&mut self.muted_by_background);
        let restore_fps = self.saved_fps_limit.take();
        (unmute, restore_fps)
    }

    /// While minimized with a temporary background FPS cap active, store the
    /// user's newly edited FPS limit so resuming applies it instead of the old
    /// pre-minimize limit. Returns `true` when the temporary cap should remain
    /// active until resume.
    pub(crate) fn update_saved_fps_limit(&mut self, new_limit: Option<u32>) -> bool {
        if self.minimized && self.saved_fps_limit.is_some() {
            self.saved_fps_limit = Some(new_limit.filter(|&v| v > 0));
            true
        } else {
            false
        }
    }
}

impl Backend {
    /// When `id` is minimized under a temporary background FPS cap, record the
    /// user's newly configured FPS limit to apply on resume and return `true`.
    pub(crate) fn defer_fps_limit_while_minimized(
        &self,
        id: &GameId,
        new_limit: Option<u32>,
    ) -> bool {
        self.running
            .lock()
            .get_mut(id)
            .is_some_and(|r| r.background.update_saved_fps_limit(new_limit))
    }

    /// Safely minimize a running game to Big Picture without freezing its
    /// processes.
    ///
    /// When `apply_effects` is `false`, only asks the compositor/WM to minimize
    /// the game window without muting audio, capping FPS, or pausing playtime.
    /// Call again with `apply_effects = true` only after Irori's window has
    /// actually gained foreground focus so a compositor that refuses window
    /// activation never leaves the game muted in the foreground.
    pub async fn minimize_game_to_background(
        &self,
        id: &GameId,
        apply_effects: bool,
    ) -> Result<Minimized> {
        if !apply_effects {
            return self.minimize_game_window(id).await;
        }
        self.apply_background_effects(id, None).await?;
        Ok(Minimized::Minimized)
    }

    #[cfg(windows)]
    pub(crate) async fn minimize_background(
        &self,
        id: &GameId,
        already_minimized: Option<Instant>,
    ) -> Result<Minimized> {
        let applied = self.apply_background_effects(id, already_minimized).await?;
        if !applied {
            return Ok(Minimized::NoWindow);
        }
        if already_minimized.is_some() {
            return Ok(Minimized::Minimized);
        }
        Ok(self
            .minimize_game_window(id)
            .await
            .unwrap_or(Minimized::Unsupported))
    }

    async fn apply_background_effects(
        &self,
        id: &GameId,
        already_minimized: Option<Instant>,
    ) -> Result<bool> {
        let prefs = self.settings.app().big_picture.clone();
        let now = Instant::now();
        let entered = {
            let mut running = self.running.lock();
            let Some(game) = running.get_mut(id) else {
                anyhow::bail!("The game isn't running");
            };
            if already_minimized.is_some_and(|start| start != game.started || game.stopping) {
                return Ok(false);
            }
            game.background
                .enter_minimized(prefs.pause_playtime_when_minimized, now)
        };

        if entered
            && prefs.mute_background_game
            && !self.isolated
            && let Ok(audio) = self.hw.audio(id).await
            && audio.game.is_some_and(|v| !v.muted)
            && self.hw.toggle_mute(id, VolumeTarget::Game).await.is_ok()
            && let Some(game) = self.running.lock().get_mut(id)
        {
            game.background.muted_by_background = true;
        }

        if entered
            && prefs.background_fps_cap > 0
            && !self.isolated
            && let Some(mut state) = self.mangohud(id).await
            && state.limits
        {
            let prev = state.fps_limit;
            let cap = prefs.background_fps_cap.clamp(5, 60);
            if prev.is_none_or(|p| p > cap) {
                state.fps_limit = Some(cap);
                if self.set_mangohud(id, state).await.is_ok()
                    && let Some(game) = self.running.lock().get_mut(id)
                {
                    game.background.saved_fps_limit = Some(prev);
                }
            }
        }

        Ok(true)
    }

    /// Restore audio mute, MangoHud FPS cap, and playtime tracking for a
    /// minimized game without changing window focus (used both by explicit
    /// Resume and automatically when Big Picture loses focus or exits).
    async fn restore_background_state(&self, id: &GameId) -> Result<()> {
        let now = Instant::now();
        let (should_unmute, restore_fps) = {
            let mut running = self.running.lock();
            let Some(game) = running.get_mut(id) else {
                anyhow::bail!("The game isn't running");
            };
            game.background.leave_minimized(now)
        };

        if should_unmute
            && let Ok(audio) = self.hw.audio(id).await
            && audio.game.is_some_and(|v| v.muted)
        {
            let _ = self.hw.toggle_mute(id, VolumeTarget::Game).await;
        }

        if let Some(prev_fps) = restore_fps
            && let Some(mut state) = self.mangohud(id).await
            && state.limits
        {
            state.fps_limit = prev_fps;
            let _ = self.set_mangohud(id, state).await;
        }
        Ok(())
    }

    /// Restore any games currently minimized in background when Big Picture
    /// loses window focus (e.g. the user Alt+Tabbed back to the game) or exits.
    pub async fn restore_minimized_games_on_blur(&self) {
        let minimized_ids: Vec<GameId> = {
            let running = self.running.lock();
            running
                .iter()
                .filter(|(_, g)| g.background.minimized)
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in minimized_ids {
            let _ = self.restore_background_state(&id).await;
        }
    }

    /// Resume a running game from the background: restore audio mute, MangoHud
    /// FPS cap, playtime tracking, and bring its window back to front.
    pub async fn resume_game_from_background(&self, id: &GameId) -> Result<Raised> {
        self.restore_background_state(id).await?;
        self.focus_game_window(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_state_tracks_paused_playtime_across_cycles() {
        let t0 = Instant::now();
        let mut bg = BackgroundState::default();
        assert!(bg.enter_minimized(true, t0));
        assert!(!bg.enter_minimized(true, t0 + Duration::from_secs(1)));
        assert_eq!(
            bg.total_paused(t0 + Duration::from_secs(10)),
            Duration::from_secs(10)
        );

        bg.muted_by_background = true;
        bg.saved_fps_limit = Some(Some(120));
        let (unmute, fps) = bg.leave_minimized(t0 + Duration::from_secs(15));
        assert!(unmute);
        assert_eq!(fps, Some(Some(120)));
        assert!(!bg.minimized);
        assert_eq!(
            bg.total_paused(t0 + Duration::from_secs(20)),
            Duration::from_secs(15)
        );

        // Second cycle without playtime pause keeps prior total only.
        assert!(bg.enter_minimized(false, t0 + Duration::from_secs(25)));
        let (unmute2, fps2) = bg.leave_minimized(t0 + Duration::from_secs(35));
        assert!(!unmute2);
        assert_eq!(fps2, None);
        assert_eq!(
            bg.total_paused(t0 + Duration::from_secs(40)),
            Duration::from_secs(15)
        );
    }

    #[test]
    fn background_fps_limit_edit_while_minimized_survives_resume() {
        let t0 = Instant::now();
        let mut bg = BackgroundState::default();
        assert!(!bg.update_saved_fps_limit(Some(90)), "not minimized yet");

        assert!(bg.enter_minimized(true, t0));
        bg.saved_fps_limit = Some(Some(60));
        // User raises FPS limit to 120 in Big Picture while game is minimized.
        assert!(bg.update_saved_fps_limit(Some(120)));
        let (_, restored) = bg.leave_minimized(t0 + Duration::from_secs(5));
        assert_eq!(
            restored,
            Some(Some(120)),
            "resuming must apply the newly configured FPS limit, not the stale 60"
        );

        // User clears FPS limit to Unlimited (0 / None) while minimized.
        assert!(bg.enter_minimized(false, t0 + Duration::from_secs(10)));
        bg.saved_fps_limit = Some(Some(120));
        assert!(bg.update_saved_fps_limit(Some(0)));
        let (_, restored_unlimited) = bg.leave_minimized(t0 + Duration::from_secs(15));
        assert_eq!(restored_unlimited, Some(None));
    }

    #[tokio::test]
    async fn minimize_window_stage_does_not_mark_background_state_until_effects_applied() {
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");
        backend
            .settings
            .update_app(|s| s.big_picture.pause_playtime_when_minimized = true);
        let id = GameId::new(irori_core::Runner::Sideload, "bg-stage-test");
        backend.running.lock().insert(
            id.clone(),
            crate::games::RunningGame {
                pid: 4242,
                started: Instant::now(),
                stopping: false,
                watch: None,
                sandbox: None,
                sandbox_job: None,
                elevated: false,
                handoff: None,
                wine_prefix: None,
                background: BackgroundState::default(),
                auto_play_revert: None,
            },
        );

        let res = backend
            .minimize_game_to_background(&id, false)
            .await
            .expect("window-only minimize");
        assert_eq!(res, Minimized::Unsupported);
        {
            let guard = backend.running.lock();
            let game = guard.get(&id).expect("running entry");
            assert!(
                !game.background.minimized,
                "window-only minimize must not enter minimized state before focus"
            );
            assert!(game.background.paused_since.is_none());
            assert!(!game.background.muted_by_background);
        }

        let res = backend
            .minimize_game_to_background(&id, true)
            .await
            .expect("apply background effects");
        assert_eq!(res, Minimized::Minimized);
        {
            let guard = backend.running.lock();
            let game = guard.get(&id).expect("running entry");
            assert!(game.background.minimized);
            assert!(game.background.paused_since.is_some());
        }

        backend.restore_minimized_games_on_blur().await;
        let guard = backend.running.lock();
        let game = guard.get(&id).expect("running entry");
        assert!(!game.background.minimized);
        assert!(game.background.paused_since.is_none());
    }
}
