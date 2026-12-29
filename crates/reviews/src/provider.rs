use super::*;
use serde::{Deserialize, Serialize};

pub trait Snapshot {
    fn rating(&self, game: &GameInfo) -> Option<u8>;
    fn scores(&self, game: &GameInfo) -> ReviewScores;
}

impl<T: Snapshot> Snapshot for Arc<T> {
    fn rating(&self, g: &GameInfo) -> Option<u8> {
        self.as_ref().rating(g)
    }
    fn scores(&self, g: &GameInfo) -> ReviewScores {
        self.as_ref().scores(g)
    }
}

/// Which review score source to sort and display when sorting by score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScoreProvider {
    Metacritic,
    OpenCritic,
    Igdb,
    /// Existing aggregated score (`GameInfo::rating`). Last so unknown values
    /// written by a newer Irori fall back cleanly.
    #[default]
    #[serde(other)]
    Default,
}

impl ScoreProvider {
    pub const ALL: [ScoreProvider; 4] = [
        ScoreProvider::Default,
        ScoreProvider::Metacritic,
        ScoreProvider::OpenCritic,
        ScoreProvider::Igdb,
    ];

    pub fn is_default(&self) -> bool {
        *self == ScoreProvider::Default
    }

    /// Score for `game` under this provider. Specific providers never fall
    /// back to `GameInfo::rating` or other providers; [`ScoreProvider::Default`]
    /// ("Any") falls back to known provider scores when `rating` is absent.
    pub fn score_of(self, game: &GameInfo) -> Option<u8> {
        match self {
            ScoreProvider::Default => game
                .rating
                .or(game.scores.metacritic)
                .or(game.scores.opencritic)
                .or(game.scores.igdb),
            ScoreProvider::Metacritic => game.scores.metacritic,
            ScoreProvider::OpenCritic => game.scores.opencritic,
            ScoreProvider::Igdb => game.scores.igdb,
        }
    }

    /// Score for `game` under this provider, reading enriched overlays from `library`.
    pub fn score_in(self, library: &impl Snapshot, game: &GameInfo) -> Option<u8> {
        match self {
            ScoreProvider::Default => library.rating(game),
            ScoreProvider::Metacritic => library.scores(game).metacritic,
            ScoreProvider::OpenCritic => library.scores(game).opencritic,
            ScoreProvider::Igdb => library.scores(game).igdb,
        }
    }

    /// Short badge prefix shown on grid cards and list rows for specific
    /// providers (`"MC"`, `"OC"`, `"IGDB"`).
    pub fn short_label(self) -> Option<&'static str> {
        match self {
            ScoreProvider::Default => None,
            ScoreProvider::Metacritic => Some("MC"),
            ScoreProvider::OpenCritic => Some("OC"),
            ScoreProvider::Igdb => Some("IGDB"),
        }
    }

    /// Untranslated provider brand name (or `"Any"` for [`Self::Default`]).
    pub fn brand_name(self) -> &'static str {
        match self {
            ScoreProvider::Default => "Any",
            ScoreProvider::Metacritic => "Metacritic",
            ScoreProvider::OpenCritic => "OpenCritic",
            ScoreProvider::Igdb => "IGDB",
        }
    }
}
