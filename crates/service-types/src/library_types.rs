//! Pure library sorting, filtering, review score provider, and metadata
//! enrichment DTOs shared between backend services and headless UI models.

use std::sync::Arc;

use irori_core::{AgeRating, ControllerSupport, GameInfo, GameMode, ReviewScores, Runner};
use serde::{Deserialize, Serialize};

use crate::ports::LibraryScorePort;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoreFilter {
    #[default]
    All,
    Store(Runner),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibrarySort {
    #[default]
    Title,
    LastPlayed,
    Playtime,
    InstallSize,
    /// Installed games first, then by title.
    InstalledFirst,
    /// Newest release first.
    ReleaseDate,
    /// Most recently added to the account first.
    DateAdded,
    /// Highest review score first.
    Score,
    /// Most sessions first.
    TimesPlayed,
    /// The user's highest-rated first.
    Rating,
    /// Latest activity first: the store's own time, else the newer of last
    /// played and the store's date added.
    RecentActivity,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 11] = [
        LibrarySort::Title,
        LibrarySort::RecentActivity,
        LibrarySort::LastPlayed,
        LibrarySort::Playtime,
        LibrarySort::TimesPlayed,
        LibrarySort::Rating,
        LibrarySort::DateAdded,
        LibrarySort::ReleaseDate,
        LibrarySort::Score,
        LibrarySort::InstallSize,
        LibrarySort::InstalledFirst,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LibrarySort::Title => "Title",
            LibrarySort::LastPlayed => "Last played",
            LibrarySort::Playtime => "Playtime",
            LibrarySort::InstallSize => "Size on disk",
            LibrarySort::InstalledFirst => "Installed first",
            LibrarySort::ReleaseDate => "Release date",
            LibrarySort::DateAdded => "Date added",
            LibrarySort::Score => "Score",
            LibrarySort::TimesPlayed => "Times played",
            LibrarySort::Rating => "Your rating",
            LibrarySort::RecentActivity => "Recent activity",
        }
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

    /// Score for `game` under this provider, reading enriched overlays from any
    /// [`LibraryScorePort`] implementation (including `LibrarySnapshot` and
    /// headless test doubles).
    pub fn score_in(self, library: &impl LibraryScorePort, game: &GameInfo) -> Option<u8> {
        match self {
            ScoreProvider::Default => library.rating_for(game),
            ScoreProvider::Metacritic => library.scores_for(game).metacritic,
            ScoreProvider::OpenCritic => library.scores_for(game).opencritic,
            ScoreProvider::Igdb => library.scores_for(game).igdb,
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

/// Enriched metadata layered over a store-owned [`GameInfo`] without cloning it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameEnrichment {
    pub store_tags: Option<Arc<[Arc<str>]>>,
    pub release_date: Option<Arc<str>>,
    pub rating: Option<u8>,
    pub scores: Option<ReviewScores>,
    pub age_ratings: Option<Arc<[AgeRating]>>,
    pub game_modes: Option<Arc<[GameMode]>>,
    pub controller_support: Option<ControllerSupport>,
}

impl GameEnrichment {
    /// Whether no overlay field is populated.
    pub fn is_empty(&self) -> bool {
        self.store_tags.is_none()
            && self.release_date.is_none()
            && self.rating.is_none()
            && self.scores.is_none()
            && self.age_ratings.is_none()
            && self.game_modes.is_none()
            && self.controller_support.is_none()
    }

    /// Apply this overlay onto a cloned [`GameInfo`].
    pub fn apply_to(&self, game: &mut GameInfo) {
        if let Some(tags) = &self.store_tags {
            game.store_tags = tags.to_vec();
        }
        if let Some(date) = &self.release_date {
            game.release_date = Some(date.to_string());
        }
        if let Some(rating) = self.rating {
            game.rating = Some(rating);
        }
        if let Some(scores) = self.scores {
            game.scores = scores;
        }
        if let Some(ratings) = &self.age_ratings {
            game.age_ratings = ratings.to_vec();
        }
        if let Some(modes) = &self.game_modes {
            game.game_modes = modes.to_vec();
        }
        if let Some(support) = self.controller_support {
            game.controller_support = Some(support);
        }
    }
}

/// Runner-partitioned enrichment overlay map (`app_name: &str` lookups without allocating `GameId`).
pub type EnrichmentBucket = (Runner, std::collections::HashMap<Arc<str>, GameEnrichment>);
pub type EnrichmentMap = Vec<EnrichmentBucket>;

pub fn enrichment_for<'a>(
    map: &'a [EnrichmentBucket],
    runner: &Runner,
    app_name: &str,
) -> Option<&'a GameEnrichment> {
    if map.is_empty() {
        return None;
    }
    map.iter()
        .find(|(r, _)| r == runner)
        .and_then(|(_, m)| m.get(app_name))
}

pub fn insert_enrichment(
    map: &mut EnrichmentMap,
    runner: &Runner,
    app_name: &str,
    overlay: GameEnrichment,
) {
    if let Some((_, m)) = map.iter_mut().find(|(r, _)| r == runner) {
        m.insert(Arc::from(app_name), overlay);
    } else {
        map.push((
            runner.clone(),
            std::collections::HashMap::from([(Arc::from(app_name), overlay)]),
        ));
    }
}

/// Latest activity timestamp (Unix seconds): the newer of store activity and
/// `last_played`, or the newer of `last_played` and `added` when no store
/// activity is present.
pub fn recent_activity(
    store_activity: Option<&str>,
    last_played: Option<&str>,
    added: Option<&str>,
) -> Option<i64> {
    let played = last_played.and_then(parse_date_time);
    match store_activity.and_then(parse_date_time) {
        Some(at) => Some(at).max(played),
        None => played.max(added.and_then(parse_date_time)),
    }
}

/// Unix time of an RFC 3339 time or a bare `YYYY-MM-DD` (that day's
/// midnight UTC).
pub fn parse_date_time(s: &str) -> Option<i64> {
    irori_core::util::parse_date_time(s)
}
