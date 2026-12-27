//! Platform audio playback helpers kept in `irori-ui` so `irori-ui-bigpicture`
//! stays free of platform audio code.

use std::path::Path;

#[cfg(windows)]
use irori_platform::audio::{CueGroup, play_cue_file, stop_cues};

/// Play a navigation cue's WAV file. Call it from a blocking thread.
#[cfg(windows)]
pub fn play_navigation_cue(path: &Path) {
    play_cue_file(path, CueGroup::Navigation);
}

/// Stop the navigation cues sounding now.
#[cfg(windows)]
pub fn stop_navigation_cues() {
    stop_cues(CueGroup::Navigation);
}

/// Play the startup jingle's WAV file. Call it from a blocking thread.
#[cfg(windows)]
pub fn play_intro_cue(path: &Path) {
    play_cue_file(path, CueGroup::Intro);
}

/// Stop the startup jingle and leave the navigation cues alone.
#[cfg(windows)]
pub fn stop_intro_cue() {
    stop_cues(CueGroup::Intro);
}

/// Wake the sound output, or keep it awake, because cues may follow. Only
/// Windows needs it; elsewhere the system's own player opens the output.
pub fn warm_cues() {
    #[cfg(windows)]
    irori_platform::audio::warm_cues();
}

/// Let the sound output close: no more cues are expected.
pub fn release_cues() {
    #[cfg(windows)]
    irori_platform::audio::release_cues();
}

/// Start an external short audio player (`aplay`, `paplay`, `pw-play`, `afplay`)
/// for cancellable intro sound playback.
#[cfg(not(windows))]
pub fn spawn_audio_player(
    program: &Path,
    audio_path: &Path,
) -> std::io::Result<tokio::process::Child> {
    irori_platform::process_util::spawn_audio_player(program, audio_path)
}
