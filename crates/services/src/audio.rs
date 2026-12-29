//! [`Backend`] entry points for system/game audio controls and shuffle sound effects.

use anyhow::Result;
use irori_core::GameId;
pub use irori_platform::audio::*;

use crate::Backend;

impl Backend {
    /// The process Irori started for the running game `id`.
    pub(crate) fn game_process(&self, id: &GameId) -> Option<GameProcess> {
        if self
            .activity
            .snapshot()
            .get(id)
            .is_some_and(|entry| !entry.controls())
        {
            return None;
        }
        let (pid, watch, _handoff) = {
            let guard = self.running.lock();
            let r = guard.get(id)?;
            (r.pid, r.watch.clone(), r.handoff.clone())
        };
        let delegated = watch.is_some();
        let extra_pids = {
            let pids = watch.map(|w| w.live_pids()).unwrap_or_default();
            #[cfg(windows)]
            let mut pids = pids;
            #[cfg(windows)]
            if let Some(h) = &_handoff {
                pids.extend(h.pids());
            }
            pids
        };
        // The opener of a watched game can be the user's shared Steam client.
        let pid = if delegated { *extra_pids.first()? } else { pid };
        let elapsed = self.playing_for(id).unwrap_or_default();
        let since = std::time::SystemTime::now()
            .checked_sub(elapsed)
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs().saturating_sub(1));
        Some(GameProcess {
            pid,
            extra_pids,
            since,
            #[cfg(windows)]
            handoff: _handoff,
        })
    }

    /// The system's volume and the running game's.
    pub async fn audio(&self, id: &GameId) -> Result<GameAudio> {
        irori_platform::audio::audio(self.game_process(id)).await
    }

    /// Move a volume by `step` percent (a game's streams all together) and
    /// unmute it; returns the sound as it is then.
    pub async fn change_volume(
        &self,
        id: &GameId,
        target: VolumeTarget,
        step: i32,
    ) -> Result<GameAudio> {
        let game = self.game_process(id);
        irori_platform::audio::change(game.clone(), target, Change::Step(step)).await?;
        irori_platform::audio::audio(game).await
    }

    /// Mute a volume, or unmute it when it is muted.
    pub async fn toggle_mute(&self, id: &GameId, target: VolumeTarget) -> Result<GameAudio> {
        let game = self.game_process(id);
        irori_platform::audio::change(game.clone(), target, Change::ToggleMute).await?;
        irori_platform::audio::audio(game).await
    }

    /// The sound outputs, the one in use marked.
    pub async fn audio_outputs(&self) -> Result<Vec<AudioOutput>> {
        irori_platform::audio::outputs().await
    }

    /// Send sound to `output` (an [`AudioOutput::id`]): the system's
    /// default, and the running game `id`'s sound with it.
    pub async fn set_audio_output(&self, id: &GameId, output: &str) -> Result<()> {
        irori_platform::audio::set_output(self.game_process(id), output.to_owned()).await
    }

    /// The microphones, the one in use marked.
    pub async fn audio_inputs(&self) -> Result<Vec<AudioOutput>> {
        irori_platform::audio::inputs().await
    }

    /// Record from `input` (an [`AudioOutput::id`] of
    /// [`Self::audio_inputs`]): the system's default microphone, which games
    /// follow unless they picked their own.
    pub async fn set_audio_input(&self, input: &str) -> Result<()> {
        irori_platform::audio::set_input(input.to_owned()).await
    }

    /// Move the system's volume by `step` percent for the controller's
    /// volume shortcut and unmute it; returns the volume as it is then, for
    /// the level shown over the game. No window shows a failure, so it is
    /// announced, and `None` comes back.
    pub async fn change_system_volume(&self, step: i32) -> Option<Volume> {
        let changed = async {
            irori_platform::audio::change(None, VolumeTarget::System, Change::Step(step)).await?;
            irori_platform::audio::audio(None).await
        };
        match changed.await {
            Ok(audio) => audio.system,
            Err(e) => {
                self.volume_failed(&e);
                None
            }
        }
    }

    fn volume_failed(&self, e: &anyhow::Error) {
        tracing::warn!("changing the volume: {e:#}");
        self.bus.notice(
            irori_core::Notice::new(irori_core::NoticeLevel::Error, "The volume wasn't changed")
                .message(format!("{e:#}"))
                .keys("shell.notice.volume_failed", None, &[]),
        );
    }

    /// Send sound to `output` from outside a game's overlay (Big Picture's
    /// home): the system's default, and a running game's sound with it.
    pub async fn set_system_audio_output(&self, output: &str) -> Result<()> {
        let game = self
            .running_games()
            .iter()
            .find_map(|id| self.game_process(id));
        irori_platform::audio::set_output(game, output.to_owned()).await
    }

    /// Move the system's volume by `step` percent, for the controller's
    /// volume shortcut (no window shows it, so a failure is announced).
    pub fn step_system_volume(&self, step: i32) {
        let b = self.clone();
        self.spawn(async move {
            if let Err(e) =
                irori_platform::audio::change(None, VolumeTarget::System, Change::Step(step)).await
            {
                b.volume_failed(&e);
            }
        });
    }

    /// Play a Surprise Me sound cue asynchronously without blocking the UI.
    pub fn play_shuffle_sfx(&self, cue: sfx::ShuffleSfx) {
        if !sfx::begin_playback_slot(cue) {
            return;
        }
        // Capture the cancellation generation before yielding to the runtime.
        self.spawn(sfx::play_cue_async(cue));
    }

    /// Stop any currently playing shuffle sound effect.
    pub fn stop_shuffle_sfx(&self) {
        sfx::stop_shuffle_sfx();
    }
}
