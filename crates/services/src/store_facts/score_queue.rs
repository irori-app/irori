//! One event-driven library job, independent of the visible filters and views.
use super::review_scores::scores_from_pcgamingwiki;
use crate::{Backend, LibrarySnapshot};
use irori_core::{Event, GameInfo, Paths, ReviewScores, Runner, json_store, util::unix_now};
use irori_extras::wiki;
use std::sync::Arc;
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Queue {
    wake: tokio::sync::Notify,
    manual: AtomicBool,
    progress: parking_lot::Mutex<Option<(usize, usize)>>,
}

impl Queue {
    async fn wait_turn(&self, activity: &irori_core::activity::Activity) {
        while !self.manual.load(Ordering::Acquire) && !activity.maintenance_ready() {
            tokio::select! {
                () = self.wake.notified() => {},
                () = activity.wait_maintenance() => {},
            }
        }
    }

    fn defer_auto(&self, manual: bool, activity: &irori_core::activity::Activity) -> bool {
        if manual || (activity.maintenance_ready() && !self.manual.load(Ordering::Acquire)) {
            return false;
        }
        // Rebuild from the current profile, games and saved deadlines on
        // resume instead of retaining a stale library for an entire game.
        self.wake.notify_one();
        true
    }
}

// Each endpoint has its own deadline. A missing wiki field must not suppress
// the corresponding direct store or IGDB lookup.
type Deadlines = HashMap<String, u64>;
const MONTH: u64 = 30 * 86400;
const RETRY: u64 = 900;
const BATCH: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Wiki,
    Steam(u32),
    GameDb,
    Igdb,
}

fn needed(source: Source, s: ReviewScores) -> bool {
    match source {
        Source::Wiki => !s.is_complete(),
        Source::Steam(_) => s.metacritic.is_none(),
        Source::GameDb | Source::Igdb => s.igdb.is_none(),
    }
}

fn due(until: Option<u64>, now: u64, manual: bool) -> bool {
    manual || until.is_none_or(|d| d <= now)
}

fn priority(installed: bool, recent: bool) -> (bool, bool, bool) {
    (!(installed || recent), !installed, !recent)
}

fn deadline(now: u64, result: &anyhow::Result<Option<ReviewScores>>) -> u64 {
    now.saturating_add(match result {
        Ok(Some(_)) => MONTH,
        Ok(None) => 86400, // no reliable match, not a confirmed missing rating
        Err(_) => RETRY,
    })
}

struct ScoreJob {
    entry: Arc<GameInfo>,
    visible: bool,
    sources: Vec<(Arc<GameInfo>, Source, String)>,
}

fn visible_total(jobs: &[ScoreJob]) -> usize {
    jobs.iter().filter(|job| job.visible).count()
}

impl Backend {
    // Use the same primary entries and hidden keys as the All tab. A secondary
    // copy can still supply a store ID that the primary does not have.
    fn score_jobs(
        &self,
        library: &LibrarySnapshot,
        igdb: bool,
        manual: bool,
        deadlines: &Deadlines,
        now: u64,
    ) -> Vec<ScoreJob> {
        let user = self.userdata.snapshot();
        let mut jobs = Vec::new();
        for entry in &library.games {
            let scores = library.scores(entry);
            if scores.is_complete() {
                continue;
            }
            let id = entry.id();
            let copies = library
                .copies_of(&id)
                .iter()
                .skip(1)
                .filter_map(|copy| library.get(copy));
            let mut sources = Vec::new();
            let mut seen = HashSet::new();
            for game in std::iter::once(entry).chain(copies) {
                let prefix = game.id().key();
                for (src, key) in self.score_sources(game, igdb) {
                    // Store-specific IDs remain distinct. Only coalesce equivalent
                    // requests within this group, never unrelated games by title.
                    let signature = key.strip_prefix(&prefix).unwrap_or(&key).to_lowercase();
                    if needed(src, scores)
                        && seen.insert(signature)
                        && due(deadlines.get(&key).copied(), now, manual)
                    {
                        sources.push((game.clone(), src, key));
                    }
                }
            }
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
        *self.store_facts.queue.progress.lock()
    }

    pub fn queue_scores(&self, manual: bool) {
        if self.isolated {
            return;
        }
        let queue = &self.store_facts.queue;
        if manual {
            queue.manual.store(true, Ordering::Release);
        }
        queue.wake.notify_one();
    }

    fn score_progress_changed(&self, progress: Option<(usize, usize)>) {
        *self.store_facts.queue.progress.lock() = progress;
        self.bus
            .emit(Event::LibraryUpdated(self.library().revision));
    }

    pub(crate) fn spawn_score_worker(&self) {
        let b = self.clone();
        self.spawn(async move {
            if b.stores_ready() {
                b.queue_scores(false);
            }
            let path = Paths::get().cache.join("score-lookups-v1.json");
            let read = path.clone();
            let mut deadlines: Deadlines =
                irori_core::task::spawn_blocking(move || json_store::read_or_default(&read))
                    .await
                    .unwrap_or_default();
            loop {
                let queue = &b.store_facts.queue;
                queue.wake.notified().await;
                tokio::time::sleep(Duration::from_millis(500)).await;
                queue.wait_turn(&b.activity).await;
                if !b.stores_ready() {
                    continue;
                }
                b.harvest_cached_scores().await;
                if !b.is_online() {
                    continue;
                }
                queue.wait_turn(&b.activity).await;
                if !b.is_online() {
                    continue;
                }
                let manual = queue.manual.swap(false, Ordering::AcqRel);
                let retry = b.score_pass(manual, &mut deadlines, &path).await;
                if b.score_progress().is_some() {
                    b.score_progress_changed(None);
                }
                if retry && b.is_online() {
                    tokio::select! {
                        _=queue.wake.notified()=>{},
                        _=tokio::time::sleep(Duration::from_secs(RETRY))=>{},
                    }
                    queue.wake.notify_one();
                }
            }
        });
    }

    async fn score_pass(
        &self,
        manual: bool,
        deadlines: &mut Deadlines,
        path: &std::path::Path,
    ) -> bool {
        let igdb = self.settings.app().igdb && self.igdb_status().await.client_id.is_some();
        let queue = &self.store_facts.queue;
        if queue.defer_auto(manual, &self.activity) {
            return false;
        }
        let recent: HashSet<_> = self.recent_games(false).iter().map(|g| g.id()).collect();
        let library = self.library();
        let now = unix_now();
        deadlines.retain(|_, until| *until > now);
        let mut jobs = self.score_jobs(&library, igdb, manual, deadlines, now);
        jobs.sort_by_cached_key(|job| {
            (
                !job.visible,
                priority(job.entry.is_installed, recent.contains(&job.entry.id())),
            )
        });
        let total = visible_total(&jobs);
        if total > 0 {
            self.score_progress_changed(Some((0, total)));
        }
        let mut updates = vec![];
        let mut retry = false;
        let mut done = 0usize;
        for ScoreJob {
            entry,
            visible,
            sources,
        } in jobs
        {
            if !self.is_online() || queue.defer_auto(manual, &self.activity) {
                break;
            }
            let mut found = ReviewScores::default();
            for (game, src, key) in sources {
                if !self.is_online() {
                    break;
                }
                let current = self.library();
                if current
                    .entry_of(&game.id())
                    .is_none_or(|g| g.id() != entry.id())
                {
                    continue;
                }
                let mut scores = current.scores(&entry);
                scores.fill_missing(found);
                if !needed(src, scores) {
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                if !self.is_online() || queue.defer_auto(manual, &self.activity) {
                    self.save_scores(updates, deadlines, path).await;
                    return retry;
                }
                if !self
                    .score_sources(&game, igdb && self.settings.app().igdb)
                    .contains(&(src, key.clone()))
                {
                    continue;
                }
                let result = self.lookup_scores(&game, src).await;
                if !self.is_online() {
                    break;
                }
                deadlines.insert(key, deadline(unix_now(), &result));
                match result {
                    Ok(Some(mut extra)) => {
                        if scores.metacritic.is_some() {
                            extra.metacritic = None;
                        }
                        if scores.opencritic.is_some() {
                            extra.opencritic = None;
                        }
                        if scores.igdb.is_some() {
                            extra.igdb = None;
                        }
                        if !extra.is_empty() {
                            updates.push((game.id().key(), extra));
                            found.fill_missing(extra);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        retry = true;
                        tracing::debug!("Review lookup {src:?}: {e:#}");
                    }
                }
            }
            done += 1;
            if done.is_multiple_of(BATCH) || done == total {
                self.save_scores(std::mem::take(&mut updates), deadlines, path)
                    .await;
                if visible {
                    self.score_progress_changed((done < total).then_some((done, total)));
                }
            }
        }
        if !updates.is_empty() || (!done.is_multiple_of(BATCH) && done != total) {
            self.save_scores(updates, deadlines, path).await;
        }
        retry
    }

    async fn save_scores(
        &self,
        updates: Vec<(String, ReviewScores)>,
        deadlines: &Deadlines,
        path: &std::path::Path,
    ) {
        let b = self.clone();
        let deadlines = deadlines.clone();
        let path = path.to_owned();
        if let Err(e) = irori_core::task::spawn_blocking(move || {
            if b.store_facts.learn_scores_batch(updates) > 0 {
                b.rebuild_library();
            }
            if let Err(e) = json_store::write_compact(&path, &deadlines) {
                tracing::warn!("Saving score lookups: {e:#}");
            }
        })
        .await
        {
            tracing::warn!("Saving review scores: {e:?}");
        }
    }

    fn score_sources(&self, g: &GameInfo, igdb: bool) -> Vec<(Source, String)> {
        let mut sources = vec![];
        let key = g.id().key();
        let settings = self.settings.game(&g.id());
        let pc = g.runner() != Runner::Emulation;
        if pc {
            sources.push((Source::Wiki, format!("{key}:wiki:{}", g.title)));
            if let Some(id) = self.steam_link(g).app_id() {
                sources.push((Source::Steam(id), format!("{key}:steam:{id}")));
            }
            if self.settings.app().gamedb && settings.gamedb_id != "none" {
                sources.push((Source::GameDb, format!("{key}:db:{}", settings.gamedb_id)));
            }
        }
        if igdb && settings.igdb_id != "none" && (pc || !settings.igdb_id.is_empty()) {
            sources.push((Source::Igdb, format!("{key}:igdb:{}", settings.igdb_id)));
        }
        sources
    }

    async fn lookup_scores(
        &self,
        g: &GameInfo,
        source: Source,
    ) -> anyhow::Result<Option<ReviewScores>> {
        let critic = |rating: Option<u8>| ReviewScores {
            igdb: rating.and_then(ReviewScores::normalize),
            ..Default::default()
        };
        Ok(match source {
            Source::Wiki => {
                let gog = (g.runner() == Runner::Gog).then_some(g.app_name.as_str());
                wiki::pcgamingwiki::fetch(&wiki::clean_title(&g.title), gog)
                    .await?
                    .as_ref()
                    .map(scores_from_pcgamingwiki)
            }
            Source::Steam(app) => self.steam_review_scores(app).await?,
            Source::GameDb => self
                .gamedb_game(g)
                .await?
                .map(|record| critic(record.critic_rating)),
            Source::Igdb => self
                .igdb_game(g)
                .await?
                .map(|record| critic(record.critic_rating)),
        })
    }
}

#[cfg(test)]
mod tests;
