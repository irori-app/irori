//! Game page presentation preferences (`AboutSize`).

use serde::{Deserialize, Serialize};

/// How tall the game page's About description is before clamping behind
/// "Read more" (`aboutSectionSize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AboutSize {
    Compact,
    Tall,
    Full,
    /// Last, so a size a newer Irori writes reads as this one.
    #[default]
    #[serde(other)]
    Default,
}

impl AboutSize {
    /// Maximum height in rem before clamping, or `None` when unclamped (`Full`).
    pub const fn clamp_rem(self) -> Option<f32> {
        match self {
            Self::Compact => Some(6.0),
            Self::Default => Some(10.0),
            Self::Tall => Some(16.0),
            Self::Full => None,
        }
    }
}
