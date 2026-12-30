//! Supporting preference types re-exported by [`super::ui`].

use serde::{Deserialize, Serialize};

/// When optional animated game artwork (`GIF` / `WebP`) plays
/// (`iroriUi.animatedArtwork`).
///
/// Defaults to [`Self::Off`] so idle RAM and CPU stay untouched unless the user
/// opts in. Unknown values written by newer Irori builds fall back to
/// [`Self::Off`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimatedArtworkMode {
    /// Animate on hovered, focused, or selected tiles and active game pages.
    #[serde(alias = "hover_or_focus")]
    HoverOrSelection,
    /// Animate all visible animated artwork (bounded by the concurrent slot pool).
    Always,
    /// Never animate game artwork; always show static thumbnails.
    #[default]
    #[serde(other)]
    Off,
}

impl AnimatedArtworkMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::HoverOrSelection, Self::Always];

    /// Whether a surface with `active` (hovered, focused, selected, or hero)
    /// should animate under this mode.
    pub const fn animates(self, active: bool) -> bool {
        match self {
            Self::Off => false,
            Self::HoverOrSelection => active,
            Self::Always => true,
        }
    }
}
