use irori_depot::test_server::{Resp, TestServer};

use super::*;

#[tokio::test]
async fn ambiguous_titles_require_manual_selection() {
    let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
        "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({"pages":[
            {"key":"Prey_2006","title":"Prey (2006 video game)","description":"2006 video game"},
            {"key":"Prey_2017","title":"Prey (2017 video game)","description":"2017 video game"},
            {"key":"Prey_series","title":"Prey","description":"video game series"}]})),
        "/en/api/rest_v1/page/summary/Prey_2006" | "/en/api/rest_v1/page/summary/Prey_2017" => {
            Resp::json(
                serde_json::json!({"type":"standard","title":"Prey","description":if req.path.ends_with("2006"){"2006 video game"}else{"2017 video game"},"extract":"Test."}),
            )
        }
        _ => Resp::status(404),
    });
    let client = Client::with_endpoints(Endpoints {
        en_base: server.url("/en"),
        localized_base: None,
        pace: std::time::Duration::ZERO,
    });
    assert!(
        client
            .summary_for_title("Prey", None, "en")
            .await
            .unwrap()
            .is_none()
    );
    let choices = client.candidates("Prey", None, "en").await.unwrap();
    assert_eq!(choices.len(), 2);
    assert_ne!(choices[0].url, choices[1].url);
}

#[tokio::test]
async fn resolves_localized_portuguese_summary_and_rejects_non_games() {
    let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
        "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
            "pages": [
                {"key": "Portal", "title": "Portal", "description": "Opening in a wall"},
                {"key": "Portal_2", "title": "Portal 2", "description": "2011 video game"}
            ]
        })),
        "/en/api/rest_v1/page/summary/Portal_2" => Resp::json(serde_json::json!({
            "type": "standard",
            "title": "Portal 2",
            "description": "2011 video game",
            "extract": "Portal 2 is a 2011 puzzle-platform game."
        })),
        "/en/w/api.php" => Resp::json(serde_json::json!({
            "query": {
                "pages": [{"langlinks": [{"lang": "pt", "title": "Portal 2"}]}]
            }
        })),
        "/local/pt/api/rest_v1/page/summary/Portal_2" => Resp::json(serde_json::json!({
            "type": "standard",
            "title": "Portal 2",
            "extract": "Portal 2 é um jogo eletrônico de quebra-cabeça de 2011."
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        en_base: server.url("/en"),
        localized_base: Some(server.url("/local")),
        pace: Duration::ZERO,
    });
    let lookup = Lookup {
        runner: Runner::Sideload,
        app_name: "p2".into(),
        title: "Portal 2".into(),
        release_year: Some(2011),
        language: "pt_BR".into(),
    };

    let found = summary_for(&client, dir.path(), &lookup)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.year, Some(2011));
    assert_eq!(found.language, "pt");
    assert!(found.url.starts_with("https://pt.wikipedia.org/wiki/"));
    assert!(found.description.contains("quebra-cabeça"));

    let mut extra = ExtraInfo::default();
    assert!(fill_extra(&mut extra, &found));
    assert_eq!(extra.details_from.as_deref(), Some("Wikipedia"));
}

#[tokio::test]
async fn ignores_articles_with_mismatched_release_year() {
    let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
        "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
            "pages": [
                {"key": "Doom_(1993_video_game)", "title": "Doom (1993 video game)", "description": "1993 video game"}
            ]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        en_base: server.url("/en"),
        localized_base: None,
        pace: Duration::ZERO,
    });
    let lookup = Lookup {
        runner: Runner::Sideload,
        app_name: "doom2016".into(),
        title: "Doom".into(),
        release_year: Some(2016),
        language: "en".into(),
    };
    assert!(
        summary_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn falls_back_to_english_when_localized_is_disambiguation_and_caches() {
    let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
        "/en/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
            "pages": [{"key": "Hades_(video_game)", "title": "Hades (video game)", "description": "2020 video game"}]
        })),
        "/en/w/api.php" => Resp::json(serde_json::json!({
            "query": {"pages": [{"langlinks": [{"lang": "pt", "title": "Hades"}]}]}
        })),
        "/loc/pt/api/rest_v1/page/summary/Hades" => Resp::json(serde_json::json!({
            "type": "disambiguation",
            "extract": "Hades may refer to..."
        })),
        "/en/api/rest_v1/page/summary/Hades_(video_game)" => Resp::json(serde_json::json!({
            "type": "standard",
            "title": "Hades (video game)",
            "description": "2020 video game",
            "extract": "Hades is a roguelike video game."
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let client = Client::with_endpoints(Endpoints {
        en_base: server.url("/en"),
        localized_base: Some(server.url("/loc")),
        pace: Duration::ZERO,
    });
    let lookup = Lookup {
        runner: Runner::Sideload,
        app_name: "hades".into(),
        title: "Hades".into(),
        release_year: Some(2020),
        language: "pt_BR".into(),
    };
    let found = summary_for(&client, dir.path(), &lookup)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.description, "Hades is a roguelike video game.");
    let hits = server.requests().len();
    assert!(
        summary_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(server.requests().len(), hits);
    forget(dir.path(), &lookup).await;
    assert!(
        summary_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .is_some()
    );
    assert!(server.requests().len() > hits);
}
