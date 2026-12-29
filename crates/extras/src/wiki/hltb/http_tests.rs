use super::*;
use irori_depot::test_server::{Resp, TestServer};

fn html_resp(html: &str) -> irori_depot::test_server::Resp {
    irori_depot::test_server::Resp {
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
