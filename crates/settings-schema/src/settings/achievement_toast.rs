//! Achievement unlock toast preferences (`iroriAchievementToast`).

use serde::{Deserialize, Serialize};

/// Layout density of the in-game achievement unlock toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementToastMode {
    /// Full card with header, title, description, rarity stat, and progress bar.
    #[default]
    Detailed,
    /// Compact card with header, title, and progress bar.
    Compact,
}

/// Screen anchor for the in-game achievement unlock toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementToastPlace {
    #[default]
    BottomRight,
    BottomCenter,
    BottomLeft,
    TopRight,
    TopCenter,
    TopLeft,
}

impl AchievementToastPlace {
    pub const ALL: [Self; 6] = [
        Self::TopLeft,
        Self::TopCenter,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomCenter,
        Self::BottomRight,
    ];

    pub const fn is_top(self) -> bool {
        matches!(self, Self::TopRight | Self::TopCenter | Self::TopLeft)
    }

    pub const fn is_left(self) -> bool {
        matches!(self, Self::BottomLeft | Self::TopLeft)
    }

    pub const fn is_centered(self) -> bool {
        matches!(self, Self::BottomCenter | Self::TopCenter)
    }
}

/// Audio cue played when an achievement unlocks over a running game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementToastSound {
    /// Use the active sound pack's achievement cue when present, otherwise Irori's chime.
    #[default]
    PackOrChime,
    /// Always use Irori's synthesized achievement chime.
    Chime,
    /// Silent unlock toasts.
    Off,
}

/// How unlocks show while a game runs (`iroriAchievementToast`), with
/// `iroriAchievementNotices` on: a card in a corner above the game, with
/// the achievement's name and the details chosen here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AchievementToastPrefs {
    /// Show the card above the game. Off, or where nothing can show above
    /// it, unlocks are announced as a notice (on the desktop while Irori is
    /// in the background).
    pub over_game: bool,
    /// Layout density (`detailed` or `compact`).
    pub mode: AchievementToastMode,
    /// Corner or edge where the in-game achievement card appears.
    pub place: AchievementToastPlace,
    /// Audio cue played when an unlock card appears.
    pub sound: AchievementToastSound,
    /// Show Irori's card even when the store or emulator already displays its
    /// own native unlock overlay (official Steam client, Windows Xbox Game Bar,
    /// RPCS3/shadPS4, enabled EOS overlay, or unsuppressed RetroAchievements OSD).
    pub over_native_overlays: bool,
    /// The game's title.
    pub show_game: bool,
    pub show_description: bool,
    /// The share of players who have it.
    pub show_rarity: bool,
    /// How many of the game's achievements are unlocked now.
    pub show_progress: bool,
    /// What it is worth, for stores whose achievements have points or XP.
    pub show_points: bool,
    /// Steam Achievement Set (base game or DLC) badge when present.
    pub show_group: bool,
    /// RetroAchievements type (Progression, Win condition, Missable) and Hardcore badge.
    pub show_kind: bool,
}

impl Default for AchievementToastPrefs {
    fn default() -> Self {
        Self {
            over_game: true,
            mode: AchievementToastMode::Detailed,
            place: AchievementToastPlace::BottomRight,
            sound: AchievementToastSound::PackOrChime,
            over_native_overlays: false,
            show_game: false,
            show_description: true,
            show_rarity: true,
            show_progress: true,
            show_points: false,
            show_group: false,
            show_kind: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_achievement_toast_json_deserializes_with_safe_defaults() {
        let legacy = r#"{"overGame":true,"showGame":true,"showDescription":false,"showRarity":true,"showProgress":false,"showPoints":true}"#;
        let prefs: AchievementToastPrefs = serde_json::from_str(legacy).unwrap();
        assert!(prefs.over_game);
        assert_eq!(prefs.mode, AchievementToastMode::Detailed);
        assert_eq!(prefs.place, AchievementToastPlace::BottomRight);
        assert_eq!(prefs.sound, AchievementToastSound::PackOrChime);
        assert!(!prefs.over_native_overlays);
        assert!(prefs.show_game);
        assert!(!prefs.show_description);
        assert!(prefs.show_rarity);
        assert!(!prefs.show_progress);
        assert!(prefs.show_points);
        assert!(!prefs.show_group);
        assert!(!prefs.show_kind);

        let defaults = AchievementToastPrefs::default();
        assert!(!defaults.show_points);
        assert!(!defaults.show_group);
        assert!(!defaults.show_kind);
    }
}
