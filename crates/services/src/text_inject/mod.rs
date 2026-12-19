//! Cross-platform synthetic keyboard input for the in-game On-Screen Keyboard
//! (OSK):
//! - Linux (`linux.rs`): X11/XWayland `XTest` (`x11rb::protocol::xtest`) with
//!   `wtype` fallback for native Wayland wlroots surfaces.
//! - Windows (`windows.rs`): Win32 `SendInput` with `KEYEVENTF_UNICODE` (works
//!   independently of keyboard layout and supports diacritics/Unicode) plus
//!   virtual keys for Backspace/Enter/Tab/Escape.
//! - macOS (`macos.rs`): `CoreGraphics` `CGEventCreateKeyboardEvent` +
//!   `CGEventKeyboardSetUnicodeString` + `CGEventPost(kCGHIDEventTap)` via
//!   direct system framework FFI (zero extra dylibs) with an `AXIsProcessTrusted`
//!   Accessibility permission check.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub(super) async fn inject(_key: InjectedKey) -> Result<()> {
        anyhow::bail!("Synthetic keyboard injection is unavailable on this platform")
    }
}

use anyhow::Result;

use crate::Backend;

/// One synthetic key or text chunk sent to the focused game window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectedKey {
    Text(String),
    Backspace,
    Enter,
    Tab,
    Escape,
}

/// X11 keysym constants for special keys.
pub const KEYSYM_BACKSPACE: u32 = 0xFF08;
pub const KEYSYM_TAB: u32 = 0xFF09;
pub const KEYSYM_RETURN: u32 = 0xFF0D;
pub const KEYSYM_ESCAPE: u32 = 0xFF1B;
pub const KEYSYM_SHIFT_L: u32 = 0xFFE1;

/// Map a Unicode character to its standard X11 keysym (Latin-1 maps 1:1 to
/// codepoint; higher Unicode maps to `0x0100_0000 | codepoint`).
pub fn char_to_keysym(ch: char) -> Option<u32> {
    let cp = ch as u32;
    if ch == '\n' || ch == '\r' {
        return Some(KEYSYM_RETURN);
    }
    if ch == '\t' {
        return Some(KEYSYM_TAB);
    }
    if ch == '\x08' {
        return Some(KEYSYM_BACKSPACE);
    }
    if ch == '\x1b' {
        return Some(KEYSYM_ESCAPE);
    }
    if (0x20..=0x7E).contains(&cp) || (0xA0..=0xFF).contains(&cp) {
        Some(cp)
    } else if cp >= 0x100 {
        Some(0x0100_0000 | cp)
    } else {
        None
    }
}

/// Pure check for whether the current session can safely render a non-activating
/// Live Overlay OSK with controller isolation (`EVIOCGRAB` + LayerShell/X11).
///
/// Gamescope, Windows, and macOS default to Compose & Send so gamepad presses
/// never leak into the game underneath.
pub fn supports_live_game_osk_with(
    is_linux: bool,
    in_gamescope: bool,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    desktop: Option<&str>,
) -> bool {
    if !is_linux || in_gamescope {
        return false;
    }
    let has_wayland = wayland_display.is_some_and(|v| !v.trim().is_empty());
    let has_x11 = x11_display.is_some_and(|v| !v.trim().is_empty());
    if has_wayland {
        // wlr-layer-shell is supported on Sway, Hyprland, KWin Wayland, and other
        // wlroots compositors; GNOME Mutter lacks wlr-layer-shell.
        let is_gnome = desktop.is_some_and(|d| {
            d.split(':')
                .any(|part| part.trim().eq_ignore_ascii_case("gnome"))
        });
        return !is_gnome;
    }
    has_x11
}

impl Backend {
    /// Whether this host/session supports the floating Live Overlay in-game OSK
    /// with `EVIOCGRAB` controller isolation. When `false`, Irori uses Compose &
    /// Send automatically.
    pub fn supports_live_game_osk(&self) -> bool {
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let x11 = std::env::var("DISPLAY").ok();
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
        supports_live_game_osk_with(
            cfg!(target_os = "linux"),
            irori_core::platform::in_gamescope_session(),
            wayland.as_deref(),
            x11.as_deref(),
            desktop.as_deref(),
        )
    }

    /// Inject `key` into the currently focused game window.
    pub async fn inject_game_key(&self, key: InjectedKey) -> Result<()> {
        if self.isolated {
            return Ok(());
        }
        platform::inject(key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ascii_latin1_unicode_and_control_keysyms() {
        assert_eq!(char_to_keysym('a'), Some(0x61));
        assert_eq!(char_to_keysym('A'), Some(0x41));
        assert_eq!(char_to_keysym(' '), Some(0x20));
        assert_eq!(char_to_keysym('ç'), Some(0xE7));
        assert_eq!(char_to_keysym('€'), Some(0x0100_20AC));
        assert_eq!(char_to_keysym('\n'), Some(KEYSYM_RETURN));
        assert_eq!(char_to_keysym('\t'), Some(KEYSYM_TAB));
        assert_eq!(char_to_keysym('\x08'), Some(KEYSYM_BACKSPACE));
        assert_eq!(char_to_keysym('\x1b'), Some(KEYSYM_ESCAPE));
    }

    #[test]
    fn detects_live_game_osk_support_matrix() {
        // Sway / KDE Wayland / Hyprland on Linux support Live Overlay.
        assert!(supports_live_game_osk_with(
            true,
            false,
            Some("wayland-0"),
            Some(":0"),
            Some("Irori:sway")
        ));
        assert!(supports_live_game_osk_with(
            true,
            false,
            Some("wayland-0"),
            Some(":0"),
            Some("Irori:KDE")
        ));
        // Pure X11 supports Live Overlay.
        assert!(supports_live_game_osk_with(
            true,
            false,
            None,
            Some(":0"),
            Some("XFCE")
        ));
        // Gamescope and GNOME Wayland fall back to Compose & Send.
        assert!(!supports_live_game_osk_with(
            true,
            true,
            Some("wayland-0"),
            Some(":0"),
            Some("Irori:gamescope")
        ));
        assert!(!supports_live_game_osk_with(
            true,
            false,
            Some("wayland-0"),
            Some(":0"),
            Some("GNOME")
        ));
        // Non-Linux (Windows/macOS) defaults to Compose & Send.
        assert!(!supports_live_game_osk_with(false, false, None, None, None));
    }
}
