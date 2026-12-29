//! Provider-specific review score harvesting from local disk caches and
//! rate-limited, cancellable bulk fetching for missing scores.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures::{StreamExt as _, stream};
use irori_core::process::CancellationToken;
use irori_core::{GameInfo, ReviewScores, Runner};
use irori_extras::{gamedb, igdb, wiki};
use irori_reviews::cached_steam_metacritic;
pub use irori_reviews::{ScoreFetchProgress, ScoreFetchReport};

use crate::{Backend, ScoreProvider};

/// Polite pause between consecutive network score lookups during bulk fetch.
const SCORE_FETCH_SPACING: Duration = Duration::from_millis(450);
/// Rebuild the library snapshot after every N newly learned games so scores
/// appear incrementally without rebuilding on every single item.
const REBUILD_EVERY: usize = 5;

/// Extract Metacritic, OpenCritic, and IGDB scores from a scraped PCGamingWiki page.
pub(super) fn scores_from_pcgamingwiki(pcgw: &wiki::PcGamingWikiInfo) -> ReviewScores {
    ReviewScores {
        metacritic: ReviewScores::parse_score(&pcgw.metacritic.score),
        opencritic: ReviewScores::parse_score(&pcgw.opencritic.score),
        igdb: ReviewScores::parse_score(&pcgw.igdb.score),
    }
}

impl super::StoreFactsService {
    /// Merge a batch of provider scores in a single atomic disk write.
    /// Returns how many entries gained a score. A page may have learned a newer
    /// value while a background request was in flight.
    pub(crate) fn learn_scores_batch(&self, updates: Vec<(String, ReviewScores)>) -> usize {
        self.merge_scores(updates, None)
    }

    /// Only an explicit recheck may replace a score, and only if it has not
    /// changed since the user started that recheck.
    pub(super) fn merge_scores(
        &self,
        updates: Vec<(String, ReviewScores)>,
        recheck: Option<&std::collections::HashMap<String, ReviewScores>>,
    ) -> usize {
        if updates.is_empty() {
            return 0;
        }
        let mut changed = 0usize;
        {
            let mut known = self.known.write();
            for (key, scores) in updates {
                if scores.is_empty() {
                    continue;
                }
                let before = known.get(&key).cloned().unwrap_or_default();
                let mut after = before.clone();
                if let Some(original) = recheck.and_then(|map| map.get(&key)) {
                    let mut accepted = scores;
                    let current = before.scores;
                    if current.metacritic != original.metacritic {
                        accepted.metacritic = None;
                    }
                    if current.opencritic != original.opencritic {
                        accepted.opencritic = None;
                    }
                    if current.igdb != original.igdb {
                        accepted.igdb = None;
                    }
                    after.scores.update_from(accepted);
                } else {
                    after.scores.fill_missing(scores);
                }
                if after != before {
                    known.insert(key, after);
                    changed += 1;
                }
            }
            if changed == 0 {
                return 0;
            }
        }
        self.persist();
        changed
    }
}

impl Backend {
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
        // Bound disk parallelism, including on a cold start with thousands of games.
        let inspected: Vec<_> = candidates.iter().map(|(g, _)| g.id().key()).collect();
        let dir = &igdb_dir;
        let updates: Vec<_> = stream::iter(candidates)
            .map(|(game, existing)| async move {
                let found = self
                    .harvest_one_game(&game, existing, dir, steam_lang)
                    .await;
                (game.id().key(), found)
            })
            .buffer_unordered(8)
            .filter(|(_, scores)| std::future::ready(!scores.is_empty()))
            .collect()
            .await;

        {
            let mut harvested = self.store_facts.harvested.write();
            harvested.extend(inspected);
        }

        self.commit_harvest(updates).await
    }

    pub(super) async fn commit_harvest(&self, updates: Vec<(String, ReviewScores)>) -> usize {
        if updates.is_empty() {
            return 0;
        }
        let b = self.clone();
        irori_core::task::spawn_blocking(move || {
            let changed = b.store_facts.learn_scores_batch(updates);
            if changed > 0 {
                b.rebuild_library();
            }
            changed
        })
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("Harvesting cached reviews: {e:?}");
            0
        })
    }

    async fn harvest_one_game(
        &self,
        game: &GameInfo,
        existing: ReviewScores,
        igdb_dir: &std::path::Path,
        steam_lang: &str,
    ) -> ReviewScores {
        let mut scores = ReviewScores::default();
        if game.runner() != Runner::Emulation
            && self.settings.app().gamedb
            && existing.igdb.is_none()
            && scores.igdb.is_none()
        {
            scores.igdb =
                gamedb::cached_rating(&gamedb::cache_dir(), &self.gamedb_lookup(game)).await;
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
        if game.runner() != Runner::Emulation {
            let wiki_ids = self.wiki_ids(game);
            if let Some(info) = wiki::cached(&wiki_ids).await
                && let Some(pcgw) = info.pcgamingwiki.as_ref()
            {
                scores.fill_missing(scores_from_pcgamingwiki(pcgw));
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

        match provider {
            ScoreProvider::Default => {
                if let Some(app) = steam_app
                    && let Ok(Some(mc)) = self.steam_metacritic(app).await
                {
                    scores.metacritic = ReviewScores::normalize(mc);
                }
                if scores.is_empty()
                    && let Ok(Some(record)) = self.igdb_game(&game).await
                    && let Some(rating) = record.critic_rating.and_then(ReviewScores::normalize)
                {
                    scores.igdb = Some(rating);
                }
                if scores.is_empty() && game.runner() != Runner::Emulation {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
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
                if scores.metacritic.is_none() && game.runner() != Runner::Emulation {
                    scores.update_from(fetch_pcgamingwiki_scores(&game).await);
                }
            }
            ScoreProvider::OpenCritic => {
                if game.runner() != Runner::Emulation {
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
                if scores.igdb.is_none() && game.runner() != Runner::Emulation {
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
