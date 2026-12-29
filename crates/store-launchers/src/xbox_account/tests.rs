use super::*;
use irori_depot::test_server::{Resp, TestServer};
use std::sync::{Arc, atomic::AtomicU64};

#[test]
fn the_client_id_can_be_replaced_or_turned_off() {
    assert_eq!(pick_client_id(None).as_deref(), Some(XBOX_CLIENT_ID));
    assert_eq!(
        pick_client_id(Some(" other ".into())).as_deref(),
        Some("other")
    );
    assert_eq!(pick_client_id(Some(String::new())), None);
}

#[test]
fn asks_in_the_users_language() {
    assert_eq!(accept_language("en"), "en-US");
    assert_eq!(accept_language("pt_BR"), "pt-BR, en-US;q=0.5");
    assert_eq!(accept_language("zh_Hans"), "zh-Hans, en-US;q=0.5");
}

#[test]
fn maps_achievements() {
    let a: irori_xbox_api::Achievement = serde_json::from_value(serde_json::json!({
        "id": "7", "name": "Ace", "progressState": "Achieved",
        "progression": {"timeUnlocked": "2026-01-17T03:19:00.3087016Z"},
        "mediaAssets": [{"type": "Icon", "url": "https://images-eds.xboxlive.com/7"}],
        "isSecret": true, "description": "Win.", "lockedDescription": "?",
        "rewards": [{"type": "Gamerscore", "value": "20"}],
        "rarity": {"currentCategory": "Rare", "currentPercentage": 4.5}
    }))
    .unwrap();
    let m = map_achievement(&a);
    assert!(m.visible && m.is_unlocked());
    assert_eq!(m.unlocked_at.as_deref(), Some("2026-01-17T03:19:00Z"));
    assert_eq!(
        (m.points, m.rarity, m.rarity_label.as_str()),
        (20, 4.5, "Rare")
    );
    let locked: irori_xbox_api::Achievement = serde_json::from_value(serde_json::json!({
        "id": "8", "name": "Hidden", "progressState": "NotStarted", "isSecret": true,
        "description": "", "lockedDescription": "Keep playing."
    }))
    .unwrap();
    let m = map_achievement(&locked);
    assert!(!m.visible && !m.is_unlocked());
    assert_eq!(m.description, "Keep playing.");
}

pub(crate) const PFN: &str = "Studio.SkyRacer_abcdefghjkmnp";

/// Microsoft and the Xbox network, as far as the account uses them.
pub(crate) fn server(refresh_ok: bool) -> TestServer {
    server_for_xuid(refresh_ok, Arc::new(AtomicU64::new(25)))
}

fn server_for_xuid(refresh_ok: bool, owner: Arc<AtomicU64>) -> TestServer {
    TestServer::start(move |req| {
        let path = req.path.split('?').next().unwrap_or_default().to_string();
        let body = String::from_utf8_lossy(&req.body).to_string();
        match path.as_str() {
            "/oauth20_token.srf" => {
                if body.contains("grant_type=refresh_token") && !refresh_ok {
                    return Resp {
                        status: 400,
                        body: br#"{"error":"invalid_grant","error_description":"The user could not be signed in."}"#.to_vec(),
                        ..Default::default()
                    };
                }
                Resp::json(serde_json::json!({
                    "access_token": "access", "refresh_token": "refresh-next", "expires_in": 3600
                }))
            }
            "/user/authenticate" => Resp::json(serde_json::json!({
                "Token": "user", "DisplayClaims": {"xui": [{"uhs": "h"}]}
            })),
            "/xsts/authorize" => Resp::json(serde_json::json!({
                "Token": "xsts", "NotAfter": "2099-01-01T00:00:00Z",
                "DisplayClaims": {"xui": [{"uhs": "h", "xid": owner.load(Ordering::Relaxed).to_string(), "gtg": "Pilot"}]}
            })),
            p if p.contains("/titlehistory/") => Resp::json(serde_json::json!({"titles": [
                {"titleId": "17", "pfn": PFN, "name": "Sky Racer", "type": "Game",
                 "devices": ["PC"], "productId": "9NSKYRACER00",
                 "images": [{"type": "Poster", "url": "https://img/poster"}],
                 "titleHistory": {"lastTimePlayed": "2026-10-08T01:55:12.4411936Z"},
                 "detail": {"publisherName": "Studio"}},
                {"titleId": "18", "pfn": "Studio.Console_abcdefghjkmnp", "name": "Console",
                 "type": "Game", "devices": ["XboxOne"]}
            ]})),
            "/batch" => Resp::json(serde_json::json!({"statlistscollection": [
                {"stats": [{"name": "MinutesPlayed", "value": "754"}]}]})),
            "/users/xuid(25)/people" => Resp::json(serde_json::json!({"people": [
                {"xuid": "31", "isFavorite": false, "isFollowingCaller": true}]})),
            "/users/xuid(26)/people" => Resp::json(serde_json::json!({"people": []})),
            "/users/batch/profile/settings" => Resp::json(serde_json::json!({"profileUsers": [
                {"id": "31", "settings": [{"id": "Gamertag", "value": "Wingmate"}]}]})),
            "/users/batch" => Resp::json(serde_json::json!([
                {"xuid": "31", "state": "Online", "devices": [{"titles": [
                    {"name": "Sky Racer", "state": "Active", "placement": "Full"}]}]}])),
            p if p.ends_with("/achievements") => Resp::json(serde_json::json!({
                "achievements": [{"id": "1", "name": "First", "progressState": "Achieved",
                    "progression": {"timeUnlocked": "2026-10-01T00:00:00Z"},
                    "rewards": [{"type": "Gamerscore", "value": "10"}]}],
                "pagingInfo": {"continuationToken": null}
            })),
            _ => Resp::status(404),
        }
    })
}

fn account(dir: &Path, server: &TestServer) -> XboxAccount {
    let client = Client::with_endpoints("client", Endpoints::all_at(&server.base())).unwrap();
    XboxAccount::with_client(&dir.join("config"), &dir.join("cache"), Some(client))
}

#[tokio::test]
async fn signs_in_and_reads_playtime_and_achievements() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(true);
    let xbox = account(dir.path(), &s);
    let LoginFlow::Browser { url, capture, .. } = xbox.login_flow() else {
        panic!("a browser sign-in");
    };
    assert!(url.contains("code_challenge="));
    assert!(capture.contains("oauth20_desktop"));
    let user = xbox
        .login("https://login.live.com/oauth20_desktop.srf?code=M.C1.abc&lc=1033")
        .await
        .unwrap();
    assert_eq!(user.display_name, "Pilot");
    // The kept file holds the refresh token but no access or XSTS token.
    let kept = std::fs::read_to_string(dir.path().join("config/xbox-account.json")).unwrap();
    assert!(kept.contains("refresh-next") && !kept.contains("xsts"));

    assert!(xbox.refresh(false, "en").await.unwrap());
    let titles = xbox.titles();
    assert_eq!(titles.len(), 1, "only PC games");
    let app = format!("xbox:{PFN}");
    assert_eq!(titles[0].app_name(), app);
    assert_eq!(titles[0].cover.as_deref(), Some("https://img/poster"));
    assert_eq!(
        titles[0].store_web_url().as_deref(),
        Some("https://apps.microsoft.com/detail/9NSKYRACER00")
    );
    assert_eq!(xbox.playtime(), HashMap::from([(app.clone(), 754)]));
    assert_eq!(
        xbox.last_played()[&app],
        "2026-10-08T01:55:12.4411936Z".to_string()
    );
    // Fresh: not asked again; full: asked, but minutes only for titles
    // played since.
    assert!(!xbox.refresh(false, "en").await.unwrap());
    let batches = |s: &TestServer| s.requests().iter().filter(|r| r.path == "/batch").count();
    assert_eq!(batches(&s), 1);
    assert!(!xbox.refresh(true, "en").await.unwrap());
    assert_eq!(batches(&s), 1);

    let list = xbox.achievements(&app, "en").await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].points, 10);
    assert!(
        xbox.achievements("xbox:Other_x", "en")
            .await
            .unwrap()
            .is_empty()
    );

    // Read back from disk by a new instance.
    let again = account(dir.path(), &s);
    again.load().await;
    assert_eq!(again.user().unwrap().account_id, "25");
    assert_eq!(again.titles().len(), 1);

    xbox.logout().await.unwrap();
    assert!(xbox.user().is_none() && xbox.titles().is_empty());
    assert!(!dir.path().join("config/xbox-account.json").exists());
}

#[tokio::test]
async fn friends_are_read_on_request_and_dropped_at_sign_out() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(true);
    let xbox = account(dir.path(), &s);
    assert!(xbox.friends(false, "en").await.unwrap().is_none());
    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    let people = |s: &TestServer| {
        s.requests()
            .iter()
            .filter(|r| r.path.ends_with("/people"))
            .count()
    };
    let friends = xbox.friends(false, "en").await.unwrap().unwrap();
    assert_eq!(friends.list.len(), 1);
    assert_eq!(friends.list[0].gamertag, "Wingmate");
    assert_eq!(friends.list[0].playing.as_deref(), Some("Sky Racer"));
    // Fresh: not asked again unless forced.
    xbox.friends(false, "en").await.unwrap();
    assert_eq!(people(&s), 1);
    xbox.friends(true, "en").await.unwrap();
    assert_eq!(people(&s), 2);

    xbox.logout().await.unwrap();
    assert!(xbox.friends(false, "en").await.unwrap().is_none());
    assert!(xbox.friends_identity().is_none());
    let cache = xbox.friends.read().cache.clone();
    assert!(!cache.lock().await.is_fresh(), "nothing kept");
    assert_eq!(people(&s), 2);
}

#[tokio::test]
async fn late_xbox_friends_cannot_overwrite_the_new_accounts_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(AtomicU64::new(25));
    let s = server_for_xuid(true, owner.clone());
    let xbox = account(dir.path(), &s);
    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    let first = xbox.friends(false, "en").await.unwrap().unwrap();
    assert_eq!(first.list[0].gamertag, "Wingmate");
    let mut old = std::pin::pin!(xbox.friends(true, "en"));
    assert!(futures::poll!(old.as_mut()).is_pending());

    owner.store(26, Ordering::Relaxed);
    let _ = xbox.login_flow();
    xbox.login("M.C1.ijklmnop").await.unwrap();
    assert_eq!(xbox.friends_identity().unwrap().0, "26");
    let new = xbox.friends(false, "en").await.unwrap().unwrap();
    assert!(new.list.is_empty());
    assert!(old.await.unwrap().is_none());
    let cached = xbox.friends(false, "en").await.unwrap().unwrap();
    assert_eq!(cached.read_at, new.read_at);
    assert!(cached.list.is_empty());
}

#[tokio::test]
async fn a_new_xbox_sign_in_discards_pending_and_cached_friends_even_for_the_same_xuid() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(true);
    let xbox = account(dir.path(), &s);
    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    let old = xbox.friends_identity().unwrap();
    xbox.friends(false, "en").await.unwrap().unwrap();
    let cache = xbox.friends.read().cache.clone();
    let guard = cache.lock().await;
    let mut waiting = std::pin::pin!(xbox.friends(false, "en"));
    assert!(futures::poll!(waiting.as_mut()).is_pending());

    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    let new = xbox.friends_identity().unwrap();
    assert_eq!(old.0, new.0);
    assert_ne!(old.1, new.1);
    drop(guard);
    assert!(waiting.await.unwrap().is_none());
    xbox.friends(false, "en").await.unwrap().unwrap();
    assert_eq!(
        s.requests()
            .iter()
            .filter(|r| r.path.ends_with("/people"))
            .count(),
        2
    );
}

#[tokio::test]
async fn a_refused_refresh_token_expires_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(false);
    let xbox = account(dir.path(), &s);
    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    // The XSTS session in memory runs out.
    *xbox.session.lock().await = None;
    let e = xbox.refresh(true, "en").await.unwrap_err();
    let expired = SessionExpired::of(&e).expect("an expired sign-in");
    assert_eq!(expired.runner, Runner::Launchers);
    assert!(xbox.friends_identity().is_none());
    assert_eq!(
        xbox.status().expired.as_deref(),
        Some("The user could not be signed in.")
    );
    // Nothing more is asked until the user signs in again.
    assert!(!xbox.refresh(true, "en").await.unwrap());
}

#[tokio::test]
async fn a_code_needs_the_sign_in_it_came_from() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(true);
    let xbox = account(dir.path(), &s);
    assert!(xbox.login("M.C1.abcdefgh").await.is_err());
    let off = XboxAccount::with_client(dir.path(), dir.path(), None);
    assert_eq!(off.login_flow(), LoginFlow::None);
    assert!(!off.status().available);
}

const MINESWEEPER: &str = "Microsoft.MicrosoftMinesweeper_8wekyb3d8bbwe";

/// The title history as a real account sent it (values redacted): one
/// package family under two title ids, with the same product id.
fn two_records() -> serde_json::Value {
    serde_json::json!({"titles": [
        {"titleId": "1889321756", "pfn": MINESWEEPER, "name": "Microsoft Minesweeper",
         "type": "Game", "devices": ["PC"], "productId": "9WZDNCRFHWCN",
         "images": [{"type": "Poster", "url": "https://img/new-poster"}],
         "titleHistory": {"lastTimePlayed": "2026-10-20T18:00:00.1234567Z"}},
        {"titleId": "1297290226", "pfn": MINESWEEPER, "name": "Microsoft Minesweeper",
         "type": "Game", "devices": ["PC"], "productId": "9WZDNCRFHWCN",
         "images": [{"type": "Poster", "url": "https://img/old-poster"},
                    {"type": "SuperHeroArt", "url": "https://img/old-hero"}],
         "titleHistory": {"lastTimePlayed": "2024-02-01T10:00:00Z"}}
    ]})
}

#[test]
fn one_game_listed_under_two_title_ids_is_one_game() {
    let hub: Vec<Title> = serde_json::from_value(two_records()["titles"].clone()).unwrap();
    let records: Vec<&Title> = hub.iter().collect();
    // The older record keeps no minutes, the newer one 2.
    let stats = HashMap::from([
        (
            "1297290226".to_string(),
            TitleStat {
                minutes: None,
                ..Default::default()
            },
        ),
        (
            "1889321756".to_string(),
            TitleStat {
                minutes: Some(2),
                ..Default::default()
            },
        ),
    ]);
    let titles = merge_titles(&records, &stats);
    assert_eq!(titles.len(), 1);
    let game = &titles[0];
    assert_eq!(game.app_name(), format!("xbox:{MINESWEEPER}"));
    assert_eq!(game.title_ids, ["1889321756", "1297290226"]);
    assert_eq!(game.title_id, "1889321756");
    assert_eq!(game.minutes, Some(2));
    assert_eq!(
        game.last_played.as_deref(),
        Some("2026-10-20T18:00:00.1234567Z")
    );
    // Art from the newest record; the older one fills what it lacks.
    assert_eq!(game.cover.as_deref(), Some("https://img/new-poster"));
    assert_eq!(game.background.as_deref(), Some("https://img/old-hero"));
    // Both records counting time add up.
    let both = HashMap::from([
        (
            "1297290226".to_string(),
            TitleStat {
                minutes: Some(30),
                ..Default::default()
            },
        ),
        (
            "1889321756".to_string(),
            TitleStat {
                minutes: Some(2),
                ..Default::default()
            },
        ),
    ]);
    assert_eq!(merge_titles(&records, &both)[0].minutes, Some(32));
}

#[tokio::test]
async fn the_account_lists_a_game_with_two_title_ids_once() {
    let dir = tempfile::tempdir().unwrap();
    let s = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or_default().to_string();
        let body = String::from_utf8_lossy(&req.body).to_string();
        match path.as_str() {
            "/oauth20_token.srf" => Resp::json(serde_json::json!({
                "access_token": "access", "refresh_token": "refresh", "expires_in": 3600
            })),
            "/user/authenticate" => Resp::json(serde_json::json!({
                "Token": "user", "DisplayClaims": {"xui": [{"uhs": "h"}]}
            })),
            "/xsts/authorize" => Resp::json(serde_json::json!({
                "Token": "xsts", "NotAfter": "2099-01-01T00:00:00Z",
                "DisplayClaims": {"xui": [{"uhs": "h", "xid": "25", "gtg": "Pilot"}]}
            })),
            p if p.contains("/titlehistory/") => Resp::json(two_records()),
            "/batch" if body.contains("1889321756") => {
                Resp::json(serde_json::json!({"statlistscollection": [
                    {"stats": [{"name": "MinutesPlayed", "value": "2"}]}]}))
            }
            "/batch" => Resp::json(serde_json::json!({"statlistscollection": [{"stats": []}]})),
            p if p.ends_with("/achievements") => {
                assert!(
                    req.path.contains("titleId=1889321756%2C1297290226"),
                    "{}",
                    req.path
                );
                Resp::json(serde_json::json!({"achievements": [
                    {"id": "1", "name": "Sweeper", "progressState": "NotStarted"},
                    {"id": "1", "name": "Sweeper", "progressState": "Achieved",
                     "progression": {"timeUnlocked": "2024-02-01T10:00:00Z"}},
                    {"id": "2", "name": "Expert", "progressState": "NotStarted"}
                ]}))
            }
            _ => Resp::status(404),
        }
    });
    let xbox = account(dir.path(), &s);
    let _ = xbox.login_flow();
    xbox.login("M.C1.abcdefgh").await.unwrap();
    xbox.refresh(true, "en").await.unwrap();
    let app = format!("xbox:{MINESWEEPER}");
    assert_eq!(xbox.titles().len(), 1);
    assert_eq!(xbox.playtime(), HashMap::from([(app.clone(), 2)]));
    let list = xbox.achievements(&app, "en").await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().find(|a| a.id == "1").unwrap().is_unlocked());
    // Asked again with nothing played since: no minutes asked, not
    // even for the record that keeps none.
    let batches = |s: &TestServer| s.requests().iter().filter(|r| r.path == "/batch").count();
    assert_eq!(batches(&s), 2);
    xbox.refresh(true, "en").await.unwrap();
    assert_eq!(batches(&s), 2);
}

#[tokio::test]
async fn sealed_unreadable_account_keeps_cached_titles() {
    let dir = tempfile::tempdir().unwrap();
    let s = TestServer::start(|_| Resp::status(404));
    let xbox = account(dir.path(), &s);
    let cached = TitlesFile {
        xuid: "25".into(),
        at: 100,
        titles: vec![AccountTitle {
            title_id: "1297290226".into(),
            pfn: MINESWEEPER.into(),
            name: "Microsoft Minesweeper".into(),
            minutes: Some(15),
            ..Default::default()
        }],
        ..Default::default()
    };
    json_store::write(&xbox.titles_file, &cached).unwrap();

    // Missing account file discards stale cached titles.
    xbox.load().await;
    assert!(xbox.titles().is_empty());

    // Sealed account file (unreadable without keyring) retains cached titles.
    std::fs::create_dir_all(xbox.account_file.parent().unwrap()).unwrap();
    std::fs::write(
        &xbox.account_file,
        r#"{"irori_sealed":1,"nonce":"AAAAAAAAAAAAAAAA","data":"AAAA"}"#,
    )
    .unwrap();
    xbox.load().await;
    assert!(xbox.user().is_none());
    assert_eq!(xbox.titles().len(), 1);
    assert_eq!(xbox.titles()[0].name, "Microsoft Minesweeper");
}
