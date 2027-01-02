//! Compact per-game metadata overlay kept beside [`LibrarySnapshot`] so
//! `Backend::rebuild_library_inner` can attach Steam tags, GamesDB facts,
//! store-page facts, and game-mode overrides without deep-cloning store-owned
//! `Arc<GameInfo>` records.

use std::sync::Arc;

use irori_core::{AgeRating, ControllerSupport, GameId, GameInfo, GameMode, ReviewScores};
pub use irori_service_types::library_types::{
    EnrichmentBucket, EnrichmentMap, GameEnrichment, ScoreProvider, enrichment_for,
    insert_enrichment,
};
use irori_service_types::ports::LibraryScorePort;

use super::LibrarySnapshot;

impl LibraryScorePort for LibrarySnapshot {
    fn rating_for(&self, game: &GameInfo) -> Option<u8> {
        self.rating(game)
    }

    fn scores_for(&self, game: &GameInfo) -> ReviewScores {
        self.scores(game)
    }

    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        self.release_date(game)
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

    /// Whether `game` is a classic Windows DirectDraw game (1990-2003) on the
    /// `cnc-ddraw` compatibility list, using enriched release dates.
    pub fn is_cnc_ddraw_supported(&self, game: &GameInfo) -> bool {
        let year = self
            .release_date(game)
            .and_then(|d| d.trim().get(..4)?.parse::<i32>().ok());
        irori_core_io::cnc_ddraw_compat::is_supported_game(game, year)
    }

    /// Whether `entry` or any of its grouped multi-store copies supports
    /// `cnc-ddraw`.
    pub fn entry_supports_cnc_ddraw(&self, entry: &GameInfo) -> bool {
        let copies = self.copies_of(&entry.id());
        if copies.is_empty() {
            return self.is_cnc_ddraw_supported(entry);
        }
        copies
            .iter()
            .filter_map(|id| self.get(id))
            .any(|copy| self.is_cnc_ddraw_supported(copy))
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
pub fn share_grouped_copy_scores(grouped: &crate::copies::Grouped, enrichment: &mut EnrichmentMap) {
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
