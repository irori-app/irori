//! [`HardwareService`] entry points for anti-cheat-safe manual offline game
//! pause and resume (`SIGSTOP`/`SIGCONT` on Linux).
//!
//! Safety invariants:
//! - Only offered on Linux when the session has a valid process-group PID
//!   (`pid > 1`), is not stopping, is not delegated to an external launcher,
//!   and is neither online/MMO nor protected by active anti-cheat.
//! - Mutes the game's own audio stream while paused (avoiding stuck audio
//!   buffers) and pauses playtime accounting via `BackgroundState`.
//! - Guaranteed resume on explicit unpause, drawer close, `Backend::stop_session`
//!   (`SIGCONT` before `SIGTERM`), and `Backend::shutdown`.

use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::GameId;

use crate::HardwareService;
use crate::audio::VolumeTarget;

/// Live manual-pause capability and state for a running game session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GamePauseStatus {
    /// True only when pausing is safe on this OS and for this game session.
    pub supported: bool,
    /// True while the process group is currently paused from the overlay drawer.
    pub paused: bool,
}

/// Snapshot of running-game fields needed to evaluate manual pause safety.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamePauseSessionInfo {
    pub pid: u32,
    pub stopping: bool,
    pub delegated: bool,
    pub online_or_anticheat: bool,
    pub manual_paused: bool,
}

/// Outcome of leaving a manual pause state for a running session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeavePauseOutcome {
    pub pid: u32,
    pub was_paused: bool,
    pub should_unmute: bool,
}

/// Weak-wired backend state bridge so `HardwareService` orchestrates signaling,
/// audio muting, and shutdown cleanup without growing `crates/services`.
pub trait GamePauseStore: Send + Sync {
    fn inspect(&self, id: &GameId) -> Option<GamePauseSessionInfo>;
    fn enter_pause(&self, id: &GameId) -> Option<bool>;
    fn mark_muted(&self, id: &GameId);
    fn leave_pause(&self, id: &GameId) -> Option<LeavePauseOutcome>;
}

/// Boxed [`GamePauseStore`] handle held in [`HardwareService`].
pub(crate) type GamePauseHooks = Arc<dyn GamePauseStore>;

/// Pure eligibility predicate for manual in-game `SIGSTOP`/`SIGCONT` pause.
fn can_manually_pause_game(
    is_linux: bool,
    pid: u32,
    stopping: bool,
    delegated_launch: bool,
    online_or_anticheat: bool,
) -> bool {
    is_linux
        && irori_platform::sleep_watch::valid_process_group_pid(pid).is_some()
        && !stopping
        && !delegated_launch
        && !online_or_anticheat
}

impl HardwareService {
    /// Query whether `id` can be safely paused from the overlay drawer and
    /// whether it is currently paused.
    pub fn game_pause_status(&self, id: &GameId) -> GamePauseStatus {
        let Some(store) = self.on_game_pause.get() else {
            return GamePauseStatus::default();
        };
        let Some(info) = store.inspect(id) else {
            return GamePauseStatus::default();
        };
        let supported = can_manually_pause_game(
            cfg!(target_os = "linux"),
            info.pid,
            info.stopping,
            info.delegated,
            info.online_or_anticheat,
        );
        GamePauseStatus {
            supported,
            paused: info.manual_paused,
        }
    }

    /// Pause (`paused = true`) or resume (`paused = false`) an eligible
    /// offline Linux game session.
    pub async fn set_game_paused(&self, id: &GameId, paused: bool) -> Result<GamePauseStatus> {
        if paused {
            self.pause_game_manually(id).await
        } else {
            self.resume_game_manually(id).await
        }
    }

    async fn pause_game_manually(&self, id: &GameId) -> Result<GamePauseStatus> {
        let Some(store) = self.on_game_pause.get() else {
            bail!("Manual game pause service is not initialized");
        };
        let status = self.game_pause_status(id);
        if !status.supported {
            bail!("Manual game pause is unavailable for this session");
        }
        if status.paused {
            return Ok(status);
        }
        let Some(info) = store.inspect(id) else {
            bail!("The game isn't running");
        };
        if !self.isolated && !irori_platform::sleep_watch::pause_process_group(info.pid) {
            bail!("Could not pause the game process group");
        }
        let Some(entered) = store.enter_pause(id) else {
            if !self.isolated && !irori_platform::sleep_watch::resume_process_group(info.pid) {
                tracing::debug!(
                    pid = info.pid,
                    "SIGCONT after game exited while pausing returned false"
                );
            }
            bail!("The game exited while pausing");
        };
        if entered
            && let Ok(audio) = self.audio(id).await
            && audio.game.is_some_and(|v| !v.muted)
            && self.toggle_mute(id, VolumeTarget::Game).await.is_ok()
        {
            store.mark_muted(id);
        }
        tracing::info!("manually paused offline game {id} (pgid {})", info.pid);
        Ok(GamePauseStatus {
            supported: true,
            paused: true,
        })
    }

    async fn resume_game_manually(&self, id: &GameId) -> Result<GamePauseStatus> {
        let Some(store) = self.on_game_pause.get() else {
            return Ok(GamePauseStatus::default());
        };
        let Some(outcome) = store.leave_pause(id) else {
            return Ok(GamePauseStatus::default());
        };
        if !outcome.was_paused {
            return Ok(self.game_pause_status(id));
        }
        if !self.isolated && !irori_platform::sleep_watch::resume_process_group(outcome.pid) {
            tracing::warn!(
                "SIGCONT for manually paused game {id} (pgid {}) returned false",
                outcome.pid
            );
        }
        if outcome.should_unmute
            && store.inspect(id).is_some()
            && let Ok(audio) = self.audio(id).await
            && audio.game.is_some_and(|v| v.muted)
            && let Err(err) = self.toggle_mute(id, VolumeTarget::Game).await
        {
            tracing::debug!("unmuting {id} after manual pause resume failed: {err:#}");
        }
        tracing::info!("resumed manually paused game {id} (pgid {})", outcome.pid);
        Ok(self.game_pause_status(id))
    }

    /// Idempotently resume `id` if it is currently paused from the overlay
    /// drawer (used on drawer close and cleanup paths).
    pub async fn resume_if_manually_paused(&self, id: &GameId) {
        if !self.game_pause_status(id).paused {
            return;
        }
        if let Err(err) = self.set_game_paused(id, false).await {
            tracing::warn!("auto-resuming paused game {id} failed: {err:#}");
        }
    }

    /// Resume every running game currently paused from the overlay drawer
    /// before application shutdown.
    pub async fn resume_all_manually_paused(&self) {
        for id in self.running_games() {
            self.resume_if_manually_paused(&id).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_pause_eligibility_enforces_os_pid_and_anticheat_guards() {
        assert!(can_manually_pause_game(true, 4242, false, false, false));
        assert!(!can_manually_pause_game(false, 4242, false, false, false));
        assert!(!can_manually_pause_game(true, 0, false, false, false));
        assert!(!can_manually_pause_game(true, 1, false, false, false));
        assert!(!can_manually_pause_game(true, 4242, true, false, false));
        assert!(!can_manually_pause_game(true, 4242, false, true, false));
        assert!(!can_manually_pause_game(true, 4242, false, false, true));
    }
}
