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
    pub(crate) fn is_empty(&self) -> bool {
        self.store_tags.is_none()
            && self.release_date.is_none()
            && self.rating.is_none()
            && self.scores.is_none()
            && self.age_ratings.is_none()
            && self.game_modes.is_none()
            && self.controller_support.is_none()
    }

    /// Apply this overlay onto a cloned [`GameInfo`].
    fn apply_to(&self, game: &mut GameInfo) {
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
    /// Look up this snapshot's enrichment overlay for `game` without allocating a [`GameId`].
    fn enrichment_of(&self, game: &GameInfo) -> Option<&GameEnrichment> {
        enrichment_for(&self.enrichment, game.runner_ref(), &game.app_name)
    }

    /// Store user tags for `game`, preferring this snapshot's interned overlay.
    pub fn store_tags<'a>(&'a self, game: &'a GameInfo) -> &'a [Arc<str>] {
        self.enrichment_of(game)
            .and_then(|e| e.store_tags.as_deref())
            .unwrap_or(&game.store_tags)
    }

    /// Release date for `game` (`YYYY-MM-DD` or RFC 3339), including enriched facts.
    pub fn release_date<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        self.enrichment_of(game)
            .and_then(|e| e.release_date.as_deref())
            .or(game.release_date.as_deref())
    }

    /// Aggregated review score (0-100) for `game`, including enriched facts
    /// and falling back to any cached provider score when no aggregated rating
    /// is recorded.
    pub fn rating(&self, game: &GameInfo) -> Option<u8> {
        let overlay = self.enrichment_of(game);
        let scores = overlay.and_then(|e| e.scores).unwrap_or(game.scores);
        overlay
            .and_then(|e| e.rating)
            .or(game.rating)
            .or(scores.metacritic)
            .or(scores.opencritic)
            .or(scores.igdb)
    }

    /// Provider-specific critic review scores for `game`, including enriched facts.
    pub fn scores(&self, game: &GameInfo) -> ReviewScores {
        self.enrichment_of(game)
            .and_then(|e| e.scores)
            .unwrap_or(game.scores)
    }

    /// Age ratings for `game`, including enriched store-page ratings.
    pub fn age_ratings<'a>(&'a self, game: &'a GameInfo) -> &'a [AgeRating] {
        self.enrichment_of(game)
            .and_then(|e| e.age_ratings.as_deref())
            .unwrap_or(&game.age_ratings)
    }

    /// Normalized game modes for `game`, including enriched facts and user overrides.
    pub fn game_modes<'a>(&'a self, game: &'a GameInfo) -> &'a [GameMode] {
        self.enrichment_of(game)
            .and_then(|e| e.game_modes.as_deref())
            .unwrap_or(&game.game_modes)
    }

    /// Controller support level for `game`, including enriched store/wiki facts.
    pub fn controller_support(&self, game: &GameInfo) -> Option<ControllerSupport> {
        self.enrichment_of(game)
            .and_then(|e| e.controller_support)
            .or(game.controller_support)
    }

    /// Return a single materialized `Arc<GameInfo>` with this snapshot's
    /// enrichment overlay applied, or reuse `game` directly when it has no
    /// overlay. Intended for single-game views (`GamePage`, `BigPicture`
    /// detail, `Shuffle` winner, `Backend::game`).
    pub fn materialize(&self, game: &Arc<GameInfo>) -> Arc<GameInfo> {
        let Some(overlay) = self.enrichment_of(game) else {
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

/// Runner-partitioned enrichment overlay map (`app_name: &str` lookups without allocating `GameId`).
pub(crate) type EnrichmentBucket = (
    irori_core::Runner,
    std::collections::HashMap<Arc<str>, GameEnrichment>,
);
pub(crate) type EnrichmentMap = Vec<EnrichmentBucket>;

pub(crate) fn enrichment_for<'a>(
    map: &'a [EnrichmentBucket],
    runner: &irori_core::Runner,
    app_name: &str,
) -> Option<&'a GameEnrichment> {
    if map.is_empty() {
        return None;
    }
    map.iter()
        .find(|(r, _)| r == runner)
        .and_then(|(_, m)| m.get(app_name))
}

pub(super) fn insert_enrichment(
    map: &mut EnrichmentMap,
    runner: &irori_core::Runner,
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

fn with_enrichment_mut(map: &mut EnrichmentMap, id: &GameId, f: impl FnOnce(&mut GameEnrichment)) {
    if let Some((_, m)) = map.iter_mut().find(|(r, _)| *r == id.runner) {
        f(m.entry(Arc::clone(&id.app_name)).or_default());
        return;
    }
    let mut overlay = GameEnrichment::default();
    f(&mut overlay);
    map.push((
        id.runner.clone(),
        std::collections::HashMap::from([(Arc::clone(&id.app_name), overlay)]),
    ));
}

/// Share review ratings and provider scores across grouped copies so a primary
/// entry (e.g. Steam) inherits scores learned on another store copy (e.g. Epic
/// GamesDB or GOG).
pub(super) fn share_grouped_copy_scores(
    grouped: &crate::copies::Grouped,
    enrichment: &mut EnrichmentMap,
) {
    if grouped.groups.is_empty() {
        return;
    }
    let by_id: std::collections::HashMap<GameId, &Arc<GameInfo>> = grouped
        .entries
        .iter()
        .chain(&grouped.others)
        .map(|g| (g.id(), g))
        .collect();
    for copies in &grouped.groups {
        let Some(primary_id) = copies.first() else {
            continue;
        };
        let Some(primary_game) = by_id.get(primary_id) else {
            continue;
        };
        let primary_overlay = enrichment_for(enrichment, &primary_id.runner, &primary_id.app_name);
        let mut rating = primary_overlay
            .and_then(|e| e.rating)
            .or(primary_game.rating);
        let mut scores = primary_overlay
            .and_then(|e| e.scores)
            .unwrap_or(primary_game.scores);
        let orig_rating = rating;
        let orig_scores = scores;
        for other_id in copies.iter().skip(1) {
            let Some(other_game) = by_id.get(other_id) else {
                continue;
            };
            let other_overlay = enrichment_for(enrichment, &other_id.runner, &other_id.app_name);
            if rating.is_none() {
                rating = other_overlay.and_then(|e| e.rating).or(other_game.rating);
            }
            let other_scores = other_overlay
                .and_then(|e| e.scores)
                .unwrap_or(other_game.scores);
            scores.fill_missing(other_scores);
        }
        if rating != orig_rating || scores != orig_scores {
            with_enrichment_mut(enrichment, primary_id, |entry| {
                if rating != orig_rating {
                    entry.rating = rating;
                }
                if scores != orig_scores {
                    entry.scores = Some(scores);
                }
            });
        }
    }
}
