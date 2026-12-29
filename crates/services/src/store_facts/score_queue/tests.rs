use super::*;
use irori_reviews::{deadline, due, needed, visible_total};
#[tokio::test]
async fn hltb_rom_never_uses_pc_review_providers() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let g = GameInfo {
        runner: Some(Runner::Emulation),
        app_name: "nds-bleach".into(),
        ..Default::default()
    };
    assert!(backend.score_sources(&g, true).is_empty());
}
#[tokio::test]
async fn grouped_progress_matches_all_and_retains_secondary_sources() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let make = |runner, app: &str| {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: "Example".into(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let primary = make(Runner::Gog, "100");
    let copy = make(Runner::Steam, "123");
    let hidden = make(Runner::Gog, "200");
    backend.userdata.set_hidden(&hidden.id(), true);
    let library = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            groups: vec![vec![primary.id(), copy.id()].into()],
            entries: vec![primary, hidden],
            others: vec![copy],
        },
        HashMap::new(),
    );
    let jobs = backend.score_jobs(&library, false, false, &Deadlines::new(), 100);
    assert_eq!(jobs.len(), 2);
    assert_eq!(visible_total(&jobs), 1);
    let sources = &jobs.iter().find(|job| job.visible).unwrap().sources;
    assert_eq!(
        sources
            .iter()
            .filter(|(_, src, _)| *src == Source::Wiki)
            .count(),
        1
    );
    assert!(sources.iter().any(|(_, src, _)| *src == Source::Steam(123)));
}

#[test]
fn misses_expire_and_errors_retry() {
    let end = deadline(100, &Ok(Some(ReviewScores::default())));
    assert!(!due(Some(end), 100 + 29 * 86400, false));
    assert!(due(Some(end), 100 + 30 * 86400, false));
    assert!(due(Some(end), 101, true));
    assert!(deadline(100, &Err(anyhow::anyhow!("timeout"))) < end);
    assert!(deadline(100, &Ok(None)) < end);
}
#[test]
fn all_games_and_independent_sources() {
    let mut games: Vec<_> = (0..566).collect();
    games.sort_by_key(|i| priority(*i == 565, *i == 560));
    assert_eq!(games.len(), 566);
    assert_eq!(games.first(), Some(&565));
    assert_eq!(games.get(1), Some(&560));
    let mut s = ReviewScores {
        metacritic: Some(85),
        ..Default::default()
    };
    assert!(needed(Source::Wiki, s) && needed(Source::Igdb, s));
    assert!(!needed(Source::Steam(1), s));
    s.fill_missing(ReviewScores {
        metacritic: Some(88),
        igdb: Some(80),
        opencritic: Some(82),
    });
    assert_eq!(s.metacritic, Some(85));
    assert!(!needed(Source::Wiki, s) && !needed(Source::GameDb, s));
}

#[test]
fn automatic_score_batch_cannot_replace_a_known_rating() {
    crate::tests::isolate_paths();
    let store = super::super::StoreFactsService::load();
    let key = "steam:880000".to_owned();
    let original = ReviewScores {
        metacritic: Some(91),
        ..Default::default()
    };
    store.learn_scores_batch(vec![(key.clone(), original)]);
    store.learn_scores_batch(vec![(
        key.clone(),
        ReviewScores {
            metacritic: Some(80),
            igdb: Some(88),
            ..Default::default()
        },
    )]);
    let reopened = super::super::StoreFactsService::load();
    assert_eq!(
        reopened.known.read()[&key].scores,
        ReviewScores {
            igdb: Some(88),
            ..original
        }
    );
}

#[tokio::test]
async fn grouped_copies_retain_both_native_database_ids() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    b.settings.update_app(|s| s.gamedb = true);
    let g = |runner, app: &str| {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: "Same game".into(),
                ..Default::default()
            }
            .finalize(),
        )
    };
    let a = g(Runner::Gog, "220000");
    let copy = g(Runner::Steam, "220001");
    let lib = LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            groups: vec![vec![a.id(), copy.id()].into()],
            entries: vec![a],
            others: vec![copy],
        },
        HashMap::new(),
    );
    let jobs = b.score_jobs(&lib, false, false, &Deadlines::new(), 100);
    assert_eq!(
        jobs[0]
            .sources
            .iter()
            .filter(|(_, s, _)| *s == Source::GameDb)
            .count(),
        2
    );
}

#[tokio::test]
async fn recheck_preserves_other_fields_and_never_reverts_a_concurrent_edit() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let key = "steam:620".to_string();
    let old = ReviewScores {
        metacritic: Some(91),
        opencritic: Some(94),
        igdb: Some(88),
    };
    b.store_facts.learn_scores_batch(vec![(key.clone(), old)]);
    let saved = b.backup_scores().unwrap();
    let apply = |mc, igdb| {
        b.store_facts.merge_scores(
            vec![(
                key.clone(),
                ReviewScores {
                    metacritic: mc,
                    opencritic: None,
                    igdb,
                },
            )],
            Some(&saved),
        )
    };
    assert_eq!(apply(None, None), 0);
    assert_eq!(apply(Some(95), None), 1);
    assert_eq!(apply(Some(89), Some(90)), 1);
    let reopened = super::super::StoreFactsService::load();
    assert_eq!(
        reopened.known.read()[&key].scores,
        ReviewScores {
            metacritic: Some(95),
            opencritic: Some(94),
            igdb: Some(90)
        }
    );
    let backup: HashMap<String, super::super::Learned> =
        json_store::read(&Paths::get().cache.join("store-facts-before-recheck.json"))
            .unwrap()
            .unwrap();
    assert_eq!(backup[&key].scores, old);
}

#[test]
fn unreadable_facts_are_never_replaced_with_partial_results() {
    crate::tests::isolate_paths();
    let path = Paths::get().cache.join("store-facts.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let partial = br#"{"steam:620":{"scores":{"metacritic":95}}"#;
    std::fs::write(&path, partial).unwrap();
    let store = super::super::StoreFactsService::load();
    assert!(store.read_only);
    store.learn_scores_batch(vec![(
        "steam:620".into(),
        ReviewScores {
            igdb: Some(81),
            ..Default::default()
        },
    )]);
    assert_eq!(std::fs::read(path).unwrap(), partial);
}

#[tokio::test]
async fn restores_a_positive_result_even_after_the_facts_write_failed() {
    use irori_reviews::Host;
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    assert!(
        b.wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await
    );
    let g = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            title: "Portal 2".to_string(),
            app_name: "620".into(),
            ..Default::default()
        }
        .finalize(),
    );
    let mut h = History::default();
    let score = ReviewScores {
        metacritic: Some(95),
        ..Default::default()
    };
    let key = g.id().key();
    h.record(
        Host::Steam,
        format!("{key}:steam:620"),
        unix_now(),
        &Ok(Some(score)),
        &mut 0,
        None,
    );
    let cache = &Paths::get().cache;
    let blocked = cache.join("store-facts.json");
    std::fs::create_dir_all(&blocked).unwrap();
    let path = cache.join("score-lookups-v2.json");
    b.save_scores(vec![(key.clone(), score)], None, &h, &path)
        .await;
    assert!(blocked.is_dir());
    std::fs::remove_dir(&blocked).unwrap();
    drop(b);
    let restarted = Backend::start_for_tests(|_, _| vec![]).unwrap();
    assert!(
        restarted
            .wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await
    );
    *restarted.library.write() = Arc::new(LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![g],
            others: vec![],
            groups: vec![],
        },
        HashMap::new(),
    ));
    assert_eq!(restarted.recover_scores(&History::load(&path)).await, 1);
    assert_eq!(
        super::super::StoreFactsService::load().known.read()[&key].scores,
        score
    );
}

#[tokio::test]
async fn wikidata_switch_blocks_new_requests_and_rejects_in_flight_results() {
    crate::tests::isolate_paths();
    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    assert!(
        b.wait_until_stores_ready(std::time::Duration::from_secs(5))
            .await
    );
    let g = Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: "620".into(),
            title: "Portal 2".into(),
            ..Default::default()
        }
        .finalize(),
    );
    b.settings.update_app(|app| {
        app.wikidata = true;
        app.metadata_order = vec!["Steam".into(), "Wikidata".into()];
    });
    assert!(b.steam_first());
    *b.library.write() = Arc::new(LibrarySnapshot::new(
        1,
        crate::copies::Grouped {
            entries: vec![g.clone()],
            ..Default::default()
        },
        HashMap::new(),
    ));
    let (src, key) = b
        .score_sources(&g, false)
        .into_iter()
        .find(|(s, _)| matches!(s, Source::Wikidata(_)))
        .unwrap();
    assert!(b.current(&g, &g, src, &key).is_some());
    b.settings.update_app(|app| app.wikidata = false);
    assert!(b.current(&g, &g, src, &key).is_none());
    let remaining = b.score_sources(&g, false);
    assert!(
        !remaining
            .iter()
            .any(|(s, _)| matches!(s, Source::Wikidata(_)))
    );
    assert!(
        remaining
            .iter()
            .any(|(s, _)| matches!(s, Source::Steam(620)))
    );
}
