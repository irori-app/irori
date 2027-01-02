//! OS and hardware platform bridges for Irori.
//!
//! Isolates Linux (`ashpd`/`zbus`/`x11rb`), Windows (`windows`/`windows-sys`/`windows-registry`),
//! and macOS (CoreAudio, `screencapture`, `osascript`) system calls and FFI behind safe Rust APIs
//! so `irori-services` stays `#![forbid(unsafe_code)]`.

pub mod audio;
pub mod bluetooth;
pub mod brightness;
pub mod capture;
pub mod confined_fs;
pub mod controller_link;
pub mod desktop_theme;
pub mod displays;
pub mod follow;
pub mod game_window;
pub mod gamescope_atoms;
pub mod gpu_hide;
pub mod gpu_preference;
pub mod inhibit;
pub mod network;
pub mod now_playing;
pub mod pipe;
pub mod power;
pub mod prefix_diff;
pub mod process_hardening;
pub mod process_util;
pub mod screen;
pub mod shortcuts;
pub mod sleep_watch;
pub mod text_inject;
pub mod trash;
pub mod wifi;
pub mod windows_elevate;

/// The user cancelled a launch while it was being prepared (or declined a
/// Windows UAC prompt). Found anywhere in an `anyhow` chain; it is the user's
/// own doing, so screens show no error for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchCancelled;

impl LaunchCancelled {
    /// Whether `error` is a cancelled launch.
    pub fn of(error: &anyhow::Error) -> bool {
        error.chain().any(|e| e.is::<LaunchCancelled>())
    }
}

impl std::fmt::Display for LaunchCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The launch was cancelled")
    }
}

impl std::error::Error for LaunchCancelled {}
