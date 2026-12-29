//! One in-flight operation per independent service. The coordinator alone
//! changes job completion counts, merges results and publishes snapshots.
use super::*;
use futures::stream::{FuturesUnordered, StreamExt};
use std::collections::VecDeque;
use tokio::time::Instant;

#[derive(Clone)]
struct Task {
    index: usize,
    entry: Arc<GameInfo>,
    game: Arc<GameInfo>,
    source: Source,
    key: String,
    recheck: bool,
}

struct Job {
    visible: bool,
    remaining: usize,
    found: ReviewScores,
    last: Vec<Task>,
    steam_pending: usize,
    // Keep OpenCritic immediate even when Steam has priority for Metacritic.
    fallback: Option<(Task, u8)>,
}

#[derive(Default)]
struct Lane {
    pending: VecDeque<Task>,
    next: Option<Instant>,
    preferred: ScoreProvider,
    // A fallback behind GameDB and a direct IGDB-only job share one HTTP slot.
    igdb_slot: Arc<tokio::sync::Mutex<()>>,
    // Scoped to this pass. Several ungrouped copies can link to one Steam app.
    steam: HashMap<u32, Option<ReviewScores>>,
}

struct Finished {
    lane: Lane,
    tasks: Vec<Task>,
    answer: Option<anyhow::Result<Vec<Option<ReviewScores>>>>,
}

impl Job {
    fn add(
        &mut self,
        report: &mut ScoreQueueSummary,
        updates: &mut Vec<(String, ReviewScores)>,
        task: &Task,
        extra: ReviewScores,
    ) {
        if extra.is_empty() {
            return;
        }
        if self.visible && self.found.is_empty() {
            report.found += 1;
        }
        updates.push((task.game.id().key(), extra));
        self.found.fill_missing(extra);
    }
}

impl Task {
    fn igdb_key(&self) -> Option<igdb::Key> {
        if let Source::IgdbBatch(key) = self.source {
            Some(key)
        } else {
            None
        }
    }

    fn current(&self, b: &impl Client) -> Option<ReviewScores> {
        let scores = b.current(&self.entry, &self.game, self.source, &self.key)?;
        Some(if self.recheck {
            ReviewScores::default()
        } else {
            scores
        })
    }
}

impl Lane {
    async fn run(mut self, b: &impl Client, tasks: Vec<Task>) -> Finished {
        let answer = match tasks.first().map(|t| t.source) {
            Some(Source::Wikidata(_)) => Some(b.wikidata().await.map(|index| {
                tasks
                    .iter()
                    .map(|t| match t.source {
                        Source::Wikidata(id) => index.lookup(&t.game, id.steam, id.year, id.pin),
                        _ => None,
                    })
                    .collect()
            })),
            Some(Source::IgdbBatch(_)) => {
                let keys: Vec<_> = tasks.iter().filter_map(Task::igdb_key).collect();
                let mut distinct = keys.clone();
                distinct.sort_unstable();
                distinct.dedup();
                Some(
                    b.igdb_batch(&distinct)
                        .await
                        .map(|map| keys.iter().map(|k| map.get(k).copied()).collect()),
                )
            }
            _ => match tasks.first() {
                Some(task) => self.fetch(b, task).await.map(|res| res.map(|v| vec![v])),
                None => None,
            },
        };
        Finished {
            lane: self,
            tasks,
            answer,
        }
    }

    async fn fetch(&mut self, b: &impl Client, task: &Task) -> Option<Answer> {
        if let Source::Steam(app) = task.source {
            if let Some(prev) = self.steam.get(&app) {
                return Some(Ok(*prev));
            }
            if !task.recheck
                && let Some(scores) = b.cached_review(app).await
            {
                self.steam.insert(app, Some(scores));
                return Some(Ok(Some(scores)));
            }
        }
        // GameDB and IGDB already pace individual HTTP calls after local reads.
        // For the others, space request starts, not completions.
        if matches!(task.source, Source::Steam(_) | Source::Wiki) {
            if let Some(next) = self.next
                && next > Instant::now()
            {
                tokio::time::sleep_until(next).await;
            }
            self.next = Some(Instant::now() + Duration::from_millis(500));
        }
        let _igdb = if matches!(task.source, Source::Igdb | Source::IgdbTitle(_)) {
            Some(self.igdb_slot.lock().await)
        } else {
            None
        };
        if !b.online() || !needed(task.source, task.current(b)?) {
            return None;
        }
        let answer = b.lookup_scores(&task.game, task.source, task.recheck).await;
        if let (Source::Steam(app), Ok(found)) = (task.source, &answer) {
            self.steam.insert(app, *found);
        }
        Some(answer)
    }
}

#[derive(Default)]
struct Pass {
    jobs: Vec<Job>,
    updates: Vec<(String, ReviewScores)>,
    failures: HashMap<Host, u8>,
    report: ScoreQueueSummary,
    dirty: usize,
    ready: VecDeque<Task>,
    unmapped: HashSet<igdb::Key>,
}

impl Pass {
    fn new(queue: Vec<ScoreJob>, recheck: bool, steam_first: bool) -> (Self, [Vec<Lane>; 2]) {
        let mut pass = Self::default();
        pass.report.total = visible_total(&queue);
        let mut lanes: [HashMap<Host, Lane>; 2] = Default::default();
        let igdb_slot = Arc::new(tokio::sync::Mutex::new(()));
        for (index, job) in queue.into_iter().enumerate() {
            let mut progress = Job {
                visible: job.visible,
                remaining: job.sources.len(),
                found: ReviewScores::default(),
                last: Vec::new(),
                steam_pending: 0,
                fallback: None,
            };
            // Keep a direct IGDB fallback behind GameDB for the same rating.
            let has_db = job.sources.iter().any(|(_, s, _)| *s == Source::GameDb);
            for (game, source, key) in job.sources {
                let host = if matches!(source, Source::Igdb | Source::IgdbTitle(_)) && has_db {
                    Host::GameDb
                } else {
                    source.host()
                };
                if steam_first && matches!(source, Source::Steam(_)) {
                    progress.steam_pending += 1;
                }
                let task = Task {
                    index,
                    entry: job.entry.clone(),
                    game,
                    source,
                    key,
                    recheck,
                };
                let phase = match source {
                    Source::Wikidata(_) | Source::IgdbBatch(_) => &mut lanes[0],
                    Source::Wiki => {
                        progress.last.push(task);
                        continue;
                    }
                    _ => &mut lanes[1],
                };
                phase
                    .entry(host)
                    .or_insert_with(|| Lane {
                        igdb_slot: igdb_slot.clone(),
                        ..Default::default()
                    })
                    .pending
                    .push_back(task);
            }
            if progress.remaining == progress.last.len() {
                pass.ready.extend(progress.last.drain(..));
            }
            pass.jobs.push(progress);
        }
        if let Some(igdb) = lanes[0].get_mut(&Host::Igdb) {
            igdb.pending.make_contiguous().sort_by_key(Task::igdb_key);
        }
        (pass, lanes.map(|phase| phase.into_values().collect()))
    }

    fn complete(&mut self, b: &impl Client, task: &Task) {
        let Some(job) = self.jobs.get_mut(task.index) else {
            return;
        };
        job.remaining -= 1;
        if matches!(task.source, Source::Steam(_)) && job.steam_pending > 0 {
            job.steam_pending -= 1;
            if job.steam_pending == 0
                && job.found.metacritic.is_none()
                && let Some((wd, score)) = job.fallback.take()
                && wd.current(b).is_some_and(|s| s.metacritic.is_none())
            {
                let extra = ReviewScores {
                    metacritic: Some(score),
                    ..Default::default()
                };
                job.add(&mut self.report, &mut self.updates, &wd, extra);
                self.dirty += 1;
            }
        }
        if job.remaining == job.last.len() {
            self.ready.extend(job.last.drain(..));
        }
        if job.visible && job.remaining == 0 {
            self.report.done += 1;
            if job.found.is_empty() {
                self.report.unchanged += 1;
            }
        }
    }

    fn take(&mut self, lane: &mut Lane, b: &impl Client, history: &History) -> Option<Task> {
        let preferred = *b.queue().preferred.lock();
        if lane.preferred != preferred
            && lane.pending.front().is_none_or(|t| t.igdb_key().is_none())
        {
            lane.preferred = preferred;
            let library = b.snapshot();
            lane.pending.make_contiguous().sort_by_cached_key(|t| {
                (
                    self.jobs.get(t.index).is_none_or(|job| !job.visible),
                    preferred.score_in(&library, &t.entry).is_some(),
                    t.index,
                )
            });
        }
        while let Some(task) = lane.pending.pop_front() {
            let job = self.jobs.get(task.index)?;
            // Only an absent mapping permits the old title fallback. A
            // known but unrated game must never inherit a namesake's score.
            if let Source::IgdbTitle(id) = task.source
                && !self.unmapped.contains(&id)
            {
                self.complete(b, &task);
                continue;
            }
            if history.paused(task.source.host(), unix_now()) {
                self.report.pause(task.source.host());
            } else if let Some(mut current) = task.current(b) {
                current.fill_missing(job.found);
                if needed(task.source, current) {
                    return Some(task);
                }
            }
            self.complete(b, &task);
        }
        None
    }

    fn take_request(
        &mut self,
        lane: &mut Lane,
        b: &impl Client,
        history: &History,
    ) -> Option<Vec<Task>> {
        let task = self.take(lane, b, history)?;
        let source = task.source;
        let mut tasks = vec![task];
        if let Source::IgdbBatch(first) = source {
            // Group by store and ID. Repeated IDs consume one query slot but
            // each copy still has its own validity check and history key.
            let mut keys = HashSet::from([first]);
            while let Some(next) = self.take(lane, b, history) {
                if let Some(key) = next.igdb_key()
                    && key.source() == first.source()
                    && (keys.len() < igdb::BATCH_SIZE || keys.contains(&key))
                {
                    keys.insert(key);
                    tasks.push(next);
                } else {
                    lane.pending.push_front(next);
                    break;
                }
            }
        } else if matches!(source, Source::Wikidata(_)) {
            while let Some(next) = self.take(lane, b, history) {
                tasks.push(next);
            }
        }
        Some(tasks)
    }

    fn finish(
        &mut self,
        b: &impl Client,
        history: &mut History,
        tasks: Vec<Task>,
        result: Option<anyhow::Result<Vec<Option<ReviewScores>>>>,
    ) -> bool {
        let mut flush = tasks.len() > 1;
        let mut answers = match result {
            Some(Ok(scores)) => scores.into_iter().map(Ok).collect::<VecDeque<_>>(),
            // Only one HTTP request failed, however many games it covered.
            Some(Err(e)) if b.online() => VecDeque::from([Err(e)]),
            _ => VecDeque::new(),
        };
        for task in tasks {
            if let Some(answer) = answers.pop_front() {
                flush |= self.accept(b, history, &task, answer);
            }
            self.complete(b, &task);
        }
        flush
    }

    fn accept(
        &mut self,
        b: &impl Client,
        history: &mut History,
        task: &Task,
        result: Answer,
    ) -> bool {
        let Some(mut scores) = task.current(b) else {
            return false;
        };
        let Some(job) = self.jobs.get_mut(task.index) else {
            return false;
        };
        scores.fill_missing(job.found);
        if let Source::IgdbBatch(key) = task.source
            && matches!(result, Ok(None))
        {
            self.unmapped.insert(key);
        }
        let host = task.source.host();
        let stopped = history.record(
            host,
            task.key.clone(),
            unix_now(),
            &result,
            self.failures.entry(host).or_default(),
            result.as_ref().err().and_then(|e| {
                b.backoff(e)
                    .or_else(|| (host == Host::Wikidata).then_some(RETRY))
            }),
        );
        self.dirty += 1;
        if stopped {
            self.report.pause(host);
        }
        match result {
            Ok(Some(extra)) => {
                let mut extra = missing_only(extra, scores);
                if job.steam_pending > 0
                    && matches!(task.source, Source::Wikidata(_))
                    && let Some(score) = extra.metacritic.take()
                    && job.fallback.is_none()
                {
                    job.fallback = Some((task.clone(), score));
                }
                job.add(&mut self.report, &mut self.updates, task, extra);
            }
            Ok(None) => {}
            Err(_) => {
                if job.visible {
                    self.report.errors += 1;
                }
            }
        }
        stopped
    }
}

pub async fn dispatch_scores(
    b: &impl Client,
    jobs: Vec<ScoreJob>,
    history: &mut History,
    path: &std::path::Path,
    original: Option<Originals>,
) {
    let (mut pass, phases) = Pass::new(jobs, original.is_some(), b.steam_first());
    if pass.report.total != 0 {
        b.publish_scores(pass.report, true);
    }
    // PCGamingWiki is released per game, so a slow unrelated title does
    // not stall every fallback. All bulk lookups precede individual HTTP.
    for (phase, lanes) in phases.into_iter().enumerate() {
        if !b.online() {
            break;
        }
        run_phase(
            &mut pass,
            lanes,
            b,
            history,
            path,
            original.clone(),
            phase == 1,
        )
        .await;
    }
    if pass.report.total != 0 {
        b.publish_scores(pass.report, false);
    }
}

async fn run_phase(
    pass: &mut Pass,
    lanes: Vec<Lane>,
    b: &impl Client,
    history: &mut History,
    path: &Path,
    original: Option<Originals>,
    allow_wiki: bool,
) {
    let mut wiki = allow_wiki.then(Lane::default);
    let mut running = FuturesUnordered::new();
    for mut lane in lanes {
        if let Some(task) = pass.take_request(&mut lane, b, history) {
            running.push(lane.run(b, task));
        }
    }

    let mut last_save = Instant::now();
    let mut last_ui = last_save;
    let mut first = true;
    while b.online() {
        if !pass.ready.is_empty()
            && let Some(mut lane) = wiki.take()
        {
            lane.pending.append(&mut pass.ready);
            if let Some(request) = pass.take_request(&mut lane, b, history) {
                running.push(lane.run(b, request));
            } else {
                wiki = Some(lane);
            }
        }
        if running.is_empty() {
            break;
        }
        // Even if a slow provider stalls, persist results from the other lanes.
        let timer = last_save + Duration::from_secs(3);
        let next = tokio::select! {
            item=running.next()=>item,
            _=tokio::time::sleep_until(timer),if pass.dirty>0=>None,
        };
        let mut flush = next.is_none();
        if let Some(Finished {
            mut lane,
            tasks,
            answer,
        }) = next
        {
            let is_wiki = tasks.first().is_some_and(|t| t.source == Source::Wiki);
            flush |= pass.finish(b, history, tasks, answer);
            if is_wiki {
                lane.pending.append(&mut pass.ready);
            }
            if b.online()
                && let Some(task) = pass.take_request(&mut lane, b, history)
            {
                running.push(lane.run(b, task));
            } else if is_wiki {
                wiki = Some(lane);
            }
        }
        if first && !pass.updates.is_empty() {
            flush = true;
            first = false;
        }
        if pass.dirty > 0 && (flush || pass.dirty >= BATCH || running.is_empty()) {
            b.save_scores(
                std::mem::take(&mut pass.updates),
                original.clone(),
                history,
                path,
            )
            .await;
            pass.dirty = 0;
            last_save = Instant::now();
        }
        if pass.report.total != 0 && (flush || last_ui.elapsed() >= Duration::from_millis(300)) {
            b.publish_scores(pass.report, true);
            last_ui = Instant::now();
        }
    }
    if pass.dirty > 0 {
        b.save_scores(std::mem::take(&mut pass.updates), original, history, path)
            .await;
        pass.dirty = 0;
    }
}
