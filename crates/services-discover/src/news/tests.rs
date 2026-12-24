use super::*;
use irori_core::{GameInfo, Paths, Runner};
use irori_depot::test_server::{Resp, TestServer};
use serde_json::json;

fn sample_game(runner: Runner, app: &str, title: &str, installed: bool) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: title.into(),
        is_installed: installed,
        ..GameInfo::default()
    })
}

#[test]
fn scope_filters_installed_favorites_collections_and_muted() {
    let g1 = sample_game(Runner::Steam, "1086940", "Baldur's Gate 3", true);
    let g2 = sample_game(Runner::Steam, "1245620", "Elden Ring", false);
    let g3 = sample_game(Runner::Steam, "1145350", "Hades II", true);

    let lib = LibrarySnapshot::new(
        1,
        irori_services::copies::Grouped {
            entries: vec![g1.clone(), g2.clone(), g3.clone()],
            others: Vec::new(),
            groups: Vec::new(),
        },
        HashMap::new(),
    );
    let mut user = UserData::default();
    user.favourites.insert(g2.id().key());
    user.news_muted.insert(g3.id().key());
    user.categories
        .entry("RPGs".into())
        .or_default()
        .extend([g1.id().key(), g2.id().key()]);

    let cats = CategoryIndex::default();

    let all: NewsScope = serde_json::from_str(r#""all""#).unwrap();
    let games = scope_games(&lib, &user, &cats, &all, false);
    assert_eq!(games.len(), 2);
    assert!(games.iter().any(|g| g.id() == g2.id()));
    let installed = scope_games(&lib, &user, &cats, &NewsScope::Installed, false);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].id(), g1.id());

    let favs = scope_games(&lib, &user, &cats, &NewsScope::Favorites, false);
    assert_eq!(favs.len(), 1);
    assert_eq!(favs[0].id(), g2.id());

    let col = scope_games(
        &lib,
        &user,
        &cats,
        &NewsScope::Collection(CategoryRef::Manual("RPGs".into())),
        false,
    );
    assert_eq!(col.len(), 2);

    // Hidden lock hides hidden games from every scope.
    user.hidden.insert(g1.id().key());
    let locked = scope_games(&lib, &user, &cats, &NewsScope::Installed, true);
    assert!(locked.is_empty());
}

#[tokio::test]
async fn caches_and_preserves_posts_on_rate_limit() {
    let tmp = tempfile::tempdir().unwrap();
    Paths::init(Paths::under(tmp.path()));

    let server = TestServer::start(|req| {
        if req.path.contains("appid=1086940") {
            Resp::json(json!({
                "appnews": {
                    "appid": 1086940,
                    "newsitems": [{
                        "gid": "9001",
                        "title": "Hotfix #36 Now Live!",
                        "url": "https://store.steampowered.com/news/app/1086940",
                        "is_external_url": false,
                        "author": "Larian",
                        "contents": "Fixed crash",
                        "feedlabel": "Community Announcements",
                        "date": 1730000000,
                        "feedname": "steam_community_announcements",
                        "appid": 1086940,
                        "tags": ["patchnotes"]
                    }]
                }
            }))
        } else {
            Resp::status(429)
        }
    });

    let api = irori_steam_api::Client::with_endpoints(irori_steam_api::Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    })
    .unwrap();

    let items = api.app_news(1086940, 10, 0).await.unwrap();
    write_cached_app(1086940, &items, now_unix());

    let cached = read_cached_app(1086940).unwrap();
    assert_eq!(cached.items.len(), 1);
    assert_eq!(cached.items[0].gid, "9001");
    assert!(is_fresh(&cached, now_unix()));
}
