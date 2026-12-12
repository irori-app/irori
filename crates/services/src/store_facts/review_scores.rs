//! Provider-specific review score harvesting from local disk caches and
//! rate-limited, cancellable bulk fetching for missing scores.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Paths, ReviewScores, Runner, json_store};
use irori_extras::{igdb, wiki};
use serde::Deserialize;

use crate::{Backend, ScoreProvider};

/// Polite pause between consecutive network score lookups during bulk fetch.
const SCORE_FETCH_SPACING: Duration = Duration::from_millis(450);
/// Rebuild the library snapshot after every N newly learned games so scores
/// appear incrementally without rebuilding on every single item.
const REBUILD_EVERY: usize = 5;

/// Live progress tick emitted by [`Backend::fetch_missing_scores`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoreFetchProgress {
    pub fetched: usize,
    pub total: usize,
    pub found: usize,
}

/// Final summary of a [`Backend::fetch_missing_scores`] run.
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

impl Backend {
    /// Inspect already-cached local disk data (`<cache>/wiki/`, `<cache>/igdb/`,
    /// `<cache>/steam-details/`) for every unharvested game in the library and
    /// persist any discovered provider scores into `store-facts.json`.
    ///
    /// Performs zero network requests and works while offline. Repeated calls
    /// skip games already harvested in this session.
    pub async fn harvest_cached_scores(&self) -> usize {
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

    async fn harvest_one_game(
        &self,
        game: &GameInfo,
        existing: ReviewScores,
        igdb_dir: &std::path::Path,
        steam_lang: &str,
    ) -> ReviewScores {
        let mut scores = ReviewScores::default();
        if game.runner() != Runner::Emulation {
            let wiki_ids = self.wiki_ids(game);
            if let Some(info) = wiki::cached(&wiki_ids).await
                && let Some(pcgw) = info.pcgamingwiki.as_ref()
            {
                scores.update_from(scores_from_pcgamingwiki(pcgw));
            }
        }
        if scores.igdb.is_none() && existing.igdb.is_none() {
            let lookup = self.igdb_lookup(game);
            if let Some(Some(record)) = igdb::cached(igdb_dir, &lookup).await
                && let Some(rating) = record.critic_rating.and_then(ReviewScores::normalize)
            {
                scores.igdb = Some(rating);
            }
        }
        if scores.metacritic.is_none() && existing.metacritic.is_none() {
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

        match provider {
            ScoreProvider::Default => {
                if let Some(app) = steam_app
                    && let Ok(Some(mc)) = self.steam_metacritic(app).await
                {
                    scores.metacritic = ReviewScores::normalize(mc);
                }
                if scores.is_empty() && game.runner() != Runner::Emulation {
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
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_core::Runner;
    use irori_core::net::NetworkMode;

    use super::*;

    fn test_game(runner: Runner, app: &str, title: &str) -> GameInfo {
        GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn harvests_wiki_igdb_and_steam_caches_without_network() {
        crate::tests::isolate_paths();

        let g1 = test_game(Runner::Gog, "harvest-wiki-1", "Hades");
        let g2 = test_game(Runner::Sideload, "harvest-igdb-2", "Celeste");
        let g3 = test_game(Runner::Steam, "991234", "Portal 2");

        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        // Seed local disk caches before running harvest.
        let wiki_ids = backend.wiki_ids(&g1);
        let wiki_path = Paths::get().cache.join("wiki").join(format!(
            "{}-{}.json",
            wiki_ids.runner.id(),
            irori_core::paths::sanitize(&wiki_ids.app_name)
        ));
        let wiki_payload = serde_json::json!({
            "saved_at": irori_core::util::unix_now(),
            "value": wiki::WikiInfo {
                pcgamingwiki: Some(wiki::PcGamingWikiInfo {
                    metacritic: wiki::GameScore { score: "93".into(), url_id: "hades".into() },
                    opencritic: wiki::GameScore { score: "94".into(), url_id: "8781".into() },
                    igdb: wiki::GameScore { score: "92".into(), url_id: "hades".into() },
                    version: wiki::pcgamingwiki::PARSE_VERSION,
                    ..Default::default()
                }),
                ..Default::default()
            }
        });
        json_store::write(&wiki_path, &wiki_payload).unwrap();

        let igdb_path = igdb::cache_dir().join(format!(
            "{}-{}.json",
            g2.runner().id(),
            irori_core::paths::sanitize(&g2.app_name)
        ));
        let igdb_payload = serde_json::json!({
            "saved_at": irori_core::util::unix_now(),
            "value": Some(igdb::IgdbGame {
                id: 42,
                name: "Celeste".into(),
                critic_rating: Some(91),
                ..Default::default()
            })
        });
        json_store::write(&igdb_path, &igdb_payload).unwrap();

        let steam_path = Paths::get()
            .cache
            .join("steam-details")
            .join("991234-english.json");
        json_store::write(&steam_path, &serde_json::json!({"metacritic": 95})).unwrap();

        // Wait for startup store init to finish its initial rebuild before
        // installing the test snapshot so it cannot race and overwrite it.
        assert!(
            backend
                .wait_until_stores_ready(Duration::from_secs(5))
                .await
        );

        // Populate a library snapshot containing all three games.
        let grouped = crate::copies::Grouped {
            entries: vec![
                Arc::new(g1.clone()),
                Arc::new(g2.clone()),
                Arc::new(g3.clone()),
            ],
            ..Default::default()
        };
        *backend.library.write() = Arc::new(crate::LibrarySnapshot::new(
            1,
            grouped,
            std::collections::HashMap::new(),
        ));

        let updated = backend.harvest_cached_scores().await;
        assert_eq!(updated, 3);
        // Second call is a 0-I/O no-op because keys were marked harvested.
        assert_eq!(backend.harvest_cached_scores().await, 0);

        let mut check1 = g1.clone();
        backend.store_facts.complete(&mut check1);
        assert_eq!(
            check1.scores,
            ReviewScores {
                metacritic: Some(93),
                opencritic: Some(94),
                igdb: Some(92),
            }
        );

        let mut check2 = g2.clone();
        backend.store_facts.complete(&mut check2);
        assert_eq!(check2.scores.igdb, Some(91));
        assert_eq!(check2.scores.metacritic, None);

        let mut check3 = g3.clone();
        backend.store_facts.complete(&mut check3);
        assert_eq!(check3.scores.metacritic, Some(95));
        assert_eq!(check3.scores.opencritic, None);
    }

    #[tokio::test]
    async fn bulk_fetch_respects_cancellation_and_offline_guard() {
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();

        let games = vec![
            Arc::new(test_game(Runner::Gog, "bulk-1", "Game One")),
            Arc::new(test_game(Runner::Gog, "bulk-2", "Game Two")),
            Arc::new(test_game(Runner::Gog, "bulk-3", "Game Three")),
        ];

        // 1. Offline guard aborts immediately with zero fetch calls.
        backend
            .settings
            .update_app(|s| s.network_mode = NetworkMode::Offline);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = calls.clone();
        let report = backend
            .fetch_missing_scores_with(
                ScoreProvider::OpenCritic,
                games.clone(),
                CancellationToken::new(),
                Duration::ZERO,
                move |_| {
                    calls_ref.fetch_add(1, Ordering::SeqCst);
                    async { ReviewScores::default() }
                },
                |_| {},
            )
            .await;
        assert!(report.offline);
        assert_eq!(report.attempted, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // 2. Online with mid-batch cancellation stops immediately and persists earlier hits.
        backend
            .settings
            .update_app(|s| s.network_mode = NetworkMode::Online);
        let cancel = CancellationToken::new();
        let cancel_trigger = cancel.clone();
        let ticks = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let ticks_ref = ticks.clone();
        let report = backend
            .fetch_missing_scores_with(
                ScoreProvider::OpenCritic,
                games.clone(),
                cancel,
                Duration::ZERO,
                move |game| {
                    let cancel_trigger = cancel_trigger.clone();
                    async move {
                        if game.app_name == "bulk-1" {
                            cancel_trigger.cancel();
                            ReviewScores {
                                opencritic: Some(89),
                                ..Default::default()
                            }
                        } else {
                            ReviewScores {
                                opencritic: Some(77),
                                ..Default::default()
                            }
                        }
                    }
                },
                move |p| ticks_ref.lock().push(p),
            )
            .await;
        assert!(report.cancelled);
        assert!(!report.offline);
        assert_eq!(report.attempted, 1);
        assert_eq!(report.found, 1);
        assert_eq!(
            *ticks.lock(),
            vec![ScoreFetchProgress {
                fetched: 1,
                total: 3,
                found: 1,
            }]
        );

        let mut g1 = (*games[0]).clone();
        backend.store_facts.complete(&mut g1);
        assert_eq!(g1.scores.opencritic, Some(89));
        let mut g2 = (*games[1]).clone();
        backend.store_facts.complete(&mut g2);
        assert_eq!(g2.scores.opencritic, None);
    }

    #[test]
    fn store_facts_persists_all_provider_scores_from_store_page_igdb_and_wiki() {
        crate::tests::isolate_paths();
        let service = crate::store_facts::StoreFactsService {
            known: parking_lot::RwLock::new(std::collections::HashMap::new()),
            hltb: parking_lot::RwLock::new(crate::HltbTimes::default()),
            harvested: parking_lot::RwLock::new(std::collections::HashSet::new()),
        };
        let key = "steam:620".to_string();
        // Store page has Metacritic in `info.score` AND IGDB in `info.scores.igdb`.
        let page = irori_core::ExtraInfo {
            score: irori_core::CriticScore::new("Metacritic", 95.0),
            scores: ReviewScores {
                igdb: Some(93),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(service.learn_store_page(key.clone(), &page));

        // Wiki adds OpenCritic while keeping previously learned Metacritic & IGDB.
        let pcgw = wiki::PcGamingWikiInfo {
            opencritic: wiki::GameScore {
                score: "94".into(),
                url_id: "portal-2".into(),
            },
            ..Default::default()
        };
        assert!(service.learn_wiki(key.clone(), &[], None, scores_from_pcgamingwiki(&pcgw)));

        let mut game = test_game(Runner::Steam, "620", "Portal 2");
        service.complete(&mut game);
        assert_eq!(game.rating, Some(95));
        assert_eq!(
            game.scores,
            ReviewScores {
                metacritic: Some(95),
                opencritic: Some(94),
                igdb: Some(93),
            }
        );

        // Serde roundtrip of Learned keeps scores and omits empty scores.
        let json = serde_json::to_value(&*service.known.read()).unwrap();
        assert_eq!(json[&key]["scores"]["metacritic"], 95);
        assert_eq!(json[&key]["scores"]["opencritic"], 94);
        assert_eq!(json[&key]["scores"]["igdb"], 93);
        let empty = serde_json::to_value(crate::store_facts::Learned::default()).unwrap();
        assert!(empty.get("scores").is_none());
    }

    #[tokio::test]
    async fn bulk_fetch_prioritizes_steam_and_linked_then_installed_then_title() {
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();

        let make = |runner: Runner, app: &str, title: &str, installed: bool| {
            let mut g = test_game(runner, app, title);
            g.is_installed = installed;
            Arc::new(g)
        };

        let uninst_zeta = make(Runner::Legendary, "prio-zeta", "Zeta", false);
        let uninst_alpha_none = make(Runner::Gog, "prio-alpha-none", "Alpha", false);
        let tie_gog_b2 = make(Runner::Gog, "prio-b2", "Beta", false);
        let tie_gog_b1 = make(Runner::Gog, "prio-b1", "Beta", false);
        let tie_epic_e1 = make(Runner::Legendary, "prio-e1", "Beta", false);
        let inst_omega = make(Runner::Gog, "prio-omega", "Omega", true);
        let inst_gamma = make(Runner::Legendary, "prio-gamma", "Gamma", true);
        let steam_uninst_delta = make(Runner::Steam, "90400", "Delta", false);
        let linked_uninst_charlie = make(Runner::Gog, "prio-linked-c", "Charlie", false);
        let steam_inst_echo = make(Runner::Steam, "90500", "Echo", true);
        let linked_inst_bravo = make(Runner::Gog, "prio-linked-b", "Bravo", true);

        // Seed steam-links.json: two GOG games linked to Steam apps, one explicitly "none".
        backend.set_steam_link(&linked_uninst_charlie.id(), Some("620".into()));
        backend.set_steam_link(&linked_inst_bravo.id(), Some("730".into()));
        backend.set_steam_link(&uninst_alpha_none.id(), Some(crate::STEAM_NONE.to_string()));

        let input = vec![
            uninst_zeta.clone(),
            uninst_alpha_none.clone(),
            tie_gog_b2.clone(),
            inst_omega.clone(),
            steam_uninst_delta.clone(),
            tie_gog_b1.clone(),
            linked_uninst_charlie.clone(),
            inst_gamma.clone(),
            tie_epic_e1.clone(),
            steam_inst_echo.clone(),
            linked_inst_bravo.clone(),
        ];

        let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let seen_ref = seen.clone();
        let report = backend
            .fetch_missing_scores_with(
                ScoreProvider::Metacritic,
                input.clone(),
                CancellationToken::new(),
                Duration::ZERO,
                move |game| {
                    let seen_ref = seen_ref.clone();
                    async move {
                        seen_ref.lock().push(game.id());
                        ReviewScores::default()
                    }
                },
                |_| {},
            )
            .await;

        let expected = vec![
            // 1. Direct Steam resolution (installed first, then by title).
            linked_inst_bravo.id(),
            steam_inst_echo.id(),
            linked_uninst_charlie.id(),
            steam_uninst_delta.id(),
            // 2. Installed non-Steam games (by title).
            inst_gamma.id(),
            inst_omega.id(),
            // 3. Remaining games ordered by title with deterministic (runner, app_name) tie-break.
            uninst_alpha_none.id(),
            tie_epic_e1.id(),
            tie_gog_b1.id(),
            tie_gog_b2.id(),
            uninst_zeta.id(),
        ];

        assert_eq!(*seen.lock(), expected);
        assert_eq!(report.attempted, expected.len());
        assert_eq!(report.attempted_ids, expected);

        // Mid-batch cancellation reports attempted_ids in prioritized order, not input order.
        let cancel = CancellationToken::new();
        let cancel_ref = cancel.clone();
        let partial = backend
            .fetch_missing_scores_with(
                ScoreProvider::Metacritic,
                input,
                cancel,
                Duration::ZERO,
                move |game| {
                    let cancel_ref = cancel_ref.clone();
                    async move {
                        if game.app_name == "90500" {
                            cancel_ref.cancel();
                        }
                        ReviewScores::default()
                    }
                },
                |_| {},
            )
            .await;
        assert!(partial.cancelled);
        assert_eq!(partial.attempted, 2);
        assert_eq!(
            partial.attempted_ids,
            vec![linked_inst_bravo.id(), steam_inst_echo.id()]
        );
    }
}
