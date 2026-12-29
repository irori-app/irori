//! One event-driven review queue per library. Store adapters stay in services.
#![forbid(unsafe_code)]
mod cache;
mod dispatch;
mod history;
pub mod igdb;
mod provider;
mod sources;
pub mod wikidata;
pub use sources::{Identity, sources, steam_first};
pub mod title_match;
pub use cache::{ScoreFetchProgress, ScoreFetchReport, cached_steam_metacritic};
pub use dispatch::dispatch_scores;
pub use history::{History, Host};
use irori_core::{GameInfo, Paths, ReviewScores, json_store, util::unix_now};
pub use provider::{ScoreProvider, Snapshot};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// The adapter owns the library snapshot and network clients. The dispatcher
/// can be tested with a synthetic library and no sockets or account state.
pub trait Client: Sync {
    fn queue(&self) -> &Queue;
    fn snapshot(&self) -> impl Snapshot;
    fn online(&self) -> bool;
    fn ready(&self) -> bool;
    fn steam_first(&self) -> bool;
    fn notify(&self);
    fn current(
        &self,
        primary: &GameInfo,
        previous: &GameInfo,
        source: Source,
        key: &str,
    ) -> Option<ReviewScores>;
    fn backoff(&self, error: &anyhow::Error) -> Option<u64>;
    fn cached_review(&self, app: u32) -> impl Future<Output = Option<ReviewScores>> + Send;
    fn prepare(&self, history: &History) -> impl Future<Output = ()> + Send;
    fn score_pass(
        &self,
        request: ScoreRequest,
        history: &mut History,
        path: &Path,
    ) -> impl Future<Output = ()> + Send;
    fn wikidata(&self) -> impl Future<Output = anyhow::Result<wikidata::Index>> + Send {
        wikidata::load()
    }
    fn igdb_batch(
        &self,
        keys: &[igdb::Key],
    ) -> impl Future<Output = anyhow::Result<igdb::Results>> + Send;
    fn lookup_scores(
        &self,
        g: &GameInfo,
        source: Source,
        recheck: bool,
    ) -> impl Future<Output = Answer> + Send;
    fn save_scores(
        &self,
        updates: Vec<(String, ReviewScores)>,
        original: Option<Originals>,
        history: &History,
        path: &Path,
    ) -> impl Future<Output = ()> + Send;
    fn publish_scores(&self, mut report: ScoreQueueSummary, running: bool) {
        report.running = running;
        *self.queue().progress.lock() = report;
        self.notify();
    }
}

#[derive(Default)]
pub struct Queue {
    wake: tokio::sync::Notify,
    manual: AtomicBool,
    recheck: AtomicBool,
    preferred: parking_lot::Mutex<ScoreProvider>,
    progress: parking_lot::Mutex<ScoreQueueSummary>,
}

/// Only Revalidate can replace a previously learned provider score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreRequest {
    Automatic,
    Missing,
    Revalidate,
    Prefer(ScoreProvider),
}

impl From<bool> for ScoreRequest {
    fn from(manual: bool) -> Self {
        if manual {
            Self::Missing
        } else {
            Self::Automatic
        }
    }
}

pub type Originals = Arc<HashMap<String, ReviewScores>>;

#[derive(Debug, Clone, Copy, Default)]
pub struct ScoreQueueSummary {
    pub running: bool,
    pub total: usize,
    pub done: usize,
    pub found: usize,
    pub errors: usize,
    pub unchanged: usize,
    pub paused: [Option<&'static str>; 5],
}

impl ScoreQueueSummary {
    pub fn paused_sources(&self) -> String {
        self.paused
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn pause(&mut self, host: Host) {
        match host {
            Host::Steam => self.paused[0] = Some("Steam"),
            Host::GameDb => self.paused[1] = Some("GameDB"),
            Host::Igdb => self.paused[2] = Some("IGDB"),
            Host::Wikidata => self.paused[4] = Some("Wikidata"),
            Host::Wiki => self.paused[3] = Some("PCGamingWiki"),
        }
    }
}

// Each endpoint has its own deadline. A missing wiki field must not suppress
// the corresponding direct store or IGDB lookup.
pub type Deadlines = HashMap<String, u64>;
pub const MONTH: u64 = 30 * 86400;
pub const RETRY: u64 = 900;
const BATCH: usize = 32;
pub type Answer = anyhow::Result<Option<ReviewScores>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Wikidata(Identity),
    IgdbBatch(igdb::Key),
    IgdbTitle(igdb::Key),
    Wiki,
    Steam(u32),
    GameDb,
    Igdb,
}

pub fn needed(source: Source, s: ReviewScores) -> bool {
    match source {
        Source::Wikidata(_) => s.metacritic.is_none() || s.opencritic.is_none(),
        Source::Wiki => !s.is_complete(),
        Source::Steam(_) => s.metacritic.is_none(),
        Source::GameDb | Source::Igdb | Source::IgdbTitle(_) | Source::IgdbBatch(_) => {
            s.igdb.is_none()
        }
    }
}

pub fn missing_only(mut extra: ReviewScores, current: ReviewScores) -> ReviewScores {
    if current.metacritic.is_some() {
        extra.metacritic = None;
    }
    if current.opencritic.is_some() {
        extra.opencritic = None;
    }
    if current.igdb.is_some() {
        extra.igdb = None;
    }
    extra
}

pub fn due(until: Option<u64>, now: u64, manual: bool) -> bool {
    manual || until.is_none_or(|d| d <= now)
}

pub fn priority(installed: bool, recent: bool) -> (bool, bool, bool) {
    (!(installed || recent), !installed, !recent)
}

pub fn deadline(now: u64, result: &anyhow::Result<Option<ReviewScores>>) -> u64 {
    now.saturating_add(match result {
        Ok(Some(_)) => MONTH,
        Ok(None) => 86400, // no reliable match, not a confirmed missing rating
        Err(_) => RETRY,
    })
}

pub struct ScoreJob {
    pub entry: Arc<GameInfo>,
    pub visible: bool,
    pub sources: Vec<(Arc<GameInfo>, Source, String)>,
}

pub fn visible_total(jobs: &[ScoreJob]) -> usize {
    jobs.iter().filter(|job| job.visible).count()
}

impl Queue {
    pub fn summary(&self) -> ScoreQueueSummary {
        *self.progress.lock()
    }
    pub fn request(&self, request: ScoreRequest) {
        match request {
            ScoreRequest::Prefer(provider) => {
                *self.preferred.lock() = provider;
                return;
            }
            ScoreRequest::Automatic => {}
            ScoreRequest::Missing => self.manual.store(true, Ordering::Release),
            ScoreRequest::Revalidate => self.recheck.store(true, Ordering::Release),
        }
        self.wake.notify_one();
    }
}
pub async fn run(b: &impl Client) {
    if b.ready() {
        b.queue().request(ScoreRequest::Automatic);
    }
    let path = Paths::get().cache.join("score-lookups-v2.json");
    let read = path.clone();
    let mut history = irori_core::task::spawn_blocking(move || History::load(&read))
        .await
        .unwrap_or_default();
    let queue = b.queue();
    let mut retry = None;
    loop {
        if let Some(wait) = retry {
            tokio::select! {
                _=queue.wake.notified()=>{},
                _=tokio::time::sleep(wait)=>{},
            }
        } else {
            queue.wake.notified().await;
        }
        retry = None;
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !b.ready() {
            continue;
        }
        b.prepare(&history).await;
        if !b.online() {
            continue;
        }
        let manual = queue.manual.swap(false, Ordering::AcqRel);
        let request = if queue.recheck.swap(false, Ordering::AcqRel) {
            ScoreRequest::Revalidate
        } else {
            manual.into()
        };
        let started = unix_now();
        b.score_pass(request, &mut history, &path).await;
        if b.online() {
            retry = history.next_retry(unix_now(), started);
        }
    }
}
pub fn collect_sources<'a>(
    games: impl Iterator<Item = &'a Arc<GameInfo>>,
    scores: ReviewScores,
    request: ScoreRequest,
    deadlines: &Deadlines,
    now: u64,
    sources_for: impl Fn(&GameInfo) -> Vec<(Source, String)>,
) -> Vec<(Arc<GameInfo>, Source, String)> {
    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for game in games {
        let prefix = game.id().key();
        let mut batch_due = false;
        for (src, key) in sources_for(game) {
            if matches!(src, Source::IgdbTitle(_)) && !batch_due {
                continue;
            }
            // Store-specific IDs remain distinct. Only coalesce equivalent
            // requests within this group, never unrelated games by title.
            let signature = match src {
                Source::Steam(_) | Source::Wiki => {
                    key.strip_prefix(&prefix).unwrap_or(&key).to_lowercase()
                }
                // Automatic searches have an empty pin but different native IDs.
                Source::GameDb
                | Source::Igdb
                | Source::IgdbTitle(_)
                | Source::IgdbBatch(_)
                | Source::Wikidata(_) => key.clone(),
            };
            if needed(src, scores)
                && seen.insert(signature)
                && due(
                    deadlines.get(&key).copied(),
                    now,
                    request != ScoreRequest::Automatic,
                )
            {
                batch_due |= matches!(src, Source::IgdbBatch(_));
                sources.push((game.clone(), src, key));
            }
        }
    }
    sources.sort_by_key(|(_, src, _)| matches!(src, Source::Igdb | Source::IgdbTitle(_)));
    sources
}

#[cfg(test)]
mod tests;
