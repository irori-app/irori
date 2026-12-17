//! What the in-game overlay can do on each system, in one table so the
//! panel, the settings and the docs say the same thing.
//!
//! - **Holding the controller** needs Linux evdev (`EVIOCGRAB`); Windows and
//!   macOS have no non-disruptive exclusive grab.
//! - **A game's own volume** works on Linux (PulseAudio/PipeWire) and Windows
//!   (Core Audio); macOS only changes system volume.
//! - **A keyboard shortcut** uses `RegisterHotKey` on Windows and
//!   `RegisterEventHotKey` on macOS without extra permissions.
//! - **Back + Start** stands in for Guide on Windows via XInput (`gamepad::xinput`).

/// A system Irori runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl Os {
    /// The system this build runs on.
    pub const fn current() -> Os {
        if cfg!(target_os = "linux") {
            Os::Linux
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        }
    }
}

/// The keyboard shortcut that opens and closes the overlay while a game
/// Irori started runs: Ctrl+Shift+O (Control+Shift+O on a Mac).
pub const SHORTCUT_KEY: char = 'O';

/// What the overlay does on one system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Support {
    pub available: bool,
    pub holds_controllers: bool,
    pub game_volume: bool,
    pub shortcut: bool,
    pub back_start: bool,
}

impl Support {
    const fn row(
        available: bool,
        holds_controllers: bool,
        game_volume: bool,
        shortcut: bool,
        back_start: bool,
    ) -> Self {
        Self {
            available,
            holds_controllers,
            game_volume,
            shortcut,
            back_start,
        }
    }

    /// The table.
    pub const fn of(os: Os) -> Support {
        match os {
            Os::Linux => Self::row(true, true, true, false, false),
            Os::Windows => Self::row(true, false, true, true, true),
            Os::MacOs => Self::row(true, false, false, true, false),
            Os::Other => Self::row(false, false, false, false, false),
        }
    }

    /// This system's row.
    pub const fn current() -> Support {
        Support::of(Os::current())
    }
}

/// The shortcut as this system writes it.
pub fn shortcut_label(os: Os) -> String {
    match os {
        Os::MacOs => format!("⌃⇧{SHORTCUT_KEY}"),
        _ => format!("Ctrl+Shift+{SHORTCUT_KEY}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_each_system_offers() {
        let linux = Support::of(Os::Linux);
        let windows = Support::of(Os::Windows);
        let mac = Support::of(Os::MacOs);
        assert!(linux.available && windows.available && mac.available);
        assert!(!Support::of(Os::Other).available);
        // Only evdev can hold a controller from the game.
        assert!(linux.holds_controllers);
        assert!(!windows.holds_controllers && !mac.holds_controllers);
        // macOS has no per-program volume, and the services agree.
        assert!(linux.game_volume && windows.game_volume && !mac.game_volume);
        assert_eq!(
            Support::current().game_volume,
            irori_services::audio::PER_GAME
        );
        // A desktop-wide shortcut where one needs no extra permission.
        assert!(!linux.shortcut && windows.shortcut && mac.shortcut);
        assert_eq!(shortcut_label(Os::Windows), "Ctrl+Shift+O");
        assert_eq!(shortcut_label(Os::MacOs), "⌃⇧O");
        // XInput hides Guide on Windows, so Back + Start stands in there.
        assert!(windows.back_start && !linux.back_start && !mac.back_start);
    }
}
