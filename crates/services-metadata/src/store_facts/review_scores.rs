//! Provider-specific review score harvesting from local disk caches and
//! rate-limited, cancellable bulk fetching for missing scores.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use irori_core::{CancellationToken, GameId, GameInfo, Paths, ReviewScores, Runner};
use irori_core_io::json_store;
use irori_extras::{igdb, wiki};
use serde::Deserialize;

use crate::{MetadataService, ScoreProvider};

/// Polite pause between consecutive network score lookups during bulk fetch.
const SCORE_FETCH_SPACING: Duration = Duration::from_millis(450);
/// Rebuild the library snapshot after every N newly learned games so scores
/// appear incrementally without rebuilding on every single item.
const REBUILD_EVERY: usize = 5;

/// Live progress tick emitted by [`MetadataService::fetch_missing_scores`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreFetchProgress {
    pub fetched: usize,
    pub total: usize,
    pub found: usize,
}

/// Final summary of a [`MetadataService::fetch_missing_scores`] run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreFetchReport {
    pub attempted: usize,
    pub attempted_ids: Vec<GameId>,
    pub found: usize,
    pub cancelled: bool,
    pub offline: bool,
}

#[derive(Deserialize)]
struct CachedSteamScore {
    metacritic: Option<u8>,
}

/// Extract Metacritic, OpenCritic, and IGDB scores from a scraped PCGamingWiki page.
pub(super) fn scores_from_pcgamingwiki(pcgw: &wiki::PcGamingWikiInfo) -> ReviewScores {
    ReviewScores {
        metacritic: ReviewScores::parse_score(&pcgw.metacritic.score),
        opencritic: ReviewScores::parse_score(&pcgw.opencritic.score),
        igdb: ReviewScores::parse_score(&pcgw.igdb.score),
    }
}

/// Read a cached Steam store page's Metacritic score from `<cache>/steam-details/`
/// without touching the network.
async fn cached_steam_metacritic(app: u32, preferred_lang: &str) -> Option<u8> {
    let dir = Paths::get().cache.join("steam-details");
    let preferred = irori_core::paths::sanitize(preferred_lang);
    let candidates: Vec<std::path::PathBuf> = if preferred == "english" {
        vec![dir.join(format!("{app}-english.json"))]
    } else {
        vec![
            dir.join(format!("{app}-{preferred}.json")),
            dir.join(format!("{app}-english.json")),
        ]
    };
    irori_core::task::spawn_blocking(move || {
        for path in candidates {
            if let Ok(Some(page)) = json_store::read::<CachedSteamScore>(&path)
                && let Some(score) = page.metacritic.and_then(ReviewScores::normalize)
            {
                return Some(score);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

impl MetadataService {
    /// Inspect already-cached local disk data (`<cache>/wiki/`, `<cache>/igdb/`,
    /// `<cache>/steam-details/`) for every unharvested game in the library and
    /// persist any discovered provider scores into `store-facts.json`.
    ///
    /// Performs zero network requests and works while offline. Repeated calls
    /// skip games already harvested in this session.
    pub(crate) async fn harvest_cached_scores(&self) -> usize {
        let library = self.library();
        let candidates: Vec<(Arc<GameInfo>, ReviewScores)> = {
            let harvested = self.store_facts.harvested.read();
            library
                .all_games()
                .filter_map(|g| {
                    let existing = library.scores(g);
                    (!existing.is_complete() && !harvested.contains(&g.id().key()))
                        .then(|| (Arc::clone(g), existing))
                })
                .collect()
        };
        if candidates.is_empty() {
            return 0;
        }

        let steam_lang =
            irori_steam_api::achievements::steam_language(&self.settings.app().ui_language);
        let igdb_dir = igdb::cache_dir();
        let mut updates = Vec::new();
        let mut inspected = Vec::with_capacity(candidates.len());

        for (game, existing) in &candidates {
            let key = game.id().key();
            inspected.push(key.clone());
            let found = self
                .harvest_one_game(game, *existing, &igdb_dir, steam_lang)
                .await;
            if !found.is_empty() {
                updates.push((key, found));
            }
        }

        {
            let mut harvested = self.store_facts.harvested.write();
            harvested.extend(inspected);
        }

        let changed = self.store_facts.learn_scores_batch(updates);
        if changed > 0 {
            self.rebuild_library();
        }
        changed
    }

    pub(super) fn is_pc_score_eligible(&self, game: &GameInfo) -> bool {
        match game.runner() {
            Runner::Emulation => false,
            Runner::Psn => matches!(self.steam_link(game), crate::SteamLink::Chosen(_)),
            _ => true,
        }
    }

    async fn harvest_one_game(
        &self,
        game: &GameInfo,
        existing: ReviewScores,
        igdb_dir: &std::path::Path,
        steam_lang: &str,
    ) -> ReviewScores {
        let mut scores = ReviewScores::default();
        if self.is_pc_score_eligible(game) {
            let wiki_ids = self.wiki_ids(game);
            if let Some(info) = wiki::cached(&wiki_ids).await
                && let Some(pcgw) = info.pcgamingwiki.as_ref()
            {
                scores.update_from(scores_from_pcgamingwiki(pcgw));
            }
        }
        if (game.runner() != Runner::Emulation
            || !self.settings.game(&game.id()).igdb_id.is_empty())
            && scores.igdb.is_none()
            && existing.igdb.is_none()
        {
            let lookup = self.igdb_lookup(game);
            if let Some(Some(record)) = igdb::cached(igdb_dir, &lookup).await
                && let Some(rating) = record.critic_rating.and_then(ReviewScores::normalize)
            {
                scores.igdb = Some(rating);
            }
        }
        if game.runner() != Runner::Emulation
            && scores.metacritic.is_none()
            && existing.metacritic.is_none()
        {
            let steam_app = if game.runner() == Runner::Steam {
                game.app_name.parse::<u32>().ok()
            } else {
                self.steam_link(game).app_id()
            };
            if let Some(app) = steam_app
                && let Some(mc) = cached_steam_metacritic(app, steam_lang).await
            {
                scores.metacritic = Some(mc);
            }
        }
        scores
    }

    /// Politely fetch missing scores for `games` under `provider`, reporting
    /// progress after each game, persisting discovered scores in batches, and
    /// stopping immediately when `cancel` fires or Irori switches offline.
    pub async fn fetch_missing_scores(
        &self,
        provider: ScoreProvider,
        games: Vec<Arc<GameInfo>>,
        cancel: CancellationToken,
        on_progress: impl Fn(ScoreFetchProgress) + Send + Sync,
    ) -> ScoreFetchReport {
        self.fetch_missing_scores_with(
            provider,
            games,
            cancel,
            SCORE_FETCH_SPACING,
            |game| self.fetch_one_provider_score(provider, game),
            on_progress,
        )
        .await
    }

    async fn fetch_one_provider_score(
        &self,
        provider: ScoreProvider,
        game: Arc<GameInfo>,
    ) -> ReviewScores {
        if self.working_offline() {
            return ReviewScores::default();
        }
        let steam_lang =
            irori_steam_api::achievements::steam_language(&self.settings.app().ui_language);
        let existing = self.library().scores(&game);
        let mut scores = self
            .harvest_one_game(&game, existing, &igdb::cache_dir(), steam_lang)
            .await;
        if provider_present(provider, scores) {
            return scores;
        }

        let steam_app = if game.runner() == Runner::Steam {
            game.app_name.parse::<u32>().ok()
        } else {
            self.steam_link(&game).app_id()
        };

        let pc_eligible = self.is_pc_score_eligible(&game);
        match provider {
            ScoreProvider::Default => {
                if let Some(app) = steam_app
                    && let Ok(Some(mc)) = self.steam_metacritic(app).await
                {
                    scores.metacritic = ReviewScores::normalize(mc);
                }
                if scores.is_empty() && pc_eligible {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
                }
                if scores.is_empty()
                    && let Ok(Some(record)) = self.igdb_game(&game).await
                    && let Some(rating) = record.critic_rating.and_then(ReviewScores::normalize)
                {
                    scores.igdb = Some(rating);
                }
            }
            ScoreProvider::Metacritic => {
                if let Some(app) = steam_app {
                    match self.steam_metacritic(app).await {
                        Ok(Some(mc)) => {
                            scores.metacritic = ReviewScores::normalize(mc);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::debug!(
                                "Steam Metacritic fetch for {}: {e:#}",
                                game.id().key()
                            );
                        }
                    }
                }
                if scores.metacritic.is_none() && pc_eligible {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
                }
            }
            ScoreProvider::OpenCritic => {
                if pc_eligible {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
                }
            }
            ScoreProvider::Igdb => {
                match self.igdb_game(&game).await {
                    Ok(Some(record)) => {
                        if let Some(rating) = record.critic_rating.and_then(ReviewScores::normalize)
                        {
                            scores.igdb = Some(rating);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        tracing::debug!("IGDB score fetch for {}: {e:#}", game.id().key());
                    }
                }
                if scores.igdb.is_none() && pc_eligible {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
                }
            }
        }
        scores
    }

    /// Sort a bulk score fetch queue so direct Steam lookups run first,
    /// followed by installed games, then remaining games ordered by title with
    /// a deterministic `(runner, app_name)` tie-break.
    fn prioritize_score_queue(&self, games: Vec<Arc<GameInfo>>) -> Vec<Arc<GameInfo>> {
        let mut keyed: Vec<(bool, bool, Option<String>, Arc<GameInfo>)> = games
            .into_iter()
            .map(|game| {
                let has_direct_steam = game.runner() == Runner::Steam
                    || self.steam_links.linked(&game).app_id().is_some();
                let fallback_title = game
                    .sort_title
                    .is_empty()
                    .then(|| game.title.to_lowercase());
                (!has_direct_steam, !game.is_installed, fallback_title, game)
            })
            .collect();
        irori_core::util::sort_by(&mut keyed, |a, b| {
            let ta = a.2.as_deref().unwrap_or(a.3.sort_title.as_str());
            let tb = b.2.as_deref().unwrap_or(b.3.sort_title.as_str());
            a.0.cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then_with(|| ta.cmp(tb))
                .then_with(|| a.3.runner().cmp(&b.3.runner()))
                .then_with(|| a.3.app_name.cmp(&b.3.app_name))
        });
        keyed.into_iter().map(|(_, _, _, game)| game).collect()
    }

    async fn fetch_missing_scores_with<F, Fut>(
        &self,
        provider: ScoreProvider,
        games: Vec<Arc<GameInfo>>,
        cancel: CancellationToken,
        spacing: Duration,
        mut fetch_one: F,
        on_progress: impl Fn(ScoreFetchProgress) + Send + Sync,
    ) -> ScoreFetchReport
    where
        F: FnMut(Arc<GameInfo>) -> Fut,
        Fut: Future<Output = ReviewScores>,
    {
        let mut report = ScoreFetchReport::default();
        if games.is_empty() {
            return report;
        }
        if self.working_offline() {
            report.offline = true;
            return report;
        }

        let games = self.prioritize_score_queue(games);
        let total = games.len();
        let mut pending: Vec<(String, ReviewScores)> = Vec::new();
        for (ix, game) in games.into_iter().enumerate() {
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            if self.working_offline() {
                report.offline = true;
                break;
            }
            if ix > 0 && !spacing.is_zero() {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        report.cancelled = true;
                        break;
                    }
                    _ = tokio::time::sleep(spacing) => {}
                }
                if self.working_offline() {
                    report.offline = true;
                    break;
                }
            }

            let id = game.id();
            let key = id.key();
            let fetched_scores = tokio::select! {
                _ = cancel.cancelled() => {
                    report.cancelled = true;
                    break;
                }
                scores = fetch_one(game) => scores,
            };
            report.attempted += 1;
            report.attempted_ids.push(id);
            if !fetched_scores.is_empty() {
                if provider_present(provider, fetched_scores) {
                    report.found += 1;
                }
                pending.push((key, fetched_scores));
                if pending.len() >= REBUILD_EVERY {
                    let batch = std::mem::take(&mut pending);
                    if self.store_facts.learn_scores_batch(batch) > 0 {
                        self.rebuild_library();
                    }
                }
            }
            on_progress(ScoreFetchProgress {
                fetched: report.attempted,
                total,
                found: report.found,
            });
        }

        if !pending.is_empty() && self.store_facts.learn_scores_batch(pending) > 0 {
            self.rebuild_library();
        }
        report
    }
}

fn provider_present(provider: ScoreProvider, scores: ReviewScores) -> bool {
    match provider {
        ScoreProvider::Default => !scores.is_empty(),
        ScoreProvider::Metacritic => scores.metacritic.is_some(),
        ScoreProvider::OpenCritic => scores.opencritic.is_some(),
        ScoreProvider::Igdb => scores.igdb.is_some(),
    }
}

async fn fetch_pcgamingwiki_scores(game: &GameInfo) -> ReviewScores {
    let cleaned = wiki::clean_title(&game.title);
    let gog_id = (game.runner() == Runner::Gog).then_some(game.app_name.as_str());
    match wiki::pcgamingwiki::fetch(&cleaned, gog_id).await {
        Ok(Some(pcgw)) => scores_from_pcgamingwiki(&pcgw),
        Ok(None) => ReviewScores::default(),
        Err(e) => {
            tracing::debug!("PCGamingWiki score fetch for {}: {e:#}", game.id().key());
            ReviewScores::default()
        }
    }
}

#[cfg(test)]
mod tests;
