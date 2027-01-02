use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_test_server::{Req, Resp, TestServer};

use super::*;

fn creds() -> Credentials {
    Credentials::new(" id-1 ", "secret-1").unwrap()
}

fn form(req: &Req) -> Vec<(String, String)> {
    url::form_urlencoded::parse(&req.body)
        .into_owned()
        .collect()
}

/// Twitch's token endpoint and IGDB's games endpoint. The first token
/// is refused by IGDB once, as an expired one would be.
fn server(tokens: Arc<AtomicUsize>) -> TestServer {
    TestServer::start(move |req| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/token") => {
            let f = form(req);
            let has = |k: &str, v: &str| f.iter().any(|(a, b)| a == k && b == v);
            if !(has("client_id", "id-1")
                && has("client_secret", "secret-1")
                && has("grant_type", "client_credentials"))
            {
                return Resp::status(400);
            }
            let n = tokens.fetch_add(1, Ordering::SeqCst) + 1;
            Resp::json(serde_json::json!({
                "access_token": format!("token-{n}"), "expires_in": 5_000_000, "token_type": "bearer"
            }))
        }
        ("POST", "/v4/external_games") => {
            let body = String::from_utf8_lossy(&req.body);
            if body.contains("\"1145360\"") {
                Resp::json(serde_json::json!([{"game": 2}]))
            } else if body.contains("\"1593500\"") {
                Resp::json(serde_json::json!([{"game": 50}]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        ("POST", "/v4/games") => {
            assert_eq!(req.header("Client-ID"), Some("id-1"));
            if req.header("Authorization") == Some("Bearer token-1") {
                return Resp::status(401);
            }
            assert_eq!(req.header("Authorization"), Some("Bearer token-2"));
            let body = String::from_utf8_lossy(&req.body).to_string();
            if body.starts_with("search \"Hades\"") {
                Resp::json(serde_json::json!([
                    {"id": 2, "name": "Hades II", "first_release_date": 1715212800},
                    {"id": 1, "name": "Hades", "summary": "Defy the god of the dead.",
                     "first_release_date": 1600300800, "cover": {"id": 1, "image_id": "co1"}}
                ]))
            } else if body.starts_with("search \"Demon's Souls\"")
                && body.contains("where platforms = (167);")
            {
                Resp::json(serde_json::json!([
                    {"id": 9, "name": "Demon's Souls", "summary": "PS3 original", "platforms": [9]},
                    {"id": 167, "name": "Demon's Souls", "summary": "PS5 remake", "platforms": [167]}
                ]))
            } else if body.starts_with("search \"PC Only\"") {
                Resp::json(serde_json::json!([
                    {"id": 60, "name": "PC Only", "summary": "Windows only", "platforms": [6]}
                ]))
            } else if body.contains("where id = 2;") {
                Resp::json(serde_json::json!([{"id": 2, "name": "Hades II"}]))
            } else if body.contains("where id = 50;") {
                Resp::json(serde_json::json!([
                    {"id": 50, "name": "Manual Steam Link Game", "platforms": [6]}
                ]))
            } else if body.contains("where id = 999;") {
                Resp::json(serde_json::json!([
                    {"id": 999, "name": "Manual IGDB Override", "platforms": [6]}
                ]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        ("POST", "/v4/game_time_to_beats") => {
            assert_eq!(req.header("Client-ID"), Some("id-1"));
            if req.header("Authorization") == Some("Bearer token-1") {
                return Resp::status(401);
            }
            let body = String::from_utf8_lossy(&req.body);
            if body.contains("where game_id = 1;") {
                Resp::json(serde_json::json!([{
                    "id": 99,
                    "hastily": 91800,
                    "normally": 217000,
                    "completely": 374400,
                    "count": 42
                }]))
            } else if body.contains("where game_id = 3;") {
                Resp::json(serde_json::json!([{"id": 100, "hastily": 0, "count": 0}]))
            } else {
                Resp::json(serde_json::json!([]))
            }
        }
        _ => Resp::status(404),
    })
}

fn client(s: &TestServer) -> Client {
    Client::with_endpoints(
        creds(),
        Endpoints {
            token: s.url("/token"),
            api: s.url("/v4"),
        },
        Duration::from_millis(1),
    )
}

#[tokio::test]
async fn finds_caches_and_honours_the_users_choice() {
    let tokens = Arc::new(AtomicUsize::new(0));
    let s = server(tokens.clone());
    let c = client(&s);
    let dir = tempfile::tempdir().unwrap();
    let mut lookup = Lookup {
        runner: Runner::Sideload,
        app_name: "abc".into(),
        title: "Hades".into(),
        release_year: None,
        platforms: Vec::new(),
        steam_app_id: None,
        chosen: None,
    };
    let found = game_for(&c, dir.path(), &lookup).await.unwrap().unwrap();
    assert_eq!(found.id, 1);
    assert_eq!(found.summary.as_deref(), Some("Defy the god of the dead."));
    // The refused token was replaced once.
    assert_eq!(tokens.load(Ordering::SeqCst), 2);
    let asked = s.requests().len();
    // Cached: IGDB isn't asked again.
    assert_eq!(
        game_for(&c, dir.path(), &lookup).await.unwrap(),
        Some(found)
    );
    assert_eq!(s.requests().len(), asked);

    lookup.chosen = Some("2".into());
    let chosen = game_for(&c, dir.path(), &lookup).await.unwrap().unwrap();
    assert_eq!(chosen.name, "Hades II");
    lookup.chosen = Some(IGDB_NONE.into());
    assert_eq!(game_for(&c, dir.path(), &lookup).await.unwrap(), None);

    lookup.chosen = None;
    lookup.app_name = "other".into();
    lookup.title = "Nothing Like It".into();
    assert_eq!(game_for(&c, dir.path(), &lookup).await.unwrap(), None);
    assert_eq!(cached(dir.path(), &lookup).await, Some(None));

    // Steam external_games ID resolves before title search.
    let by_steam = Lookup {
        runner: Runner::Steam,
        app_name: "1145360".into(),
        title: "Unrelated Local Title".into(),
        release_year: None,
        platforms: Vec::new(),
        steam_app_id: Some(1145360),
        chosen: None,
    };
    let steam_hit = game_for(&c, dir.path(), &by_steam).await.unwrap().unwrap();
    assert_eq!(steam_hit.id, 2);
}

#[tokio::test]
async fn psn_platform_filtering_stale_cache_invalidation_and_manual_priority() {
    let tokens = Arc::new(AtomicUsize::new(0));
    let s = server(tokens);
    let c = client(&s);
    let dir = tempfile::tempdir().unwrap();

    // Seed a stale pre-fix cache file without platform suffix; it must be ignored.
    let stale = IgdbGame {
        id: 9,
        name: "Demon's Souls".into(),
        summary: Some("Stale PS3 match".into()),
        ..Default::default()
    };
    util::cache_write(&dir.path().join("psn-PPSA01342_00.json"), &Some(stale))
        .await
        .unwrap();

    let mut ps5 = Lookup {
        runner: Runner::Psn,
        app_name: "PPSA01342_00".into(),
        title: "Demon's Souls".into(),
        release_year: None,
        platforms: vec![167],
        steam_app_id: None,
        chosen: None,
    };
    let matched = game_for(&c, dir.path(), &ps5).await.unwrap().unwrap();
    assert_eq!(matched.id, 167);
    assert_eq!(matched.summary.as_deref(), Some("PS5 remake"));

    // A PC-only game never matches a PS5 lookup.
    let mut pc_only = Lookup {
        runner: Runner::Psn,
        app_name: "PPSA99999_00".into(),
        title: "PC Only".into(),
        release_year: None,
        platforms: vec![167],
        steam_app_id: None,
        chosen: None,
    };
    assert_eq!(game_for(&c, dir.path(), &pc_only).await.unwrap(), None);

    // Manually linking a Steam app resolves via external_games without hitting the
    // earlier unlinked negative cache.
    pc_only.steam_app_id = Some(1593500);
    let via_steam = game_for(&c, dir.path(), &pc_only).await.unwrap().unwrap();
    assert_eq!(via_steam.id, 50);

    // Manual IGDB ID keeps highest priority over both platform filter and Steam link.
    ps5.steam_app_id = Some(1593500);
    ps5.chosen = Some("999".into());
    let pinned = game_for(&c, dir.path(), &ps5).await.unwrap().unwrap();
    assert_eq!(pinned.id, 999);

    // Manual IGDB "none" keeps highest priority over platform and Steam matches.
    ps5.chosen = Some(IGDB_NONE.into());
    assert_eq!(game_for(&c, dir.path(), &ps5).await.unwrap(), None);
}

#[tokio::test]
async fn refused_credentials_say_so_without_the_secret() {
    let s = server(Arc::new(AtomicUsize::new(0)));
    let c = Client::with_endpoints(
        Credentials::new("id-1", "wrong").unwrap(),
        Endpoints {
            token: s.url("/token"),
            api: s.url("/v4"),
        },
        Duration::from_millis(1),
    );
    let e = c.verify().await.unwrap_err();
    assert_eq!(
        e.downcast_ref::<IgdbError>(),
        Some(&IgdbError::BadCredentials)
    );
    assert!(!format!("{e:#}").contains("wrong"));
    assert!(!format!("{c:?}").contains("wrong"));
    assert!(Credentials::new("id", " ").is_none());
}

#[tokio::test]
async fn spaces_requests_to_the_limit() {
    let limiter = RateLimiter::new(Duration::from_millis(40));
    let start = Instant::now();
    for _ in 0..4 {
        limiter.wait().await;
    }
    // The first goes at once; each later one waits its turn.
    assert!(start.elapsed() >= Duration::from_millis(120));
}

#[tokio::test]
async fn time_to_beat_queries_maps_and_caches() {
    let tokens = Arc::new(AtomicUsize::new(0));
    let s = server(tokens);
    let c = client(&s);
    let dir = tempfile::tempdir().unwrap();

    let ttb = time_to_beat_for(&c, dir.path(), 1).await.unwrap().unwrap();
    assert_eq!(
        ttb,
        TimeToBeat {
            hastily: Some(91800),
            normally: Some(217000),
            completely: Some(374400),
            count: 42,
        }
    );
    let hltb = ttb.to_hltb().unwrap();
    assert_eq!(hltb.minutes, [1530, 3617, 6240]);
    assert_eq!(
        (hltb.main_story, hltb.main_extra, hltb.completionist),
        (26, 60, 104)
    );
    assert_eq!(hltb.durations()[0], 25.5);
    assert_eq!(hltb.game_web_link, None);

    // Cached: second call makes no network request.
    let asked = s.requests().len();
    assert_eq!(
        time_to_beat_for(&c, dir.path(), 1).await.unwrap(),
        Some(ttb)
    );
    assert_eq!(s.requests().len(), asked);

    // Zero-only or empty response maps to None and caches the negative hit.
    assert_eq!(time_to_beat_for(&c, dir.path(), 3).await.unwrap(), None);
    assert_eq!(cached_time_to_beat(dir.path(), 3).await, Some(None));
    assert_eq!(time_to_beat_for(&c, dir.path(), 999).await.unwrap(), None);
}
