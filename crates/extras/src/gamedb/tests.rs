use irori_test_server::{Resp, TestServer};

use super::*;
use crate::igdb::ImageSize;

#[tokio::test]
async fn resolves_by_steam_store_index_shard_and_validates_igdb_urls() {
    let shard = store_index::shard_of("620");
    let shard_path = format!("/store-index/v1/steam/{shard}.json");
    let server = TestServer::start(move |req| match req.path.as_str() {
        "/store-index/v1/manifest.json" => Resp::json(serde_json::json!({
            "schema_version": 1,
            "shards_per_store": 256,
            "shard_algorithm": "uid-sha256-first-byte-hex",
            "partial": false
        })),
        p if p == shard_path => Resp::json(serde_json::json!({ "620": [72] })),
        "/games/72.json" => Resp::json(serde_json::json!({
            "id": 72,
            "name": "Portal 2",
            "summary": "A cooperative puzzle game.",
            "first_release_date": 1303171200,
            "aggregated_rating": 95.0,
            "platforms": [6, 3],
            "genres": [{"name": "Puzzle"}],
            "themes": [{"name": "Comedy"}, {"name": "Science fiction"}],
            "collection": {"name": "Portal"},
            "game_modes": [{"name": "Single player"}, {"name": "Co-operative"}],
            "involved_companies": [{"company": {"name": "Valve"}, "developer": true, "publisher": true}],
            "cover": {"url": "//images.igdb.com/igdb/image/upload/t_thumb/co1rs4.jpg"},
            "artworks": [{"url": "https://evil.example/payload.jpg"}, {"image_id": "ar99"}],
            "screenshots": [{"url": "https://images.igdb.com/igdb/image/upload/t_thumb/sc1.jpg"}],
            "external_games": [{"external_game_source": 1, "uid": "620"}]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });
    let lookup = Lookup {
        runner: Runner::Steam,
        app_name: "620".into(),
        title: "Portal 2".into(),
        release_year: Some(2011),
        platforms: Vec::new(),
        own_store_id: Some(OwnStoreId::Steam(620)),
        chosen: None,
    };

    let game = game_for(&client, dir.path(), &lookup)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(game.id, 72);
    assert_eq!(game.series.as_deref(), Some("Portal"));
    assert_eq!(game.themes, ["Comedy", "Science fiction"]);
    assert_eq!(game.developers, ["Valve"]);
    assert_eq!(game.publishers, ["Valve"]);
    assert_eq!(
        game.cover_url(ImageSize::HD).as_deref(),
        Some("https://images.igdb.com/igdb/image/upload/t_720p/co1rs4.jpg")
    );
    // Arbitrary non-IGDB URL must be rejected; only validated `ar99` survives.
    assert_eq!(game.artworks, ["ar99"]);

    let mut extra = irori_core::ExtraInfo::default();
    assert!(fill_extra(&mut extra, &game));
    assert_eq!(extra.series.as_deref(), Some("Portal"));
    assert_eq!(extra.themes, ["Comedy", "Science fiction"]);
    assert_eq!(extra.details_from.as_deref(), Some("GameDB"));
}

#[tokio::test]
async fn resolves_by_title_bucket_with_roman_numeral_and_rejects_wrong_year() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/buckets/th.json" => Resp::json(serde_json::json!({
            "1942": {"name": "The Witcher III: Wild Hunt"}
        })),
        "/games/1942.json" => Resp::json(serde_json::json!({
            "id": 1942,
            "name": "The Witcher III: Wild Hunt",
            "first_release_date": 1431993600,
            "platforms": [6]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });

    let matched = game_for(
        &client,
        dir.path(),
        &Lookup {
            runner: Runner::Sideload,
            app_name: "w3".into(),
            title: "The Witcher 3: Wild Hunt - GOTY Edition".into(),
            release_year: Some(2015),
            platforms: Vec::new(),
            own_store_id: None,
            chosen: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(matched.map(|g| g.id), Some(1942));

    let mismatched_year = game_for(
        &client,
        dir.path(),
        &Lookup {
            runner: Runner::Sideload,
            app_name: "w3-old".into(),
            title: "The Witcher 3: Wild Hunt".into(),
            release_year: Some(1999),
            platforms: Vec::new(),
            own_store_id: None,
            chosen: None,
        },
    )
    .await
    .unwrap();
    assert!(mismatched_year.is_none());
}

#[tokio::test]
async fn console_games_match_when_pc_only_is_false_and_for_emulation_runner() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/buckets/th.json" | "/buckets/le.json" => Resp::json(serde_json::json!({
            "119388": {"name": "The Legend of Zelda: Tears of the Kingdom"}
        })),
        "/games/119388.json" => Resp::json(serde_json::json!({
            "id": 119388,
            "name": "The Legend of Zelda: Tears of the Kingdom",
            "summary": "An epic adventure across the land and skies of Hyrule.",
            "first_release_date": 1683849600,
            "platforms": [130],
            "genres": [{"name": "Adventure"}],
            "involved_companies": [{"company": {"name": "Nintendo EPD"}, "developer": true, "publisher": false}],
            "cover": {"image_id": "co5vmg"}
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });

    // PC-scoped search excludes Switch-only (platform 130) game.
    let pc_hits = client
        .search_with_scope(
            dir.path(),
            "The Legend of Zelda: Tears of the Kingdom",
            true,
            4,
        )
        .await
        .unwrap();
    assert!(pc_hits.is_empty());

    // Console-inclusive search returns full metadata and cover.
    let console_hits = client
        .search_with_scope(
            dir.path(),
            "The Legend of Zelda: Tears of the Kingdom",
            false,
            4,
        )
        .await
        .unwrap();
    assert_eq!(console_hits.len(), 1);
    assert_eq!(console_hits[0].developers, ["Nintendo EPD"]);
    assert_eq!(
        console_hits[0].cover_url(ImageSize::CoverBig).as_deref(),
        Some("https://images.igdb.com/igdb/image/upload/t_cover_big/co5vmg.jpg")
    );

    // Runner::Emulation lookup also matches console games via game_for.
    let rom = game_for(
        &client,
        dir.path(),
        &Lookup {
            runner: Runner::Emulation,
            app_name: "totk".into(),
            title: "The Legend of Zelda: Tears of the Kingdom".into(),
            release_year: Some(2023),
            platforms: vec![130],
            own_store_id: None,
            chosen: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(rom.map(|g| g.id), Some(119388));
}

#[tokio::test]
async fn enters_cooldown_after_429() {
    let server = TestServer::start(|_| Resp::status(429));
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });
    let err1 = client.game(dir.path(), 1).await.unwrap_err();
    assert!(format!("{err1:#}").contains("429"));
    let hits = server.requests().len();
    let err2 = client.game(dir.path(), 2).await.unwrap_err();
    assert!(format!("{err2:#}").contains("cooldown"));
    assert_eq!(server.requests().len(), hits);
}

#[tokio::test]
async fn pinned_none_and_forget_clear_cached_game_json() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/games/72.json" => Resp::json(serde_json::json!({
            "id": 72,
            "name": "Portal 2",
            "summary": "Fresh summary",
            "platforms": [6]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });
    let none_lookup = Lookup {
        runner: Runner::Sideload,
        app_name: "p2".into(),
        title: "Portal 2".into(),
        release_year: None,
        platforms: Vec::new(),
        own_store_id: None,
        chosen: Some(GAMEDB_NONE.into()),
    };
    assert!(
        game_for(&client, dir.path(), &none_lookup)
            .await
            .unwrap()
            .is_none()
    );
    assert!(server.requests().is_empty());

    let pinned = Lookup {
        chosen: Some("72".into()),
        ..none_lookup
    };
    assert_eq!(
        game_for(&client, dir.path(), &pinned)
            .await
            .unwrap()
            .unwrap()
            .id,
        72
    );
    let hits = server.requests().len();
    // Second call hits disk cache (0 HTTP).
    assert_eq!(
        game_for(&client, dir.path(), &pinned)
            .await
            .unwrap()
            .unwrap()
            .id,
        72
    );
    assert_eq!(server.requests().len(), hits);

    // forget removes games/72.json so the next call re-fetches.
    forget(dir.path(), &pinned).await;
    assert_eq!(
        game_for(&client, dir.path(), &pinned)
            .await
            .unwrap()
            .unwrap()
            .id,
        72
    );
    assert!(server.requests().len() > hits);
}

#[tokio::test]
async fn prefetch_and_hybrid_search_cap_network_fetches_and_return_lazy_stubs() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/buckets/ze.json" => Resp::json(serde_json::json!({
            "10": { "name": "Zelda", "slug": "zelda" },
            "11": { "name": "Zelda II", "slug": "zelda-2" },
            "12": { "name": "Zelda DX", "slug": "zelda-dx" },
            "13": { "name": "Zelda 64", "slug": "zelda-64" }
        })),
        "/games/10.json" => Resp::json(serde_json::json!({
            "id": 10,
            "name": "Zelda",
            "summary": "Exact match",
            "platforms": [130]
        })),
        "/games/11.json" => Resp::json(serde_json::json!({
            "id": 11,
            "name": "Zelda II",
            "summary": "Second hit",
            "platforms": [130]
        })),
        "/games/12.json" => Resp::json(serde_json::json!({
            "id": 12,
            "name": "Zelda DX",
            "summary": "Third hit",
            "platforms": [130]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });

    // Prefetch warms ze.json once.
    client.prefetch_bucket(dir.path(), "Ze").await.unwrap();
    assert_eq!(server.requests().len(), 1);

    // stop_after_exact stops after hydrating only the exact match (1 game request, not 3).
    let quick = client
        .search_hybrid(dir.path(), "Zelda", false, 3, 3, true)
        .await
        .unwrap();
    assert_eq!(quick.len(), 1);
    assert!(matches!(quick[0], GameDbSearchItem::Full(ref g) if g.id == 10));
    assert_eq!(server.requests().len(), 2);

    // Manual hybrid search reuses cached #10 (0 HTTP), hydrates 1 uncached (#11),
    // and returns #12 and #13 as lazy Stubs without fetching them over the network.
    let manual = client
        .search_hybrid(dir.path(), "Zelda", false, 1, 4, false)
        .await
        .unwrap();
    assert_eq!(manual.len(), 4);
    assert!(matches!(manual[0], GameDbSearchItem::Full(ref g) if g.id == 10));
    assert!(matches!(manual[1], GameDbSearchItem::Full(ref g) if g.id == 11));
    assert!(matches!(manual[2], GameDbSearchItem::Stub(ref h) if h.id == 12));
    assert!(matches!(manual[3], GameDbSearchItem::Stub(ref h) if h.id == 13));
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test]
async fn psn_and_emulation_require_matching_platform_and_invalidate_stale_match() {
    let steam_shard = store_index::shard_of("1593500");
    let steam_path = format!("/store-index/v1/steam/{steam_shard}.json");
    let server = TestServer::start(move |req| match req.path.as_str() {
        "/store-index/v1/manifest.json" => Resp::json(serde_json::json!({
            "schema_version": 1,
            "shards_per_store": 256,
            "shard_algorithm": "uid-sha256-first-byte-hex",
            "partial": false
        })),
        p if p == steam_path => Resp::json(serde_json::json!({
            "1593500": [500]
        })),
        "/buckets/de.json" => Resp::json(serde_json::json!({
            "10": {"name": "Demon's Souls"},
            "20": {"name": "Demon's Souls"}
        })),
        "/buckets/pc.json" => Resp::json(serde_json::json!({
            "30": {"name": "PC Only Title"}
        })),
        "/buckets/ch.json" => Resp::json(serde_json::json!({
            "40": {"name": "Chrono Trigger"},
            "41": {"name": "Chrono Trigger"}
        })),
        "/games/10.json" => Resp::json(serde_json::json!({
            "id": 10,
            "name": "Demon's Souls",
            "summary": "PS3 original",
            "platforms": [9]
        })),
        "/games/20.json" => Resp::json(serde_json::json!({
            "id": 20,
            "name": "Demon's Souls",
            "summary": "PS5 remake",
            "platforms": [167]
        })),
        "/games/30.json" => Resp::json(serde_json::json!({
            "id": 30,
            "name": "PC Only Title",
            "summary": "Windows only",
            "platforms": [6]
        })),
        "/games/40.json" => Resp::json(serde_json::json!({
            "id": 40,
            "name": "Chrono Trigger",
            "summary": "PC port",
            "platforms": [6]
        })),
        "/games/41.json" => Resp::json(serde_json::json!({
            "id": 41,
            "name": "Chrono Trigger",
            "summary": "SNES original",
            "platforms": [19]
        })),
        "/games/500.json" => Resp::json(serde_json::json!({
            "id": 500,
            "name": "Linked Steam Game",
            "platforms": [6],
            "external_games": [{"external_game_source": 1, "uid": "1593500"}]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        base: server.url(""),
        pace: Duration::ZERO,
    });

    // Seed a stale pre-fix MatchRecord (missing platforms) pointing at PS3 id 10.
    let stale_path = dir.path().join("matches").join("psn-PPSA01342_00.json");
    save_json(
        &stale_path,
        &serde_json::json!({"title": "demons souls", "year": null, "id": 10}),
    )
    .await;

    let ps5 = Lookup {
        runner: Runner::Psn,
        app_name: "PPSA01342_00".into(),
        title: "Demon's Souls".into(),
        release_year: None,
        platforms: vec![167],
        own_store_id: None,
        chosen: None,
    };
    let hit = game_for(&client, dir.path(), &ps5).await.unwrap().unwrap();
    assert_eq!(hit.id, 20);
    assert_eq!(hit.summary.as_deref(), Some("PS5 remake"));

    // PC-only GameDB record never matches a PS5 lookup.
    let pc_only = Lookup {
        runner: Runner::Psn,
        app_name: "PPSA99999_00".into(),
        title: "PC Only Title".into(),
        release_year: None,
        platforms: vec![167],
        own_store_id: None,
        chosen: None,
    };
    assert_eq!(game_for(&client, dir.path(), &pc_only).await.unwrap(), None);

    // Explicit manual Steam link still resolves first for a PSN game.
    let linked_psn = Lookup {
        own_store_id: Some(OwnStoreId::Steam(1593500)),
        ..pc_only
    };
    let linked_hit = game_for(&client, dir.path(), &linked_psn)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(linked_hit.id, 500);

    // Emulated SNES matches SNES record instead of PC port.
    let snes = Lookup {
        runner: Runner::Emulation,
        app_name: "ct-snes".into(),
        title: "Chrono Trigger".into(),
        release_year: None,
        platforms: vec![19, 58],
        own_store_id: None,
        chosen: None,
    };
    let snes_hit = game_for(&client, dir.path(), &snes).await.unwrap().unwrap();
    assert_eq!(snes_hit.id, 41);
}
