use super::*;
use irori_test_server::{Resp, TestServer};

fn html_resp(html: &str) -> irori_test_server::Resp {
    irori_test_server::Resp {
        status: 200,
        headers: vec![("Content-Type".into(), "text/html".into())],
        body: html.as_bytes().to_vec(),
        ..Default::default()
    }
}

#[tokio::test]
async fn fetch_by_id_rejects_client_challenge_and_parses_next_data() {
    let server = TestServer::start(|req| match req.path.as_str() {
        "/game/2127" => html_resp(
            r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"game":{"data":{"game":[{"game_id":2127,"game_name":"Cyberpunk 2077","comp_main":91800,"comp_plus":217000,"comp_100":374400}]}}}}}</script></html>"#,
        ),
        "/game/9999" => html_resp(
            r#"<!DOCTYPE html><html><head><title>Client Challenge</title></head><body>JS challenge</body></html>"#,
        ),
        "/game/4040" => Resp::status(404),
        _ => Resp::status(404),
    });

    let ok = fetch_by_id_at(&server.base(), "2127")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ok.game_id, Some(2127));
    assert_eq!(
        (ok.main_story, ok.main_extra, ok.completionist),
        (26, 60, 104)
    );
    assert_eq!(ok.minutes, [1530, 3617, 6240]);

    let err = fetch_by_id_at(&server.base(), "9999").await.unwrap_err();
    assert!(
        format!("{err:#}").contains("__NEXT_DATA__"),
        "unexpected error: {err:#}"
    );

    assert_eq!(fetch_by_id_at(&server.base(), "4040").await.unwrap(), None);
}

#[tokio::test]
async fn search_forwards_hp_key_and_hp_val_in_body_and_headers() {
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({
                "token": "tok-123",
                "hpKey": "hpField",
                "hpVal": "hpSecretValue"
            }));
        }
        if req.path == "/api/search/site" {
            assert_eq!(req.header("x-auth-token"), Some("tok-123"));
            assert_eq!(req.header("x-hp-key"), Some("hpField"));
            assert_eq!(req.header("x-hp-val"), Some("hpSecretValue"));
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["size"], 10);
            assert_eq!(
                body.get("hpField").and_then(|v| v.as_str()),
                Some("hpSecretValue")
            );
            return Resp::json(serde_json::json!({
                "data": [{
                    "game_id": 62941,
                    "game_name": "Hades",
                    "comp_main": 84888,
                    "comp_plus": 175294,
                    "comp_100": 343112
                }]
            }));
        }
        Resp::status(404)
    });

    let results = search_at(&server.base(), "Hades").await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].game_id, Some(62941));
    assert_eq!(results[0].main_story, 24);
}

#[tokio::test]
async fn missing_search_data_is_not_a_negative_match() {
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({"token": "test"}));
        }
        Resp::json(serde_json::json!({}))
    });
    assert!(search_at(&server.base(), "Hades").await.is_err());
}

#[tokio::test]
async fn search_works_without_hp_fields_and_errors_on_challenge_html() {
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({"token": "tok-only"}));
        }
        if req.path == "/api/search/site" {
            assert_eq!(req.header("x-auth-token"), Some("tok-only"));
            assert_eq!(req.header("x-hp-key"), None);
            assert_eq!(req.header("x-hp-val"), None);
            return Resp::json(serde_json::json!({"data": []}));
        }
        Resp::status(404)
    });
    assert!(search_at(&server.base(), "Hades").await.unwrap().is_empty());

    let challenge = TestServer::start(|_| {
        html_resp("<html><head><title>Client Challenge</title></head></html>")
    });
    assert!(search_at(&challenge.base(), "Hades").await.is_err());
}

#[test]
fn full_alias_resolves_renamed_game_without_matching_its_dlc() {
    let results = parse_search(&serde_json::json!({"data":[
        {"game_id":190788, "game_name":"Crimson Desert - Charting the Unknown",
         "game_alias":"Crimson Desert Enhanced: Charting the Unknown", "profile_platform":"PC"},
        {"game_id":94122, "game_name":"Crimson Desert", "game_alias":"Crimson Desert Enhanced",
         "profile_platform":"PC, Mac", "release_world":2026}
    ]}));
    let title = "Crimson Desert Enhanced";
    assert_eq!(
        match_platform(&results, title, Some(2026), Some("PC")).and_then(|r| r.game_id),
        Some(94122)
    );
    assert!(match_platform(&results, title, None, Some("Nintendo DS")).is_none());
    assert!(best_match(&results, "Crimson Desert Enhanced Deluxe", None).is_none());
}

#[test]
fn canonical_name_beats_an_alias_and_duplicate_aliases_stay_ambiguous() {
    let results = parse_search(&serde_json::json!({"data":[
        {"game_id": 1, "game_name": "One", "game_alias": "Game"},
        {"game_id": 2, "game_name": "Two", "game_alias": "Game"},
        {"game_id": 3, "game_name": "Game"}
    ]}));
    assert!(best_match(&results[..2], "Game", None).is_none());
    assert_eq!(best_match(&results, "Game", None).unwrap().game_id, Some(3));
}

#[tokio::test]
async fn renamed_steam_game_retries_only_with_a_verified_wiki_title() {
    use crate::wiki::{PcGamingWikiInfo, StoreIds};
    use irori_core::{GameInfo, Runner};
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({"token":"test"}));
        }
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        if body["searchTerms"] == serde_json::json!(["Dying", "Light", "2", "Stay", "Human"]) {
            return Resp::json(serde_json::json!({"data":[
                {"game_id":116185,"game_name":"Dying Light 2: Stay Human - Bloody Ties","profile_platform":"PC"},
                {"game_id":57425,"game_name":"Dying Light 2: Stay Human","profile_platform":"PC","comp_main":87856}
            ]}));
        }
        Resp::json(serde_json::json!({"data":[]}))
    });
    let mut ids = StoreIds::of(&GameInfo {
        runner: Some(Runner::Steam),
        app_name: "534380".into(),
        ..Default::default()
    });
    ids.platform = Some("PC".into());
    let mut page = PcGamingWikiInfo {
        steam_id: "534380".into(),
        page_name: Some("Dying Light 2 Stay Human".into()),
        ..Default::default()
    };
    let title = "Dying Light 2 Reloaded Edition";
    let hit = search_game_at(&server.base(), title, &ids, Some(&page))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(hit.game_id, Some(57425));
    assert_eq!(hit.minutes[0], 1464);
    page.steam_id = "999".into();
    assert!(
        search_game_at(&server.base(), title, &ids, Some(&page))
            .await
            .unwrap()
            .is_none()
    );
    ids.steam_guess = Some(page.steam_id.clone());
    ids.runner = Runner::Legendary;
    assert!(
        search_game_at(&server.base(), title, &ids, Some(&page))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn search_strips_trademark_and_copyright_symbols_from_outbound_terms() {
    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({"token": "tok-strip"}));
        }
        if req.path == "/api/search/site" {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(
                body["searchTerms"],
                serde_json::json!(["Assassin's", "Creed", "Origins"])
            );
            return Resp::json(serde_json::json!({
                "data": [{
                    "game_id": 46402,
                    "game_name": "Assassin's Creed Origins",
                    "comp_main": 108000
                }]
            }));
        }
        Resp::status(404)
    });

    let found = search_at(&server.base(), "Assassin's Creed® Origins™ ©")
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].game_id, Some(46402));

    let reqs_before = server.requests().len();
    assert!(search_at(&server.base(), "® ™ ©").await.unwrap().is_empty());
    assert_eq!(
        server.requests().len(),
        reqs_before,
        "symbol-only query must not hit HLTB over HTTP"
    );
}

#[tokio::test]
async fn search_game_strips_trademark_and_copyright_marks_across_automatic_paths() {
    use crate::wiki::{PcGamingWikiInfo, StoreIds};
    use irori_core::{GameInfo, Runner};

    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/search/site/init") {
            return Resp::json(serde_json::json!({"token": "tok-auto"}));
        }
        let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let terms = body["searchTerms"].as_array().unwrap();
        for term in terms {
            let s = term.as_str().unwrap();
            assert!(
                !s.contains(['®', '™', '©']),
                "outbound HLTB term still contained trademark/copyright symbol: {s:?}"
            );
        }
        if body["searchTerms"] == serde_json::json!(["Diablo", "II:", "Resurrected"]) {
            return Resp::json(serde_json::json!({"data": [{
                "game_id": 88890,
                "game_name": "Diablo II: Resurrected",
                "profile_platform": "PC",
                "comp_main": 118800
            }]}));
        }
        if body["searchTerms"] == serde_json::json!(["Original", "Name"]) {
            return Resp::json(serde_json::json!({"data": [{
                "game_id": 99001,
                "game_name": "Original Name",
                "profile_platform": "PC",
                "comp_main": 36000
            }]}));
        }
        if body["searchTerms"] == serde_json::json!(["Hades"]) {
            return Resp::json(serde_json::json!({"data": [{
                "game_id": 62941,
                "game_name": "Hades - Deluxe Edition",
                "profile_platform": "PC",
                "comp_main": 84888
            }]}));
        }
        Resp::json(serde_json::json!({"data": []}))
    });

    let mut ids = StoreIds::of(&GameInfo {
        runner: Some(Runner::Steam),
        app_name: "55555".into(),
        ..Default::default()
    });
    ids.platform = Some("PC".into());

    // 1. Primary title with trademark and NBSP.
    let direct = search_game_at(&server.base(), "Diablo®\u{a0}II: Resurrected™", &ids, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(direct.game_id, Some(88890));

    // 2. Verified PCGamingWiki page_name carrying trademark/copyright marks.
    let page = PcGamingWikiInfo {
        steam_id: "55555".into(),
        page_name: Some("Original™ Name©".into()),
        ..Default::default()
    };
    let renamed = search_game_at(&server.base(), "Renamed Store Title®", &ids, Some(&page))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(renamed.game_id, Some(99001));

    // 3. Edition-suffixed title carrying trademark/copyright marks.
    let edition = search_game_at(&server.base(), "Hades™ - Deluxe Edition©", &ids, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(edition.game_id, Some(62941));
}
