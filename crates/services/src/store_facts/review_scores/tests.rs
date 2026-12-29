use std::sync::atomic::{AtomicUsize, Ordering};

use irori_core::Runner;
use irori_core::net::NetworkMode;
use irori_core::{Paths, json_store};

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
        queue: Default::default(),
        writer: Default::default(),
        read_only: false,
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
