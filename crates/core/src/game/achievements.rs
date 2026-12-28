//! Achievement domain types shared across stores, caches, services, and UI.

use serde::{Deserialize, Serialize};

/// Category of an achievement (RetroAchievements progression, win condition, or missable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementKind {
    Progression,
    WinCondition,
    Missable,
}

/// Backend that produced an [`Achievement`] record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementSource {
    Steam,
    Gog,
    Epic,
    Xbox,
    RetroAchievements,
    Psn,
    LocalFile,
}

/// Aggregate counts for one game returned by a batch achievement endpoint
/// (such as RetroAchievements' `API_GetUserCompletionProgress`), used during
/// library scans to populate totals without fetching every game's full list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementSummary {
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub beaten: bool,
    pub mastered: bool,
}

/// An achievement of a game: GOG, Epic, Steam, or RetroAchievements for
/// the ROM library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Achievement {
    /// The source knows individual entries but cannot establish a denominator.
    /// Kept on every entry so sorting and filtering preserve the list contract.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial_catalogue: bool,
    pub id: String,
    pub key: String,
    /// False for a hidden achievement: its name and description stay
    /// covered until it is unlocked or the user asks to see them.
    pub visible: bool,
    pub name: String,
    pub description: String,
    pub image_unlocked: String,
    pub image_locked: String,
    /// Percentage of players that unlocked it.
    pub rarity: f32,
    pub rarity_label: String,
    /// RFC 3339 timestamp, if unlocked.
    pub unlocked_at: Option<String>,
    /// What it is worth: RetroAchievements points, Epic XP; 0 when the
    /// store gives achievements no value.
    pub points: u32,
    /// RFC 3339 timestamp of a hardcore unlock (RetroAchievements: played
    /// without save states or rewinding).
    pub hardcore_unlocked_at: Option<String>,
    /// How far towards it the player is, `0.0..=1.0`, for achievements the
    /// store tracks progress of; `None` otherwise.
    pub progress: Option<f32>,
    /// The set it belongs to, for games whose store groups achievements
    /// (Steam's Achievement Sets: the base game, each DLC); `None` for the
    /// rest, and in answers cached before sets were read.
    pub group: Option<AchievementGroup>,
    /// Category of the achievement (progression, win condition, or missable),
    /// when reported by the backend (RetroAchievements `type`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AchievementKind>,
    /// Rarity-weighted score (RetroAchievements TrueRatio / RetroPoints);
    /// 0 when unavailable.
    #[serde(default)]
    pub true_points: u32,
    /// Backend that produced this achievement record, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<AchievementSource>,
}

/// A named group of a game's achievements, such as the base game's or a
/// DLC's Achievement Set on Steam.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementGroup {
    /// The store's id of the group, unique within the game.
    pub id: String,
    /// Its name in the asked language; may be empty.
    pub name: String,
    /// The app name of the DLC the group's achievements need; `None` for
    /// the base game's group.
    pub dlc_app_id: Option<String>,
    /// Where the store shows it among the game's groups, lowest first.
    pub order: u32,
    /// Whether the player can earn it: false for a DLC's set they don't
    /// own. `None` when the store doesn't say (offline, local files, a
    /// signed-out Steam, every other store).
    pub achievable: Option<bool>,
    /// RFC 3339 timestamp of when the player completed it, when the store
    /// says so.
    pub completed_at: Option<String>,
}

/// One candidate RetroAchievements game returned when searching a console's
/// cached game index for manual linking.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementGameCandidate {
    pub id: u64,
    pub title: String,
    pub achievements: u64,
}

impl AchievementGroup {
    /// Whether the store said the player can't earn it (a DLC they don't
    /// own).
    pub fn unearnable(&self) -> bool {
        self.achievable == Some(false)
    }
}

impl Achievement {
    /// The local adapter sets the same coverage flag on every row of an answer.
    pub fn partial_list(list: &[Self]) -> bool {
        list.first().is_some_and(|a| a.partial_catalogue)
    }

    /// Whether the player has it, in any mode.
    pub fn is_unlocked(&self) -> bool {
        self.unlocked_at.is_some() || self.hardcore_unlocked_at.is_some()
    }

    /// Whether it is locked in a set the player can't earn
    /// ([`AchievementGroup::unearnable`]).
    pub fn is_unearnable(&self) -> bool {
        !self.is_unlocked()
            && self
                .group
                .as_ref()
                .is_some_and(AchievementGroup::unearnable)
    }

    /// When it was unlocked: the earlier of the two modes.
    pub fn unlock_time(&self) -> Option<&str> {
        match (&self.unlocked_at, &self.hardcore_unlocked_at) {
            (Some(a), Some(b)) => Some(
                if crate::util::parse_rfc3339(b) < crate::util::parse_rfc3339(a) {
                    b
                } else {
                    a
                },
            ),
            (a, b) => a.as_deref().or(b.as_deref()),
        }
    }
}
