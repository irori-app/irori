use super::*;

#[test]
fn key_handling() {
    assert!(ApiKey::new("  ").is_none());
    assert!(ApiKey::new("sgdb:v1:abcd").is_none());
    let k = ApiKey::new(" secret ").unwrap();
    assert_eq!(format!("{k:?}"), "ApiKey(***)");
    assert_eq!(k.0, "secret");
}

#[test]
fn filter_query() {
    assert_eq!(ImageFilter::default().query(), "");
    let f = ImageFilter {
        dimensions: vec!["600x900".into(), "342x482".into()],
        styles: vec!["alternate".into()],
        types: Vec::new(),
    };
    assert_eq!(f.query(), "?dimensions=600x900%2C342x482&styles=alternate");
    let anim = ImageFilter {
        dimensions: vec!["600x900".into()],
        styles: Vec::new(),
        types: vec!["static".into(), "animated".into()],
    };
    assert_eq!(anim.query(), "?dimensions=600x900&types=static%2Canimated");
    let only_anim = ImageFilter {
        types: vec!["animated".into()],
        ..Default::default()
    };
    assert_eq!(only_anim.query(), "?types=animated");
}

#[test]
fn envelopes() {
    let games: Vec<SgdbGame> = unwrap_envelope(
        br#"{"success":true,"data":[{"id":1,"name":"Doom","release_date":755481600,"types":["steam"],"verified":true}]}"#,
        "search",
    )
    .unwrap();
    assert_eq!(
        games,
        [SgdbGame {
            id: 1,
            name: "Doom".into(),
            release_date: Some(755481600),
        }]
    );
    assert_eq!(games[0].release_year(), Some(1993));
    let imgs: Vec<SgdbImage> = unwrap_envelope(
        br#"{"success":true,"data":[{"id":5,"url":"https://x/a.png","thumb":"https://x/t.png","style":"alternate"}]}"#,
        "grids",
    )
    .unwrap();
    assert_eq!(imgs[0].thumb, "https://x/t.png");
    assert_eq!(imgs[0].size(), None);
    let sized: Vec<SgdbImage> = unwrap_envelope(
        br#"{"success":true,"data":[{"id":6,"url":"u","thumb":"t","width":600,"height":900,"mime":"image/webp"}]}"#,
        "grids",
    )
    .unwrap();
    assert_eq!(sized[0].size(), Some((600, 900)));
    assert!(sized[0].is_animated());
    assert!(!imgs[0].is_animated());
    let gif_url: Vec<SgdbImage> = unwrap_envelope(
        br#"{"success":true,"data":[{"id":7,"url":"https://cdn2.steamgriddb.com/grid/a.gif","thumb":"t"}]}"#,
        "grids",
    )
    .unwrap();
    assert!(gif_url[0].is_animated());
    let err = unwrap_envelope::<Vec<SgdbGame>>(
        br#"{"success":false,"errors":["Game not found"]}"#,
        "grids",
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "SteamGridDB: Game not found");
    let err = unwrap_envelope::<Vec<SgdbGame>>(br#"{"success":false}"#, "heroes").unwrap_err();
    assert_eq!(err.to_string(), "SteamGridDB: heroes failed");
}

#[tokio::test]
async fn resolve_missing_art_uses_steam_id_and_only_fetches_empty_slots() {
    use irori_depot::test_server::{Resp, TestServer};

    let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
        "/games/steam/620" => Resp::json(serde_json::json!({
            "success": true,
            "data": {"id": 500, "name": "Portal 2"}
        })),
        "/logos/game/500" => Resp::json(serde_json::json!({
            "success": true,
            "data": [{"id": 1, "url": "https://cdn2.steamgriddb.com/logo/1.png", "thumb": "https://cdn2.steamgriddb.com/logo/1t.png"}]
        })),
        "/grids/game/500" => Resp::json(serde_json::json!({
            "success": true,
            "data": [{"id": 2, "url": "https://cdn2.steamgriddb.com/grid/2.png", "thumb": "https://cdn2.steamgriddb.com/grid/2t.png"}]
        })),
        _ => Resp::status(404),
    });
    let dir = tempfile::tempdir().unwrap();
    let key = ApiKey::new("test-key").unwrap();
    let endpoints = Endpoints {
        base: server.url(""),
    };
    let lookup = AutoLookup {
        runner: Runner::Steam,
        app_name: "620".into(),
        title: "Portal 2".into(),
        release_year: Some(2011),
        steam_app_id: Some(620),
    };
    let mut info = ExtraInfo {
        art_cover: Some("https://existing/cover.jpg".into()),
        ..Default::default()
    };
    let filled = resolve_missing_art(
        &endpoints,
        dir.path(),
        &key,
        &lookup,
        NeededArt {
            cover: false,
            square: false,
            wide: true,
            background: false,
            logo: true,
            icon: false,
        },
        &mut info,
    )
    .await
    .unwrap();
    assert!(filled);
    assert_eq!(
        info.art_cover.as_deref(),
        Some("https://existing/cover.jpg")
    );
    assert_eq!(
        info.art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/1.png")
    );
    assert_eq!(
        info.art_wide.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/2.png")
    );
    assert!(info.art_background.is_none());
    assert!(
        server
            .requests()
            .iter()
            .filter(|r| r.path.starts_with("/grids/") || r.path.starts_with("/logos/"))
            .all(|r| r.path.contains("types=static")),
        "auto gap-fill must query types=static only"
    );

    // Second call replays cached per-slot hits and misses with zero HTTP traffic.
    let before = server.requests().len();
    let mut info2 = ExtraInfo {
        art_cover: Some("https://existing/cover.jpg".into()),
        ..Default::default()
    };
    assert!(
        resolve_missing_art(
            &endpoints,
            dir.path(),
            &key,
            &lookup,
            NeededArt {
                cover: false,
                square: false,
                wide: true,
                background: false,
                logo: true,
                icon: false,
            },
            &mut info2,
        )
        .await
        .unwrap()
    );
    assert_eq!(server.requests().len(), before);
    assert_eq!(info2.art_logo, info.art_logo);
    assert_eq!(info2.art_wide, info.art_wide);

    // Non-404 status on game_by_steam_id_at propagates an error instead of Ok(None).
    let unauth = TestServer::start(|_| Resp::status(401));
    assert!(
        game_by_steam_id_at(&unauth.url(""), &key, 620)
            .await
            .is_err()
    );

    // Icon lookup populates info.art_icon and caches the result.
    let icon_server = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        if path == "/games/steam/620" {
            Resp::json(
                serde_json::json!({ "success": true, "data": { "id": 1234, "name": "Portal 2" } }),
            )
        } else if path == "/icons/game/1234" {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 9, "url": "https://cdn2.steamgriddb.com/icon/620.png", "thumb": "", "width": 256, "height": 256 }]
            }))
        } else {
            Resp::json(serde_json::json!({ "success": true, "data": [] }))
        }
    });
    let icon_dir = tempfile::tempdir().unwrap();
    let icon_endpoints = Endpoints {
        base: icon_server.url(""),
    };
    let mut icon_info = ExtraInfo::default();
    assert!(
        resolve_missing_art(
            &icon_endpoints,
            icon_dir.path(),
            &key,
            &lookup,
            NeededArt {
                cover: false,
                square: false,
                wide: false,
                background: false,
                logo: false,
                icon: true,
            },
            &mut icon_info,
        )
        .await
        .unwrap()
    );
    assert_eq!(
        icon_info.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/620.png")
    );
    let reqs_before = icon_server.requests().len();
    let mut icon_info2 = ExtraInfo::default();
    assert!(
        resolve_missing_art(
            &icon_endpoints,
            icon_dir.path(),
            &key,
            &lookup,
            NeededArt {
                cover: false,
                square: false,
                wide: false,
                background: false,
                logo: false,
                icon: true,
            },
            &mut icon_info2,
        )
        .await
        .unwrap()
    );
    assert_eq!(icon_server.requests().len(), reqs_before);
    assert_eq!(icon_info2.art_icon, icon_info.art_icon);
}
