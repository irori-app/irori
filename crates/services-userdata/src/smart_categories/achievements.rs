//! Achievement status predicates and RetroAchievements system support checks
//! used by smart category evaluation and library filters.

use serde::{Deserialize, Serialize};

use irori_file_achievements::index::GameAchievements;

/// Achievement completion status of a game for library filtering and smart categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AchievementStatus {
    /// Has achievements, none unlocked yet.
    NotStarted,
    /// At least one achievement unlocked, not yet 100%.
    InProgress,
    /// All achievements unlocked (100%).
    Perfect,
    /// All achievements unlocked in hardcore mode (RetroAchievements mastery).
    Mastered,
}

impl AchievementStatus {
    pub const ALL: [AchievementStatus; 4] = [
        AchievementStatus::NotStarted,
        AchievementStatus::InProgress,
        AchievementStatus::Perfect,
        AchievementStatus::Mastered,
    ];

    /// Whether `ga` satisfies this achievement status filter.
    pub fn matches(self, ga: &GameAchievements) -> bool {
        if ga.total == 0 {
            return false;
        }
        match self {
            AchievementStatus::NotStarted => ga.unlocked == 0,
            AchievementStatus::InProgress => ga.unlocked > 0 && !ga.is_perfect(),
            AchievementStatus::Perfect => ga.is_perfect(),
            AchievementStatus::Mastered => ga.is_mastered(),
        }
    }
}

/// Whether an emulated system ID (`assets/engines/systems.json`) is supported
/// by RetroAchievements.
pub(crate) fn is_retroachievements_supported_system(system: &str) -> bool {
    matches!(
        system,
        "genesis"
            | "n64"
            | "snes"
            | "gb"
            | "gba"
            | "gbc"
            | "nes"
            | "pce"
            | "segacd"
            | "32x"
            | "sms"
            | "psx"
            | "lynx"
            | "ngp"
            | "gamegear"
            | "gamecube"
            | "jaguar"
            | "nds"
            | "ps2"
            | "odyssey2"
            | "pokemini"
            | "atari2600"
            | "arcade"
            | "virtualboy"
            | "msx"
            | "c64"
            | "sg1000"
            | "amstradcpc"
            | "saturn"
            | "dreamcast"
            | "psp"
            | "3do"
            | "coleco"
            | "intellivision"
            | "vectrex"
            | "atari5200"
            | "atari7800"
            | "wonderswan"
            | "neogeocd"
            | "zxspectrum"
            | "3ds"
            | "dsi"
    )
}
