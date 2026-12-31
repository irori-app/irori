use super::*;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::{
    ArtSlotKind, CancellationToken, GameInfo, GameOverrides, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LoginFlow, Outcome, RemoveArgs, Runner, Store,
    UpdateRequest, UserInfo, async_trait,
};
use irori_extras::steamgrid::{ApiKey, Endpoints};
use irori_settings_schema::{LaunchRequest, OpContext};
use irori_test_server::{Resp, TestServer};

struct PriorityStore {
    runner: Runner,
    games: Vec<Arc<GameInfo>>,
}

impl PriorityStore {
    fn new(runner: Runner, games: Vec<GameInfo>) -> Self {
        Self {
            runner,
            games: games.into_iter().map(Arc::new).collect(),
        }
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for PriorityStore {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo::default())
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

#[derive(Clone, Copy)]
struct SgdbAssets {
    game_id: u64,
    title: &'static str,
    cover: Option<&'static str>,
    square: Option<&'static str>,
    wide: Option<&'static str>,
    background: Option<&'static str>,
    logo: Option<&'static str>,
    icon: Option<&'static str>,
}

fn sgdb_image_resp(url: Option<&str>) -> Resp {
    let data = match url {
        Some(u) => serde_json::json!([{
            "id": 1,
            "url": u,
            "thumb": u,
            "width": 600,
            "height": 900
        }]),
        None => serde_json::json!([]),
    };
    Resp::json(serde_json::json!({ "success": true, "data": data }))
}

fn start_sgdb_server(assets: SgdbAssets) -> TestServer {
    TestServer::start(move |req| {
        if req.path.starts_with("/search/autocomplete/") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": assets.game_id, "name": assets.title }]
            }))
        } else if req
            .path
            .starts_with(&format!("/grids/game/{}", assets.game_id))
        {
            if req.path.contains("600x900") {
                sgdb_image_resp(assets.cover)
            } else if req.path.contains("512x512") {
                sgdb_image_resp(assets.square)
            } else if req.path.contains("920x430") {
                sgdb_image_resp(assets.wide)
            } else {
                Resp::status(404)
            }
        } else if req
            .path
            .starts_with(&format!("/heroes/game/{}", assets.game_id))
        {
            sgdb_image_resp(assets.background)
        } else if req
            .path
            .starts_with(&format!("/logos/game/{}", assets.game_id))
        {
            sgdb_image_resp(assets.logo)
        } else if req
            .path
            .starts_with(&format!("/icons/game/{}", assets.game_id))
        {
            sgdb_image_resp(assets.icon)
        } else {
            Resp::status(404)
        }
    })
}

fn setup_backend(
    game: GameInfo,
    order: &[&str],
    server: &TestServer,
    api_key: Option<&str>,
) -> MetadataService {
    crate::tests::isolate_paths();
    let runner = game.runner();
    let store = Arc::new(PriorityStore::new(runner, vec![game]));
    let backend = MetadataService::start_for_tests(move |_, _| {
        vec![store as irori_settings_schema::DynStore]
    })
    .unwrap();
    backend.settings.update_app(|s| {
        s.vndb = false;
        s.wikipedia = false;
        s.lutris = false;
        s.gamedb = false;
        s.igdb = false;
        s.launchbox = false;
        s.metadata_order = order.iter().map(|v| (*v).to_owned()).collect();
    });
    backend.set_steamgrid_endpoints(Endpoints {
        base: server.url(""),
    });
    backend.set_test_steamgrid_key(api_key.and_then(ApiKey::new));
    backend.rebuild_library();
    backend
}

#[test]
fn priorities_per_field() {
    let mut s = Selection::default();
    s.take(
        "VNDB",
        ExtraInfo {
            description: Some("novel".into()),
            ..Default::default()
        },
    );
    s.take(
        "Store",
        ExtraInfo {
            description: Some("store".into()),
            art_cover: Some("cover".into()),
            ..Default::default()
        },
    );
    let mut result = ExtraInfo::default();
    let origins = s.apply(&mut result);
    assert_eq!(result.description.as_deref(), Some("novel"));
    assert_eq!(result.art_cover.as_deref(), Some("cover"));
    assert_eq!(origins["description"], "VNDB");
    assert_eq!(origins["art_cover"], "Store");
}

#[tokio::test]
async fn steamgrid_first_overrides_store_artwork_and_falls_back_on_partial_hits() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "sgdb-prio-override".into(),
        title: "Hades".into(),
        art_cover: Some("https://store.example/hades-cover.jpg".into()),
        art_square: Some("https://store.example/hades-square.jpg".into()),
        art_wide: Some("https://store.example/hades-wide.jpg".into()),
        art_background: Some("https://store.example/hades-bg.jpg".into()),
        art_logo: Some("https://store.example/hades-logo.png".into()),
        art_icon: Some("https://store.example/hades-icon.png".into()),
        ..Default::default()
    };
    let id = game.id();
    let server = start_sgdb_server(SgdbAssets {
        game_id: 1001,
        title: "Hades",
        cover: Some("https://cdn2.steamgriddb.com/grid/hades-cover.png"),
        square: None,
        wide: None,
        background: Some("https://cdn2.steamgriddb.com/hero/hades-bg.png"),
        logo: Some("https://cdn2.steamgriddb.com/logo/hades-logo.png"),
        icon: None,
    });
    let backend = setup_backend(
        game,
        &["SteamGridDB", "Store"],
        &server,
        Some("test-sgdb-priority-key"),
    );

    let report = backend
        .refresh_ordered_library(std::slice::from_ref(&id), CancellationToken::new(), |_| {})
        .await;
    assert_eq!(report.filled_games, 1);
    assert!(!report.cancelled);
    assert!(!report.offline);

    let refreshed = backend.game(&id).unwrap();
    assert_eq!(
        refreshed.art_cover.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/hades-cover.png")
    );
    assert_eq!(
        refreshed.art_background.as_deref(),
        Some("https://cdn2.steamgriddb.com/hero/hades-bg.png")
    );
    assert_eq!(
        refreshed.art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/hades-logo.png")
    );
    assert_eq!(
        refreshed.art_square.as_deref(),
        Some("https://store.example/hades-square.jpg")
    );
    assert_eq!(
        refreshed.art_wide.as_deref(),
        Some("https://store.example/hades-wide.jpg")
    );
    assert_eq!(
        refreshed.art_icon.as_deref(),
        Some("https://store.example/hades-icon.png")
    );

    // Reorder back to Store-first and verify refresh_ordered_library restores Store art.
    backend.settings.update_app(|s| {
        s.metadata_order = vec!["Store".into(), "SteamGridDB".into()];
    });
    let restored_report = backend
        .refresh_ordered_library(std::slice::from_ref(&id), CancellationToken::new(), |_| {})
        .await;
    assert_eq!(restored_report.filled_games, 1);

    let restored = backend.game(&id).unwrap();
    assert_eq!(
        restored.art_cover.as_deref(),
        Some("https://store.example/hades-cover.jpg")
    );
    assert_eq!(
        restored.art_square.as_deref(),
        Some("https://store.example/hades-square.jpg")
    );
    assert_eq!(
        restored.art_wide.as_deref(),
        Some("https://store.example/hades-wide.jpg")
    );
    assert_eq!(
        restored.art_background.as_deref(),
        Some("https://store.example/hades-bg.jpg")
    );
    assert_eq!(
        restored.art_logo.as_deref(),
        Some("https://store.example/hades-logo.png")
    );
    assert_eq!(
        restored.art_icon.as_deref(),
        Some("https://store.example/hades-icon.png")
    );
}

#[tokio::test]
async fn store_first_preserves_store_artwork_and_only_queries_missing_slots() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "sgdb-prio-store-first".into(),
        title: "Hollow Knight".into(),
        art_cover: Some("https://store.example/hk-cover.jpg".into()),
        art_wide: Some("https://store.example/hk-wide.jpg".into()),
        art_background: Some("https://store.example/hk-bg.jpg".into()),
        ..Default::default()
    };
    let id = game.id();
    let server = start_sgdb_server(SgdbAssets {
        game_id: 1002,
        title: "Hollow Knight",
        cover: Some("https://cdn2.steamgriddb.com/grid/hk-cover.png"),
        square: Some("https://cdn2.steamgriddb.com/grid/hk-square.png"),
        wide: Some("https://cdn2.steamgriddb.com/grid/hk-wide.png"),
        background: Some("https://cdn2.steamgriddb.com/hero/hk-bg.png"),
        logo: Some("https://cdn2.steamgriddb.com/logo/hk-logo.png"),
        icon: Some("https://cdn2.steamgriddb.com/icon/hk-icon.png"),
    });
    let backend = setup_backend(
        game,
        &["Store", "SteamGridDB"],
        &server,
        Some("test-sgdb-priority-key"),
    );

    let info = backend.extra_info(&id).await.unwrap();
    assert_eq!(
        info.art_cover.as_deref(),
        Some("https://store.example/hk-cover.jpg")
    );
    assert_eq!(
        info.art_wide.as_deref(),
        Some("https://store.example/hk-wide.jpg")
    );
    assert_eq!(
        info.art_background.as_deref(),
        Some("https://store.example/hk-bg.jpg")
    );
    assert_eq!(
        info.art_square.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/hk-square.png")
    );
    assert_eq!(
        info.art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/hk-logo.png")
    );
    assert_eq!(
        info.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/hk-icon.png")
    );

    let paths: Vec<String> = server.requests().into_iter().map(|r| r.path).collect();
    assert!(
        !paths.iter().any(|p| p.contains("600x900")),
        "Store-populated cover slot must not be queried on SteamGridDB: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.contains("920x430")),
        "Store-populated wide slot must not be queried on SteamGridDB: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.starts_with("/heroes/game/")),
        "Store-populated background slot must not be queried on SteamGridDB: {paths:?}"
    );
    assert!(paths.iter().any(|p| p.contains("512x512")));
    assert!(paths.iter().any(|p| p.starts_with("/logos/game/")));
    assert!(paths.iter().any(|p| p.starts_with("/icons/game/")));
}

#[tokio::test]
async fn steamgrid_first_respects_cleared_slots_and_preserves_custom_overrides() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "sgdb-prio-cleared-custom".into(),
        title: "Dead Cells".into(),
        art_cover: Some("https://store.example/dc-cover.jpg".into()),
        art_square: Some("https://store.example/dc-square.jpg".into()),
        art_wide: Some("https://store.example/dc-wide.jpg".into()),
        art_background: Some("https://store.example/dc-bg.jpg".into()),
        art_icon: Some("https://store.example/dc-icon.png".into()),
        ..Default::default()
    };
    let id = game.id();
    let server = start_sgdb_server(SgdbAssets {
        game_id: 1003,
        title: "Dead Cells",
        cover: Some("https://cdn2.steamgriddb.com/grid/dc-cover.png"),
        square: Some("https://cdn2.steamgriddb.com/grid/dc-square.png"),
        wide: Some("https://cdn2.steamgriddb.com/grid/dc-wide.png"),
        background: Some("https://cdn2.steamgriddb.com/hero/dc-bg.png"),
        logo: Some("https://cdn2.steamgriddb.com/logo/dc-logo.png"),
        icon: Some("https://cdn2.steamgriddb.com/icon/dc-icon.png"),
    });
    let backend = setup_backend(
        game,
        &["SteamGridDB", "Store"],
        &server,
        Some("test-sgdb-priority-key"),
    );

    let mut cleared = BTreeSet::new();
    cleared.insert(ArtSlotKind::Logo);
    backend.userdata.set_overrides(
        &id,
        GameOverrides {
            art_cover: Some("https://user.example/custom-dc-cover.png".into()),
            cleared_art: cleared,
            ..Default::default()
        },
    );
    backend.rebuild_library();

    let report = backend
        .refresh_ordered_library(std::slice::from_ref(&id), CancellationToken::new(), |_| {})
        .await;
    assert_eq!(report.filled_games, 1);

    let updated = backend.game(&id).unwrap();
    assert_eq!(
        updated.art_cover.as_deref(),
        Some("https://user.example/custom-dc-cover.png")
    );
    assert_eq!(updated.art_logo, None);
    assert_eq!(
        updated.art_square.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/dc-square.png")
    );
    assert_eq!(
        updated.art_wide.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/dc-wide.png")
    );
    assert_eq!(
        updated.art_background.as_deref(),
        Some("https://cdn2.steamgriddb.com/hero/dc-bg.png")
    );
    assert_eq!(
        updated.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/dc-icon.png")
    );

    let paths: Vec<String> = server.requests().into_iter().map(|r| r.path).collect();
    assert!(
        !paths.iter().any(|p| p.contains("600x900")),
        "Custom-overridden cover slot must not be queried on SteamGridDB: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.starts_with("/logos/game/")),
        "Cleared logo slot must not be queried on SteamGridDB: {paths:?}"
    );
    assert!(paths.iter().any(|p| p.contains("512x512")));
    assert!(paths.iter().any(|p| p.contains("920x430")));
    assert!(paths.iter().any(|p| p.starts_with("/heroes/game/")));
    assert!(paths.iter().any(|p| p.starts_with("/icons/game/")));
    assert_eq!(
        backend.learned_art_slot(&id, ArtSlotKind::Cover).as_deref(),
        Some("https://store.example/dc-cover.jpg"),
        "Custom cover override must not cause SteamGridDB cover to be learned"
    );
    assert_eq!(backend.learned_art_slot(&id, ArtSlotKind::Logo), None);
}

#[tokio::test]
async fn steamgrid_first_without_api_key_falls_back_to_store() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "sgdb-prio-no-key".into(),
        title: "Celeste".into(),
        art_cover: Some("https://store.example/celeste-cover.jpg".into()),
        art_square: Some("https://store.example/celeste-square.jpg".into()),
        art_wide: Some("https://store.example/celeste-wide.jpg".into()),
        art_background: Some("https://store.example/celeste-bg.jpg".into()),
        art_logo: Some("https://store.example/celeste-logo.png".into()),
        art_icon: Some("https://store.example/celeste-icon.png".into()),
        ..Default::default()
    };
    let id = game.id();
    let server = start_sgdb_server(SgdbAssets {
        game_id: 1004,
        title: "Celeste",
        cover: Some("https://cdn2.steamgriddb.com/grid/celeste-cover.png"),
        square: Some("https://cdn2.steamgriddb.com/grid/celeste-square.png"),
        wide: Some("https://cdn2.steamgriddb.com/grid/celeste-wide.png"),
        background: Some("https://cdn2.steamgriddb.com/hero/celeste-bg.png"),
        logo: Some("https://cdn2.steamgriddb.com/logo/celeste-logo.png"),
        icon: Some("https://cdn2.steamgriddb.com/icon/celeste-icon.png"),
    });
    let backend = setup_backend(game, &["SteamGridDB", "Store"], &server, None);

    let info = backend.extra_info(&id).await.unwrap();
    assert!(server.requests().is_empty());
    assert_eq!(
        info.art_cover.as_deref(),
        Some("https://store.example/celeste-cover.jpg")
    );
    assert_eq!(
        info.art_square.as_deref(),
        Some("https://store.example/celeste-square.jpg")
    );
    assert_eq!(
        info.art_wide.as_deref(),
        Some("https://store.example/celeste-wide.jpg")
    );
    assert_eq!(
        info.art_background.as_deref(),
        Some("https://store.example/celeste-bg.jpg")
    );
    assert_eq!(
        info.art_logo.as_deref(),
        Some("https://store.example/celeste-logo.png")
    );
    assert_eq!(
        info.art_icon.as_deref(),
        Some("https://store.example/celeste-icon.png")
    );

    let game_after = backend.game(&id).unwrap();
    assert_eq!(
        game_after.art_cover.as_deref(),
        Some("https://store.example/celeste-cover.jpg")
    );
    assert_eq!(
        game_after.art_background.as_deref(),
        Some("https://store.example/celeste-bg.jpg")
    );
}

#[tokio::test]
async fn find_missing_artwork_still_skips_populated_store_slots() {
    let game = GameInfo {
        runner: Some(Runner::Gog),
        app_name: "sgdb-prio-find-missing".into(),
        title: "Ori".into(),
        art_cover: Some("https://store.example/ori-cover.jpg".into()),
        art_background: Some("https://store.example/ori-bg.jpg".into()),
        ..Default::default()
    };
    let id = game.id();
    let server = start_sgdb_server(SgdbAssets {
        game_id: 1005,
        title: "Ori",
        cover: Some("https://cdn2.steamgriddb.com/grid/ori-cover.png"),
        square: Some("https://cdn2.steamgriddb.com/grid/ori-square.png"),
        wide: Some("https://cdn2.steamgriddb.com/grid/ori-wide.png"),
        background: Some("https://cdn2.steamgriddb.com/hero/ori-bg.png"),
        logo: Some("https://cdn2.steamgriddb.com/logo/ori-logo.png"),
        icon: Some("https://cdn2.steamgriddb.com/icon/ori-icon.png"),
    });
    let backend = setup_backend(
        game,
        &["SteamGridDB", "Store"],
        &server,
        Some("test-sgdb-priority-key"),
    );

    let report = backend
        .find_missing_artwork(
            std::slice::from_ref(&id),
            true,
            CancellationToken::new(),
            |_| {},
            None,
        )
        .await;
    assert_eq!(report.filled_games, 1);
    assert!(!report.cancelled);

    let updated = backend.game(&id).unwrap();
    assert_eq!(
        updated.art_cover.as_deref(),
        Some("https://store.example/ori-cover.jpg")
    );
    assert_eq!(
        updated.art_background.as_deref(),
        Some("https://store.example/ori-bg.jpg")
    );
    assert_eq!(
        updated.art_square.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/ori-square.png")
    );
    assert_eq!(
        updated.art_wide.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/ori-wide.png")
    );
    assert_eq!(
        updated.art_logo.as_deref(),
        Some("https://cdn2.steamgriddb.com/logo/ori-logo.png")
    );
    assert_eq!(
        updated.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/ori-icon.png")
    );

    let paths: Vec<String> = server.requests().into_iter().map(|r| r.path).collect();
    assert!(
        !paths.iter().any(|p| p.contains("600x900")),
        "find_missing_artwork must not query SGDB for existing cover: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.starts_with("/heroes/game/")),
        "find_missing_artwork must not query SGDB for existing background: {paths:?}"
    );
}
