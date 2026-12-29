//! One in-flight operation per independent service. The coordinator alone
//! changes job completion counts, merges results and publishes snapshots.
use super::*;
use futures::stream::{FuturesUnordered, StreamExt};
use std::collections::VecDeque;
use tokio::time::Instant;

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
    task: Task,
    answer: Option<Answer>,
}

impl Task {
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
    async fn run(mut self, b: &impl Client, task: Task) -> Finished {
        let answer = self.fetch(b, &task).await;
        Finished {
            lane: self,
            task,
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
        let _igdb = if task.source == Source::Igdb {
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
}

impl Pass {
    fn new(queue: Vec<ScoreJob>, recheck: bool) -> (Self, Vec<Lane>) {
        let mut pass = Self::default();
        pass.report.total = visible_total(&queue);
        let mut lanes: HashMap<Host, Lane> = HashMap::new();
        let igdb_slot = Arc::new(tokio::sync::Mutex::new(()));
        for (index, job) in queue.into_iter().enumerate() {
            pass.jobs.push(Job {
                visible: job.visible,
                remaining: job.sources.len(),
                found: ReviewScores::default(),
            });
            // Keep a direct IGDB fallback behind GameDB for the same rating.
            let has_db = job.sources.iter().any(|(_, s, _)| *s == Source::GameDb);
            for (game, source, key) in job.sources {
                let host = if source == Source::Igdb && has_db {
                    Host::GameDb
                } else {
                    source.host()
                };
                lanes
                    .entry(host)
                    .or_insert_with(|| Lane {
                        igdb_slot: igdb_slot.clone(),
                        ..Default::default()
                    })
                    .pending
                    .push_back(Task {
                        index,
                        entry: job.entry.clone(),
                        game,
                        source,
                        key,
                        recheck,
                    });
            }
        }
        (pass, lanes.into_values().collect())
    }

    fn complete(&mut self, index: usize) {
        let Some(job) = self.jobs.get_mut(index) else {
            return;
        };
        job.remaining -= 1;
        if job.visible && job.remaining == 0 {
            self.report.done += 1;
            if job.found.is_empty() {
                self.report.unchanged += 1;
            }
        }
    }

    fn take(&mut self, lane: &mut Lane, b: &impl Client, history: &History) -> Option<Task> {
        let preferred = *b.queue().preferred.lock();
        if lane.preferred != preferred {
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
            if history.paused(task.source.host(), unix_now()) {
                self.report.pause(task.source.host());
            } else if let Some(mut current) = task.current(b) {
                current.fill_missing(job.found);
                if needed(task.source, current) {
                    return Some(task);
                }
            }
            self.complete(task.index);
        }
        None
    }

    fn accept(
        &mut self,
        b: &impl Client,
        history: &mut History,
        task: Task,
        result: Answer,
    ) -> bool {
        let Some(mut scores) = task.current(b) else {
            return false;
        };
        let Some(job) = self.jobs.get_mut(task.index) else {
            return false;
        };
        scores.fill_missing(job.found);
        let host = task.source.host();
        let stopped = history.record(
            host,
            task.key,
            unix_now(),
            &result,
            self.failures.entry(host).or_default(),
            result.as_ref().err().and_then(|e| b.backoff(e)),
        );
        self.dirty += 1;
        if stopped {
            self.report.pause(host);
        }
        match result {
            Ok(Some(extra)) => {
                let extra = missing_only(extra, scores);
                if !extra.is_empty() {
                    if job.visible && job.found.is_empty() {
                        self.report.found += 1;
                    }
                    self.updates.push((task.game.id().key(), extra));
                    job.found.fill_missing(extra);
                }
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
    let (mut pass, lanes) = Pass::new(jobs, original.is_some());
    let mut running = FuturesUnordered::new();
    for mut lane in lanes {
        if let Some(task) = pass.take(&mut lane, b, history) {
            running.push(lane.run(b, task));
        }
    }
    if pass.report.total != 0 && !running.is_empty() {
        b.publish_scores(pass.report, true);
    }
    let mut last_save = Instant::now();
    let mut last_ui = last_save;
    let mut first = true;
    while !running.is_empty() && b.online() {
        // Even if a slow provider stalls, persist results from the other lanes.
        let timer = last_save + Duration::from_secs(3);
        let next = tokio::select! {
            item=running.next()=>item,
            _=tokio::time::sleep_until(timer),if pass.dirty>0=>None,
        };
        let mut flush = next.is_none();
        if let Some(Finished {
            mut lane,
            task,
            answer,
        }) = next
        {
            let index = task.index;
            if let Some(result) = answer
                && (b.online() || result.is_ok())
            {
                flush |= pass.accept(b, history, task, result);
            }
            pass.complete(index);
            if b.online()
                && let Some(task) = pass.take(&mut lane, b, history)
            {
                running.push(lane.run(b, task));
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
        b.save_scores(pass.updates, original, history, path).await;
    }
    if pass.report.total != 0 {
        b.publish_scores(pass.report, false);
    }
}
