use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_test_server::{Resp, TestServer};

use super::*;

#[test]
fn converts_system_libretro_names_to_safe_repo_names() {
    assert_eq!(
        repo_name("Nintendo - Game Boy").as_deref(),
        Some("Nintendo_-_Game_Boy")
    );
    assert_eq!(
        repo_name("Sega - Mega-CD - Sega CD").as_deref(),
        Some("Sega_-_Mega-CD_-_Sega_CD")
    );
    assert_eq!(repo_name("MAME").as_deref(), Some("MAME"));
    assert_eq!(repo_name("  "), None);
    assert_eq!(repo_name("../escape"), None);
    assert_eq!(repo_name("a/b"), None);
}

#[test]
fn fuzzy_search_finds_pokemon_yellow_and_ranks_clean_usa_before_beta_and_japan() {
    let index = SystemThumbIndex {
        repo: "Nintendo_-_Game_Boy".into(),
        etag: None,
        fetched_at: 100,
        entries: vec![
            ThumbEntry {
                stem: "Pokemon - Yellow Version - Special Pikachu Edition (USA, Europe) (1999-02-03) (Beta)".into(),
                flags: FLAG_BOXART | FLAG_TITLE,
            },
            ThumbEntry {
                stem: "Pokemon - Yellow Version - Special Pikachu Edition (Japan)".into(),
                flags: FLAG_BOXART | FLAG_SNAP,
            },
            ThumbEntry {
                stem: "Pokemon - Yellow Version - Special Pikachu Edition (USA, Europe) (CGB+SGB Enhanced)".into(),
                flags: FLAG_BOXART | FLAG_SNAP | FLAG_LOGO,
            },
            ThumbEntry {
                stem: "Legend of Zelda, The - Link's Awakening (USA, Europe)".into(),
                flags: FLAG_BOXART | FLAG_SNAP,
            },
        ],
    };

    let hits = index.search("Pokemon Yellow", DEFAULT_RAW_BASE, 10);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].region.as_deref(), Some("USA, Europe"));
    assert_eq!(
        hits[0].display_title,
        "Pokemon - Yellow Version - Special Pikachu Edition"
    );
    assert!(
        hits[0]
            .boxart_url
            .as_deref()
            .is_some_and(|u| u.contains("/Named_Boxarts/Pokemon%20-%20Yellow%20Version"))
    );
    assert!(
        hits[0]
            .banner_url
            .as_deref()
            .is_some_and(|u| u.contains("/Named_Snaps/"))
    );
    assert!(
        hits[0]
            .logo_url
            .as_deref()
            .is_some_and(|u| u.contains("/Named_Logos/"))
    );
    assert_eq!(hits[1].region.as_deref(), Some("Japan"));

    let zelda = index.search("zelda awakening", DEFAULT_RAW_BASE, 5);
    assert_eq!(zelda.len(), 1);
    assert_eq!(
        zelda[0].display_title,
        "The Legend of Zelda - Link's Awakening"
    );
}

#[tokio::test]
async fn caches_tree_on_disk_and_revalidates_with_etag() {
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let server = TestServer::start(move |req| {
        counted.fetch_add(1, Ordering::SeqCst);
        if req.header("If-None-Match") == Some("\"tree-v1\"") {
            return Resp::status(304);
        }
        Resp {
            status: 200,
            headers: vec![
                ("ETag".into(), "\"tree-v1\"".into()),
                ("Content-Type".into(), "application/json".into()),
            ],
            body: serde_json::to_vec(&serde_json::json!({
                "truncated": false,
                "tree": [
                    {"path": "Named_Boxarts/Super Mario World (USA).png", "type": "blob"},
                    {"path": "Named_Snaps/Super Mario World (USA).png", "type": "blob"},
                    {"path": "Named_Logos/Super Mario World (USA).png", "type": "blob"},
                    {"path": "README.md", "type": "blob"}
                ]
            }))
            .unwrap(),
            ..Default::default()
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let endpoints = Endpoints {
        api_base: server.base(),
        raw_base: "https://raw.githubusercontent.com".into(),
    };

    let found = search_with_endpoints(
        &endpoints,
        dir.path(),
        "Nintendo - Super Nintendo Entertainment System",
        "super mario world",
        5,
    )
    .await
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].display_title, "Super Mario World");
    assert_eq!(found[0].region.as_deref(), Some("USA"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Fresh cache: zero extra HTTP requests.
    let again = search_with_endpoints(
        &endpoints,
        dir.path(),
        "Nintendo - Super Nintendo Entertainment System",
        "mario",
        5,
    )
    .await
    .unwrap();
    assert_eq!(again.len(), 1);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Expire the disk cache and verify 304 Not Modified keeps the entries.
    let path = cache_path(dir.path(), "Nintendo_-_Super_Nintendo_Entertainment_System");
    let mut cached: SystemThumbIndex =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    cached.fetched_at = 1;
    std::fs::write(&path, serde_json::to_vec(&cached).unwrap()).unwrap();

    let revalidated = search_with_endpoints(
        &endpoints,
        dir.path(),
        "Nintendo - Super Nintendo Entertainment System",
        "mario",
        5,
    )
    .await
    .unwrap();
    assert_eq!(revalidated.len(), 1);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn falls_back_to_stale_cache_when_upstream_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = cache_path(dir.path(), "Nintendo_-_Game_Boy");
    let stale = SystemThumbIndex {
        repo: "Nintendo_-_Game_Boy".into(),
        etag: Some("\"old\"".into()),
        fetched_at: 1,
        entries: vec![ThumbEntry {
            stem: "Tetris (World)".into(),
            flags: FLAG_BOXART,
        }],
    };
    std::fs::write(&path, serde_json::to_vec(&stale).unwrap()).unwrap();

    let server = TestServer::start(|_| Resp::status(403));
    let endpoints = Endpoints {
        api_base: server.base(),
        raw_base: "https://raw.githubusercontent.com".into(),
    };
    let found = search_with_endpoints(&endpoints, dir.path(), "Nintendo - Game Boy", "tetris", 5)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].display_title, "Tetris");
}

#[tokio::test]
async fn truncated_tree_falls_back_to_boxarts_subtree() {
    let server = TestServer::start(|req| {
        if req.path.contains("master:Named_Boxarts") {
            Resp::json(serde_json::json!({
                "truncated": false,
                "tree": [
                    {"path": "Metal Slug (World).png", "type": "blob"}
                ]
            }))
        } else {
            Resp::json(serde_json::json!({
                "truncated": true,
                "tree": []
            }))
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let endpoints = Endpoints {
        api_base: server.base(),
        raw_base: "https://raw.githubusercontent.com".into(),
    };
    let found = search_with_endpoints(&endpoints, dir.path(), "MAME", "metal slug", 5)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].display_title, "Metal Slug");
    assert!(found[0].boxart_url.is_some());
}

#[tokio::test]
async fn github_tree_fetch_respects_shared_budget_and_records_headers() {
    use irori_core_io::github_releases::{self, Budget, CheckState, RESERVE, rate_limited};
    use std::sync::OnceLock;

    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
    let root = ROOT.get_or_init(|| tempfile::tempdir().unwrap());
    irori_core::Paths::init(irori_core::Paths::under(root.path()));

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let reset = irori_core::util::unix_now() + 1800;
    let server = TestServer::start(move |_| {
        hits_c.fetch_add(1, Ordering::SeqCst);
        Resp {
            status: 200,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("x-ratelimit-limit".into(), "60".into()),
                ("x-ratelimit-remaining".into(), "42".into()),
                ("x-ratelimit-reset".into(), reset.to_string()),
            ],
            body: serde_json::to_vec(&serde_json::json!({
                "truncated": false,
                "tree": [{"path": "Named_Boxarts/Doom (USA).png", "type": "blob"}]
            }))
            .unwrap(),
            ..Default::default()
        }
    });

    // When remaining is below RESERVE, automatic Libretro tree fetch fails fast
    // without making any network call.
    github_releases::write_state(&CheckState {
        github: Some(Budget {
            limit: 60,
            remaining: RESERVE - 1,
            reset,
        }),
        ..Default::default()
    });
    let err = fetch_tree(&server.base(), "MAME", None, true)
        .await
        .err()
        .expect("should refuse below RESERVE");
    assert!(rate_limited(&err).is_some());
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // With healthy budget, fetch succeeds and records the returned rate-limit headers.
    github_releases::write_state(&CheckState::default());
    let fetched = fetch_tree(&server.base(), "MAME", None, true)
        .await
        .unwrap();
    assert!(matches!(fetched, FetchResult::Updated { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        github_releases::read_state().github.map(|b| b.remaining),
        Some(42)
    );
}
