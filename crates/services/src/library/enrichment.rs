//! Compact per-game metadata overlay kept beside [`LibrarySnapshot`] so
//! `Backend::rebuild_library_inner` can attach Steam tags, GamesDB facts,
//! store-page facts, and game-mode overrides without deep-cloning store-owned
//! `Arc<GameInfo>` records.

use std::sync::Arc;

use irori_core::{AgeRating, ControllerSupport, GameId, GameInfo, GameMode, ReviewScores};
use serde::{Deserialize, Serialize};

use super::LibrarySnapshot;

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
    /// back to `GameInfo::rating` or other providers.
    pub fn score_of(self, game: &GameInfo) -> Option<u8> {
        match self {
            ScoreProvider::Default => game.rating,
            ScoreProvider::Metacritic => game.scores.metacritic,
            ScoreProvider::OpenCritic => game.scores.opencritic,
            ScoreProvider::Igdb => game.scores.igdb,
        }
    }

    /// Score for `game` under this provider, reading enriched overlays from `library`.
    pub fn score_in(self, library: &LibrarySnapshot, game: &GameInfo) -> Option<u8> {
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

impl LibrarySnapshot {
    /// Store user tags for `game`, preferring this snapshot's interned overlay.
    pub fn store_tags<'a>(&'a self, game: &'a GameInfo) -> &'a [Arc<str>] {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.store_tags.as_deref())
            .unwrap_or(&game.store_tags)
    }

    /// Release date for `game` (`YYYY-MM-DD` or RFC 3339), including enriched facts.
    pub fn release_date<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.release_date.as_deref())
            .or(game.release_date.as_deref())
    }

    /// Aggregated review score (0-100) for `game`, including enriched facts.
    pub fn rating(&self, game: &GameInfo) -> Option<u8> {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.rating)
            .or(game.rating)
    }

    /// Provider-specific critic review scores for `game`, including enriched facts.
    pub fn scores(&self, game: &GameInfo) -> ReviewScores {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.scores)
            .unwrap_or(game.scores)
    }

    /// Age ratings for `game`, including enriched store-page ratings.
    pub fn age_ratings<'a>(&'a self, game: &'a GameInfo) -> &'a [AgeRating] {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.age_ratings.as_deref())
            .unwrap_or(&game.age_ratings)
    }

    /// Normalized game modes for `game`, including enriched facts and user overrides.
    pub fn game_modes<'a>(&'a self, game: &'a GameInfo) -> &'a [GameMode] {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.game_modes.as_deref())
            .unwrap_or(&game.game_modes)
    }

    /// Controller support level for `game`, including enriched store/wiki facts.
    pub fn controller_support(&self, game: &GameInfo) -> Option<ControllerSupport> {
        self.enrichment
            .get(&game.id())
            .and_then(|e| e.controller_support)
            .or(game.controller_support)
    }

    /// Return a single materialized `Arc<GameInfo>` with this snapshot's
    /// enrichment overlay applied, or reuse `game` directly when it has no
    /// overlay. Intended for single-game views (`GamePage`, `BigPicture`
    /// detail, `Shuffle` winner, `Backend::game`).
    pub fn materialize(&self, game: &Arc<GameInfo>) -> Arc<GameInfo> {
        let Some(overlay) = self.enrichment.get(&game.id()) else {
            return Arc::clone(game);
        };
        let mut cloned = (**game).clone();
        overlay.apply_to(&mut cloned);
        Arc::new(cloned)
    }

    /// Look up `id` and materialize its enrichment overlay on demand.
    pub fn enriched(&self, id: &GameId) -> Option<Arc<GameInfo>> {
        self.get(id).map(|g| self.materialize(g))
    }
}
