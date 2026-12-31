//! Backend-agnostic port traits enabling headless UI models and tests to
//! depend on `irori-service-types` instead of the concrete `irori-services`
//! runtime facade.

use irori_core::{GameInfo, ReviewScores};

use crate::library_types::{EnrichmentBucket, enrichment_for};
use crate::play_status::{EffectiveStatus, PlayStatus};

/// Read-only review score and release-date source backed either by a full
/// `LibrarySnapshot` or by an in-memory enrichment map in headless UI models
/// and tests.
pub trait LibraryScorePort {
    /// Aggregated review score (0-100) for `game`, falling back to provider scores.
    fn rating_for(&self, game: &GameInfo) -> Option<u8>;
    /// Provider-specific critic review scores for `game`.
    fn scores_for(&self, game: &GameInfo) -> ReviewScores;
    /// Release date (`YYYY-MM-DD` or RFC 3339) for `game`, including enriched facts.
    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        game.release_date.as_deref()
    }
}

impl<T: LibraryScorePort + ?Sized> LibraryScorePort for &T {
    fn rating_for(&self, game: &GameInfo) -> Option<u8> {
        (**self).rating_for(game)
    }

    fn scores_for(&self, game: &GameInfo) -> ReviewScores {
        (**self).scores_for(game)
    }

    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        (**self).release_date_for(game)
    }
}

impl<T: LibraryScorePort + ?Sized> LibraryScorePort for std::sync::Arc<T> {
    fn rating_for(&self, game: &GameInfo) -> Option<u8> {
        (**self).rating_for(game)
    }

    fn scores_for(&self, game: &GameInfo) -> ReviewScores {
        (**self).scores_for(game)
    }

    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        (**self).release_date_for(game)
    }
}

impl LibraryScorePort for [EnrichmentBucket] {
    fn rating_for(&self, game: &GameInfo) -> Option<u8> {
        let overlay = enrichment_for(self, game.runner_ref(), &game.app_name);
        let scores = overlay.and_then(|e| e.scores).unwrap_or(game.scores);
        overlay
            .and_then(|e| e.rating)
            .or(game.rating)
            .or(scores.metacritic)
            .or(scores.opencritic)
            .or(scores.igdb)
    }

    fn scores_for(&self, game: &GameInfo) -> ReviewScores {
        enrichment_for(self, game.runner_ref(), &game.app_name)
            .and_then(|e| e.scores)
            .unwrap_or(game.scores)
    }

    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        enrichment_for(self, game.runner_ref(), &game.app_name)
            .and_then(|e| e.release_date.as_deref())
            .or(game.release_date.as_deref())
    }
}

impl LibraryScorePort for Vec<EnrichmentBucket> {
    fn rating_for(&self, game: &GameInfo) -> Option<u8> {
        self.as_slice().rating_for(game)
    }

    fn scores_for(&self, game: &GameInfo) -> ReviewScores {
        self.as_slice().scores_for(game)
    }

    fn release_date_for<'a>(&'a self, game: &'a GameInfo) -> Option<&'a str> {
        self.as_slice().release_date_for(game)
    }
}

/// Read-only play-status lookup port for headless UI models (filters, badges,
/// stats) decoupled from `UserDataService` and `Backend`.
pub trait PlayStatusPort {
    /// Explicit user play status for `game_key` (`GameId::key()`), if set.
    fn explicit_play_status(&self, game_key: &str) -> Option<PlayStatus>;

    /// Effective status grouping for `game_key` given whether the game has playtime.
    fn effective_play_status(&self, game_key: &str, played: bool) -> EffectiveStatus {
        match self.explicit_play_status(game_key) {
            Some(status) => status.into(),
            None if played => EffectiveStatus::Played,
            None => EffectiveStatus::NotPlayed,
        }
    }
}

/// Summary returned by flushing pending offline RomM save uploads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommPendingSyncReport {
    pub synced: usize,
    pub conflicts: usize,
    pub failed: usize,
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use irori_core::{GameInfo, ReviewScores, Runner};

    use super::*;
    use crate::library_types::{
        EnrichmentMap, GameEnrichment, LibrarySort, ScoreProvider, insert_enrichment,
        recent_activity,
    };

    struct StubStatuses(HashMap<String, PlayStatus>);

    impl PlayStatusPort for StubStatuses {
        fn explicit_play_status(&self, game_key: &str) -> Option<PlayStatus> {
            self.0.get(game_key).copied()
        }
    }

    #[test]
    fn score_port_and_provider_work_without_backend_or_runtime() {
        let game = GameInfo {
            runner: Some(Runner::Steam),
            app_name: "413150".into(),
            title: "Stardew Valley".into(),
            scores: ReviewScores {
                metacritic: Some(89),
                opencritic: None,
                igdb: None,
            },
            ..Default::default()
        };
        let mut map: EnrichmentMap = Vec::new();
        insert_enrichment(
            &mut map,
            &Runner::Steam,
            "413150",
            GameEnrichment {
                scores: Some(ReviewScores {
                    metacritic: Some(89),
                    opencritic: Some(92),
                    igdb: Some(90),
                }),
                ..Default::default()
            },
        );
        assert_eq!(ScoreProvider::Metacritic.score_in(&map, &game), Some(89));
        assert_eq!(ScoreProvider::OpenCritic.score_in(&map, &game), Some(92));
        assert_eq!(ScoreProvider::Igdb.score_in(&map, &game), Some(90));
        assert_eq!(ScoreProvider::Default.score_in(&map, &game), Some(89));
    }

    #[test]
    fn play_status_port_and_recent_activity_work_headlessly() {
        let statuses = StubStatuses(HashMap::from([(
            "steam:413150".to_string(),
            PlayStatus::Beaten,
        )]));
        assert_eq!(
            statuses.effective_play_status("steam:413150", true),
            EffectiveStatus::Beaten
        );
        assert_eq!(
            statuses.effective_play_status("steam:999", true),
            EffectiveStatus::Played
        );
        assert_eq!(
            statuses.effective_play_status("steam:999", false),
            EffectiveStatus::NotPlayed
        );

        assert_eq!(LibrarySort::ALL.len(), 11);
        let ts = recent_activity(None, Some("2026-05-01"), Some("2025-01-01"));
        assert!(ts.is_some());
    }
}
