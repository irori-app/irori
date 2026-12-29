//! Connect the review scheduler to the live library and store clients.
use super::review_scores::scores_from_pcgamingwiki;
use crate::{Backend, LibrarySnapshot};
use irori_core::{Event, GameInfo, Paths, ReviewScores, Runner, json_store, util::unix_now};
use irori_extras::wiki;
use irori_reviews::{
    Client, Deadlines, History, Originals, RETRY, ScoreJob, Source, missing_only, priority,
};
pub use irori_reviews::{Queue, ScoreQueueSummary, ScoreRequest};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

impl From<&Backend> for ScoreQueueSummary {
    fn from(b: &Backend) -> Self {
        b.store_facts.queue.summary()
    }
}

impl Backend {
    // Use the same primary entries and hidden keys as the All tab. A secondary
    // copy can still supply a store ID that the primary does not have.
    fn score_jobs(
        &self,
        library: &LibrarySnapshot,
        igdb: bool,
        request: impl Into<ScoreRequest>,
        deadlines: &Deadlines,
        now: u64,
    ) -> Vec<ScoreJob> {
        let request = request.into();
        let user = self.userdata.snapshot();
        let mut jobs = Vec::new();
        for entry in &library.games {
            let scores = if request == ScoreRequest::Revalidate {
                ReviewScores::default()
            } else {
                library.scores(entry)
            };
            if entry.is_dlc || scores.is_complete() {
                continue;
            }
            let id = entry.id();
            let copies = library
                .copies_of(&id)
                .iter()
                .skip(1)
                .filter_map(|copy| library.get(copy));
            let sources = irori_reviews::collect_sources(
                std::iter::once(entry).chain(copies),
                scores,
                request,
                deadlines,
                now,
                |game| self.score_sources(game, igdb),
            );
            if !sources.is_empty() {
                jobs.push(ScoreJob {
                    entry: entry.clone(),
                    visible: !user.hidden.contains(&id.key()),
                    sources,
                });
            }
        }
        jobs
    }

    pub fn score_progress(&self) -> Option<(usize, usize)> {
        let status = ScoreQueueSummary::from(self);
        status.running.then_some((status.done, status.total))
    }

    pub fn queue_scores(&self, request: impl Into<ScoreRequest>) {
        if self.isolated {
            return;
        }
        self.store_facts.queue.request(request.into());
    }

    pub(crate) fn spawn_score_worker(&self) {
        let b = self.clone();
        self.spawn(async move { irori_reviews::run(&b).await });
    }

    /// Restore saved successes even if the facts file was evicted independently.
    /// Respect the current match and never downgrade an existing provider.
    async fn recover_scores(&self, history: &History) -> usize {
        let now = unix_now();
        let library = self.library();
        let mut updates = Vec::new();
        for game in library.all_games() {
            let mut known = library.scores(game);
            if known.is_complete() {
                continue;
            }
            let before = known;
            for (_, key) in self.score_sources(game, self.settings.app().igdb) {
                if let Some(scores) = history.answer(&key, now) {
                    known.fill_missing(scores);
                }
            }
            if known != before {
                updates.push((game.id().key(), missing_only(known, before)));
            }
        }
        self.commit_harvest(updates).await
    }

    fn backup_scores(&self) -> anyhow::Result<HashMap<String, ReviewScores>> {
        anyhow::ensure!(!self.store_facts.read_only, "unreadable store facts");
        let known = self.store_facts.known.read().clone();
        let path = Paths::get().cache.join("store-facts-before-recheck.json");
        json_store::write_compact(&path, &known)?;
        Ok(known.into_iter().map(|(k, v)| (k, v.scores)).collect())
    }

    fn score_sources(&self, g: &GameInfo, igdb: bool) -> Vec<(Source, String)> {
        let settings = self.settings.game(&g.id());
        irori_reviews::sources(
            g,
            self.steam_link(g).app_id(),
            crate::steam_link::release_year(&self.library(), g),
            &settings.gamedb_id,
            &self.settings.app(),
            &settings.igdb_id,
            igdb,
        )
    }
}

impl Client for Backend {
    fn queue(&self) -> &Queue {
        &self.store_facts.queue
    }
    fn snapshot(&self) -> impl irori_reviews::Snapshot {
        self.library()
    }
    fn online(&self) -> bool {
        self.is_online()
    }
    fn steam_first(&self) -> bool {
        irori_reviews::steam_first(&self.settings.app())
    }
    fn ready(&self) -> bool {
        self.stores_ready()
    }
    fn notify(&self) {
        self.bus
            .emit(Event::LibraryUpdated(self.library().revision));
    }
    fn current(
        &self,
        primary: &GameInfo,
        previous: &GameInfo,
        source: Source,
        key: &str,
    ) -> Option<ReviewScores> {
        let lib = self.library();
        let game = lib.get(&previous.id())?;
        let entry = lib.entry_of(&previous.id())?;
        if entry.id() != primary.id()
            || game.title != previous.title
            || !self
                .score_sources(game, self.settings.app().igdb)
                .contains(&(source, key.to_owned()))
        {
            return None;
        }
        Some(lib.scores(entry))
    }

    async fn cached_review(&self, app: u32) -> Option<ReviewScores> {
        crate::steam_link::reviews::cached_review(app).await
    }

    async fn prepare(&self, history: &History) {
        self.recover_scores(history).await;
        self.harvest_cached_scores().await;
    }
    fn backoff(&self, error: &anyhow::Error) -> Option<u64> {
        use irori_extras::igdb::IgdbError;
        if let Some(wiki::pcgamingwiki::Backoff(wait)) = error.downcast_ref() {
            return Some(wait.as_secs());
        }
        if let Some(irori_extras::gamedb::Cooldown(wait)) = error.downcast_ref() {
            return Some(wait.as_secs());
        }
        if error.is::<irori_steam_api::SteamError>()
            || matches!(
                error.downcast_ref(),
                Some(IgdbError::TooManyRequests | IgdbError::BadCredentials)
            )
        {
            return Some(RETRY);
        }
        None
    }
    async fn score_pass(
        &self,
        request: ScoreRequest,
        history: &mut History,
        path: &std::path::Path,
    ) {
        if !self.is_online() {
            return;
        }
        let igdb = self.settings.app().igdb && self.igdb_status().await.client_id.is_some();
        let recent: HashSet<_> = self.recent_games(false).iter().map(|g| g.id()).collect();
        let library = self.library();
        let now = unix_now();
        let deadlines = history.deadlines(now);
        let mut jobs = self.score_jobs(&library, igdb, request, &deadlines, now);
        jobs.sort_by_cached_key(|job| {
            (
                !job.visible,
                library.rating(&job.entry).is_some(),
                priority(job.entry.is_installed, recent.contains(&job.entry.id())),
            )
        });
        let original = if request == ScoreRequest::Revalidate {
            let b = self.clone();
            let saved = irori_core::task::spawn_blocking(move || b.backup_scores()).await;
            let Ok(Ok(map)) = saved else {
                tracing::warn!("Review backup failed, skipping revalidation");
                return;
            };
            Some(Arc::new(map))
        } else {
            None
        };
        irori_reviews::dispatch_scores(self, jobs, history, path, original).await;
    }

    async fn save_scores(
        &self,
        updates: Vec<(String, ReviewScores)>,
        original: Option<Originals>,
        history: &History,
        path: &std::path::Path,
    ) {
        let b = self.clone();
        let history = history.clone();
        let path = path.to_owned();
        if let Err(e) = irori_core::task::spawn_blocking(move || {
            if b.store_facts.merge_scores(updates, original.as_deref()) > 0 {
                b.rebuild_library();
            }
            if let Err(e) = json_store::write_compact(&path, &history) {
                tracing::warn!("Saving score lookups: {e:#}");
            }
        })
        .await
        {
            tracing::warn!("Saving review scores: {e:?}");
        }
    }

    async fn igdb_batch(
        &self,
        keys: &[irori_reviews::igdb::Key],
    ) -> anyhow::Result<irori_reviews::igdb::Results> {
        let client = self
            .igdb_enabled_client()
            .await
            .ok_or_else(|| anyhow::anyhow!("IGDB disabled"))?;
        client.critic_batch(keys).await
    }
    async fn lookup_scores(
        &self,
        g: &GameInfo,
        source: Source,
        recheck: bool,
    ) -> anyhow::Result<Option<ReviewScores>> {
        let critic = |rating: Option<u8>| ReviewScores {
            igdb: rating.and_then(ReviewScores::normalize),
            ..Default::default()
        };
        Ok(match source {
            Source::Wikidata(_) | Source::IgdbBatch(_) => anyhow::bail!("bulk request expected"),
            Source::Wiki => {
                let gog = (g.runner() == Runner::Gog).then_some(g.app_name.as_str());
                wiki::pcgamingwiki::fetch_scores(
                    &wiki::clean_title(&g.title),
                    gog,
                    self.steam_link(g).app_id(),
                    crate::steam_link::release_year(&self.library(), g),
                )
                .await?
                .as_ref()
                .map(scores_from_pcgamingwiki)
            }
            Source::Steam(app) => self.steam_review_scores(app, recheck).await?,
            Source::GameDb => self
                .gamedb_game(g)
                .await?
                .map(|record| critic(record.critic_rating)),
            Source::IgdbTitle(_) => {
                let Some(client) = self.igdb_enabled_client().await else {
                    return Ok(None);
                };
                let results = client.search(&g.title).await?;
                irori_extras::igdb::best_match(
                    &results,
                    &g.title,
                    crate::steam_link::release_year(&self.library(), g),
                )
                .map(|record| critic(record.critic_rating))
            }
            Source::Igdb => self
                .igdb_game(g)
                .await?
                .map(|record| critic(record.critic_rating)),
        })
    }
}

#[cfg(test)]
mod tests;
