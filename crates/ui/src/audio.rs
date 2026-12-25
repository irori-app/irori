//! Platform audio playback helpers kept in `irori-ui` so `irori-ui-bigpicture`
//! stays free of `unsafe` OS FFI code.

use std::path::Path;

/// Play a WAV file asynchronously through Win32 `PlaySoundW`.
#[cfg(windows)]
pub fn play_wav_async(path: &Path) {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call;
    // SND_ASYNC copies what it needs before returning.
    #[expect(unsafe_code, reason = "OS audio playback FFI")]
    unsafe {
        PlaySoundW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

/// Stop any asynchronous waveform sound started via [`play_wav_async`].
#[cfg(windows)]
pub fn stop_wav() {
    use windows_sys::Win32::Media::Audio::PlaySoundW;
    // SAFETY: Passing NULL stops any currently playing asynchronous waveform sound.
    #[expect(unsafe_code, reason = "OS audio playback FFI")]
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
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
