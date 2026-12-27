//! Platform audio playback helpers kept in `irori-ui` so `irori-ui-bigpicture`
//! stays free of platform audio code.

#[cfg(not(windows))]
use std::path::Path;

/// Wake the sound output, or keep it awake, because cues may follow. Only
/// Windows needs it; elsewhere the system's own player opens the output.
pub fn warm_cues() {
    #[cfg(windows)]
    irori_platform::audio::warm_cues();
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
