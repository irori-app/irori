//! Shared TV resolution / refresh-rate mode types and pure choice helpers used
//! by both the in-game overlay drawer (`irori-bp-overlay`) and the Big Picture
//! Display sheet (`irori-bp-tuning`).

use irori_services::displays::{Display, DisplayMode};

/// Countdown duration before an unconfirmed display mode automatically reverts.
pub const MODE_REVERT_SECONDS: u8 = 15;

/// Active mode list for a chosen monitor inside `Overlay::DisplaySheet`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayModePickerState {
    pub connector: String,
    pub display_label: String,
    pub current: Option<DisplayMode>,
    pub modes: Vec<DisplayMode>,
    pub ix: usize,
}

/// Active 15-second revert confirmation prompt after applying a display mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayModeConfirm {
    pub connector: String,
    pub display_label: String,
    pub previous: DisplayMode,
    pub applied: DisplayMode,
    pub remaining_secs: u8,
    /// `false` = `Revert` focused (safe default), `true` = `Keep changes`.
    pub focused_keep: bool,
    pub generation: u64,
}

impl DisplayModeConfirm {
    pub fn new(
        connector: String,
        display_label: String,
        previous: DisplayMode,
        applied: DisplayMode,
        generation: u64,
    ) -> Self {
        Self {
            connector,
            display_label,
            previous,
            applied,
            remaining_secs: MODE_REVERT_SECONDS,
            focused_keep: false,
            generation,
        }
    }

    /// Advance the 1-second timer; returns `true` when it expires and must
    /// automatically revert to [`Self::previous`].
    pub fn tick(&mut self) -> bool {
        self.remaining_secs = self.remaining_secs.saturating_sub(1);
        self.remaining_secs == 0
    }
}

/// Collect unique hardware display modes suitable for the TV mode picker
/// (largest resolution and highest refresh rate first).
pub fn display_mode_choices(display: &Display) -> Vec<DisplayMode> {
    let mut out = Vec::new();
    for &mode in &display.modes {
        if mode.width > 0 && mode.height > 0 && !out.contains(&mode) {
            out.push(mode);
        }
    }
    if let Some(cur) = display.current
        && cur.width > 0
        && cur.height > 0
        && !out.contains(&cur)
    {
        out.insert(0, cur);
    }
    out
}
