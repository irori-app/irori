use super::*;
use parking_lot::Mutex;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct OfflineLibrary {
    queue: Queue,
    wiki: AtomicUsize,
    wd: AtomicUsize,
    fail_batch: bool,
    steam_first: bool,
    steam_miss: bool,
    wd_mc: bool,
    batches: Mutex<Vec<Vec<igdb::Key>>>,
    events: Mutex<Vec<Source>>,
    steam: AtomicUsize,
    db: AtomicUsize,
    records: Mutex<HashMap<String, ReviewScores>>,
}

impl Snapshot for &OfflineLibrary {
    fn rating(&self, g: &GameInfo) -> Option<u8> {
        g.rating
    }
    fn scores(&self, g: &GameInfo) -> ReviewScores {
        g.scores
    }
}

impl Client for OfflineLibrary {
    fn queue(&self) -> &Queue {
        &self.queue
    }
    fn snapshot(&self) -> impl Snapshot {
        self
    }
    fn online(&self) -> bool {
        true
    }
    fn steam_first(&self) -> bool {
        self.steam_first
    }
    fn ready(&self) -> bool {
        true
    }
    fn notify(&self) {}
    fn current(
        &self,
        primary: &GameInfo,
        _: &GameInfo,
        _: Source,
        _: &str,
    ) -> Option<ReviewScores> {
        Some(primary.scores)
    }
    fn backoff(&self, _: &anyhow::Error) -> Option<u64> {
        Some(2300)
    }
    async fn prepare(&self, _: &History) {}
    async fn score_pass(&self, _: ScoreRequest, _: &mut History, _: &Path) {
        unreachable!()
    }
    async fn cached_review(&self, _: u32) -> Option<ReviewScores> {
        None
    }
    async fn wikidata(&self) -> anyhow::Result<wikidata::Index> {
        self.wd.fetch_add(1, Ordering::Relaxed);
        if self.wd_mc {
            return wikidata::Index::parse(br#"{"results":{"bindings":[{"item":{"value":"http://www.wikidata.org/entity/Q9"},"source":{"value":"mc"},"steam":{"value":"620"},"score":{"value":"86/100"}},{"item":{"value":"http://www.wikidata.org/entity/Q9"},"source":{"value":"oc"},"steam":{"value":"620"},"score":{"value":"91/100"}}]}}"#,unix_now());
        }
        wikidata::Index::parse(br#"{"results":{"bindings":[{"item":{"value":"http://www.wikidata.org/entity/Q9"},"source":{"value":"oc"},"steam":{"value":"620"},"score":{"value":"91/100"}}]}}"#,unix_now())
    }
    async fn igdb_batch(&self, keys: &[igdb::Key]) -> anyhow::Result<igdb::Results> {
        self.batches.lock().push(keys.to_vec());
        if self.fail_batch {
            anyhow::bail!("limited");
        }
        Ok(keys
            .iter()
            .filter(|k| **k != igdb::Key::Steam(99))
            .map(|k| {
                (
                    *k,
                    ReviewScores {
                        igdb: (*k != igdb::Key::Steam(98)).then_some(84),
                        ..Default::default()
                    },
                )
            })
            .collect())
    }
    async fn lookup_scores(&self, _: &GameInfo, source: Source, _: bool) -> Answer {
        self.events.lock().push(source);
        let mut scores = ReviewScores::default();
        match source {
            Source::Wiki => {
                self.wiki.fetch_add(1, Ordering::Relaxed);
                anyhow::bail!("blocked")
            }
            Source::Steam(_) => {
                self.steam.fetch_add(1, Ordering::Relaxed);
                if self.steam_miss {
                    return Ok(None);
                }
                scores.metacritic = Some(95);
            }
            Source::GameDb => {
                self.db.fetch_add(1, Ordering::Relaxed);
                scores.igdb = Some(88);
            }
            Source::Wikidata(_) | Source::IgdbBatch(_) => unreachable!(),
            Source::IgdbTitle(_) => scores.igdb = Some(82),
            Source::Igdb => panic!("GameDB already supplied the rating"),
        }
        Ok(Some(scores))
    }
    async fn save_scores(
        &self,
        updates: Vec<(String, ReviewScores)>,
        _: Option<Originals>,
        history: &History,
        path: &Path,
    ) {
        for (key, extra) in updates {
            self.records
                .lock()
                .entry(key)
                .or_default()
                .fill_missing(extra);
        }
        json_store::write_compact(path, history).unwrap();
    }
}

fn make_jobs(n: usize, direct: bool) -> Vec<ScoreJob> {
    (0..n)
        .map(|i| {
            let game = Arc::new(GameInfo {
                app_name: i.to_string(),
                runner: Some(irori_core::Runner::Legendary),
                ..Default::default()
            });
            let mut sources = vec![(game.clone(), Source::Wiki, format!("{i}:wiki"))];
            if direct {
                sources.push((game.clone(), Source::GameDb, format!("{i}:db")));
                sources.push((game.clone(), Source::Igdb, format!("{i}:igdb")));
                sources.push((game.clone(), Source::Steam(620), format!("{i}:steam")));
            }
            ScoreJob {
                entry: game,
                visible: true,
                sources,
            }
        })
        .collect()
}

#[tokio::test]
async fn blocked_wiki_stops_after_one_request_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.json");
    let b = OfflineLibrary::default();
    dispatch_scores(
        &b,
        make_jobs(1455, false),
        &mut History::default(),
        &path,
        None,
    )
    .await;
    let status = b.queue.summary();
    assert_eq!(
        (status.done, status.total, status.unchanged, status.errors),
        (1455, 1455, 1455, 1)
    );
    assert_eq!(status.paused_sources(), "PCGamingWiki");
    assert!(!status.running);
    let mut history = History::load(&path);
    assert!(history.paused(Host::Wiki, unix_now() + 2200));
    dispatch_scores(&b, make_jobs(1455, false), &mut history, &path, None).await;
    assert_eq!(b.wiki.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn direct_sources_continue_and_share_the_steam_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.json");
    let b = OfflineLibrary::default();
    dispatch_scores(
        &b,
        make_jobs(20, true),
        &mut History::default(),
        &path,
        None,
    )
    .await;
    assert_eq!(b.wiki.load(Ordering::Relaxed), 1);
    assert_eq!(b.steam.load(Ordering::Relaxed), 1);
    assert_eq!(b.db.load(Ordering::Relaxed), 20);
    let s = b.queue.summary();
    assert_eq!((s.done, s.found, s.unchanged, s.errors), (20, 20, 0, 1));
    let records = b.records.lock();
    assert_eq!(records.len(), 20);
    assert!(
        records
            .values()
            .all(|s| s.metacritic == Some(95) && s.igdb == Some(88) && s.opencritic.is_none())
    );
}

#[test]
fn transient_outage_requires_three_failures_then_a_single_probe() {
    let mut history = History::default();
    let mut fails = 0;
    let failed = Err(anyhow::anyhow!("unavailable"));
    for i in 1..=3 {
        assert_eq!(
            history.record(Host::Wiki, i.to_string(), 10, &failed, &mut fails, None),
            i == 3
        );
    }
    assert!(history.paused(Host::Wiki, 909));
    assert!(!history.paused(Host::Steam, 909));
    assert!(!history.paused(Host::Wiki, 910));
    assert_eq!(history.next_retry(1000, 10), Some(Duration::from_secs(1)));
    assert!(history.record(Host::Wiki, "probe".into(), 910, &failed, &mut 0, None));
    assert!(history.paused(Host::Wiki, 2709));
    assert!(!history.record(
        Host::Wiki,
        "probe".into(),
        2710,
        &Ok(None),
        &mut fails,
        None
    ));
    assert_eq!(fails, 0);
    assert!(!history.record(Host::Wiki, "new".into(), 2711, &failed, &mut fails, None));
}

#[test]
fn replay_ambiguous_v1_steam_hits_once_then_preserve_confirmed_misses() {
    let dir = tempfile::tempdir().unwrap();
    let now = unix_now();
    let path = dir.path().join("score-lookups-v2.json");
    let old = dir.path().join("score-lookups-v1.json");
    let steam = "steam:620:steam:620".to_string();
    let wiki = "steam:620:wiki:Portal 2".to_string();
    let old_data = Deadlines::from([(steam.clone(), now + MONTH), (wiki.clone(), now + MONTH)]);
    json_store::write_compact(&old, &old_data).unwrap();
    let mut h = History::load(&path);
    let deadlines = h.deadlines(now);
    assert!(deadlines.contains_key(&wiki));
    assert!(!deadlines.contains_key(&steam));
    h.record(
        Host::Steam,
        steam.clone(),
        now,
        &Ok(Some(ReviewScores::default())),
        &mut 0,
        None,
    );
    json_store::write_compact(&path, &h).unwrap();
    let mut reopened = History::load(&path);
    assert!(reopened.deadlines(now + MONTH - 1).contains_key(&steam));
    assert!(reopened.deadlines(now + MONTH).is_empty());
    assert_eq!(json_store::read::<Deadlines>(&old).unwrap(), Some(old_data));
}

#[test]
fn a_failed_recheck_keeps_the_last_good_answer_available_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("score-lookups-v2.json");
    let key = "steam:620:steam:620";
    let mut h = History::default();
    let saved = ReviewScores {
        metacritic: Some(95),
        ..Default::default()
    };
    h.record(Host::Steam, key.into(), 100, &Ok(Some(saved)), &mut 0, None);
    h.record(
        Host::Steam,
        key.into(),
        200,
        &Err(anyhow::anyhow!("timeout")),
        &mut 0,
        None,
    );
    json_store::write_compact(&path, &h).unwrap();
    let mut h = History::load(&path);
    assert!(h.deadlines(200 + RETRY).is_empty());
    assert_eq!(h.answer(key, 200 + RETRY), Some(saved));
    assert_eq!(h.answer(key, 100 + MONTH), None);
}

fn add_source(job: &mut ScoreJob, src: Source) {
    job.sources.push((
        job.entry.clone(),
        src,
        format!("{}:{src:?}", job.entry.app_name),
    ));
}

#[tokio::test]
async fn one_index_and_one_batch_finish_before_individual_fallbacks() {
    let d = tempfile::tempdir().unwrap();
    let b = OfflineLibrary::default();
    let mut jobs = make_jobs(25, true);
    for job in &mut jobs {
        add_source(
            job,
            Source::Wikidata(Identity {
                steam: Some(620),
                year: None,
                pin: None,
            }),
        );
        add_source(job, Source::IgdbBatch(igdb::Key::Steam(620)));
    }
    dispatch_scores(
        &b,
        jobs,
        &mut History::default(),
        &d.path().join("history"),
        None,
    )
    .await;
    assert_eq!(b.wd.load(Ordering::Relaxed), 1);
    assert_eq!(b.batches.lock().as_slice(), [vec![igdb::Key::Steam(620)]]);
    assert_eq!(b.events.lock().as_slice(), [Source::Steam(620)]);
    assert_eq!(b.queue.summary().done, 25);
    assert_eq!(b.records.lock().len(), 25);
    assert!(
        b.records
            .lock()
            .values()
            .all(|s| s.is_complete() && s.igdb == Some(84))
    );
}

#[tokio::test]
async fn batches_partition_ids_by_store_and_respect_size() {
    let d = tempfile::tempdir().unwrap();
    let b = OfflineLibrary::default();
    let mut jobs = make_jobs(1455, false);
    for (i, job) in jobs.iter_mut().enumerate() {
        job.sources.clear();
        let key = match i % 3 {
            0 => igdb::Key::Steam(1000 + i as u32),
            1 => igdb::Key::Gog(1000 + i as u64),
            _ => igdb::Key::Game(1000 + i as u64),
        };
        add_source(job, Source::IgdbBatch(key));
    }
    dispatch_scores(
        &b,
        jobs,
        &mut History::default(),
        &d.path().join("history"),
        None,
    )
    .await;
    let groups = b.batches.lock();
    assert_eq!(groups.len(), 9);
    for group in groups.iter() {
        assert!(group.len() <= igdb::BATCH_SIZE);
        assert!(group.iter().all(|k| k.source() == group[0].source()));
    }
    let report = b.queue.summary();
    assert_eq!((report.done, report.found, report.errors), (1455, 1455, 0));
}

#[tokio::test]
async fn rate_limit_is_one_error_and_does_not_block_direct_or_wiki_fallback() {
    let d = tempfile::tempdir().unwrap();
    let b = OfflineLibrary {
        fail_batch: true,
        ..Default::default()
    };
    let mut jobs = make_jobs(405, false);
    for (i, job) in jobs.iter_mut().enumerate() {
        add_source(job, Source::IgdbBatch(igdb::Key::Steam(i as u32 + 10)));
        add_source(job, Source::GameDb);
    }
    let mut history = History::default();
    dispatch_scores(&b, jobs, &mut history, &d.path().join("history"), None).await;
    assert!(history.paused(Host::Igdb, unix_now()));
    assert_eq!(b.batches.lock().len(), 1);
    assert_eq!(b.db.load(Ordering::Relaxed), 405);
    assert_eq!(b.wiki.load(Ordering::Relaxed), 1);
    assert_eq!(b.events.lock().first(), Some(&Source::GameDb));
    let report = b.queue.summary();
    assert_eq!((report.done, report.errors, report.found), (405, 2, 405));
}

#[tokio::test]
async fn title_fallback_only_for_missing_external_mapping() {
    let d = tempfile::tempdir().unwrap();
    let b = OfflineLibrary::default();
    let mut jobs = make_jobs(3, false);
    for (job, id) in jobs.iter_mut().zip([98, 99, 100]) {
        job.sources.clear();
        add_source(job, Source::IgdbBatch(igdb::Key::Steam(id)));
        add_source(job, Source::IgdbTitle(igdb::Key::Steam(id)));
    }
    dispatch_scores(
        &b,
        jobs,
        &mut History::default(),
        &d.path().join("history"),
        None,
    )
    .await;
    assert_eq!(
        b.events.lock().as_slice(),
        [Source::IgdbTitle(igdb::Key::Steam(99))]
    );
    assert_eq!(b.queue.summary().found, 2);
}

#[test]
fn disabled_igdb_or_manual_opt_out_never_schedule_a_batch() {
    let g = GameInfo {
        runner: Some(irori_core::Runner::Gog),
        app_name: "100".into(),
        ..Default::default()
    };
    for (pin, on) in [("", false), ("none", true), ("bad", true)] {
        assert!(
            !sources(&g, Some(123), None, "", &Default::default(), pin, on)
                .iter()
                .any(|(s, _)| s.host() == Host::Igdb)
        );
    }
    let pinned = sources(&g, Some(123), None, "", &Default::default(), "55", true);
    assert!(
        pinned
            .iter()
            .any(|(s, _)| *s == Source::IgdbBatch(igdb::Key::Game(55)))
    );
}

#[tokio::test]
async fn priority_resolves_metacritic_without_delaying_or_losing_opencritic() {
    for (steam_first, steam_miss, expected, calls) in [
        (false, false, 86, 0),
        (true, false, 95, 1),
        (true, true, 86, 1),
    ] {
        let d = tempfile::tempdir().unwrap();
        let b = OfflineLibrary {
            steam_first,
            steam_miss,
            wd_mc: true,
            ..Default::default()
        };
        let mut jobs = make_jobs(1, true);
        add_source(
            &mut jobs[0],
            Source::Wikidata(Identity {
                steam: Some(620),
                year: None,
                pin: None,
            }),
        );
        dispatch_scores(
            &b,
            jobs,
            &mut History::default(),
            &d.path().join("history"),
            None,
        )
        .await;
        assert_eq!(b.steam.load(Ordering::Relaxed), calls);
        assert_eq!(b.wiki.load(Ordering::Relaxed), 0);
        assert_eq!(b.queue.summary().found, 1);
        let s = *b.records.lock().values().next().unwrap();
        assert_eq!(
            (s.metacritic, s.opencritic, s.igdb),
            (Some(expected), Some(91), Some(88))
        );
    }
}

#[tokio::test]
async fn paused_steam_releases_wikidata_before_the_wiki() {
    let d = tempfile::tempdir().unwrap();
    let b = OfflineLibrary {
        steam_first: true,
        wd_mc: true,
        ..Default::default()
    };
    let mut jobs = make_jobs(1, true);
    add_source(
        &mut jobs[0],
        Source::Wikidata(Identity {
            steam: Some(620),
            year: None,
            pin: None,
        }),
    );
    let mut h = History::default();
    h.record(
        Host::Steam,
        "old".into(),
        unix_now(),
        &Err(anyhow::anyhow!("throttle")),
        &mut 0,
        Some(900),
    );
    dispatch_scores(&b, jobs, &mut h, &d.path().join("history"), None).await;
    assert_eq!(b.events.lock().as_slice(), [Source::GameDb]);
    assert!(b.records.lock().values().all(ReviewScores::is_complete));
}
