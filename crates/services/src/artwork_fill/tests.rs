//! Deterministic offline tests for automatic/bulk missing-artwork lookup,
//! tombstone respect, negative-match memory, cancellation, and 1-click Undo.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{
    ArtSlotKind, ExtraInfo, GameInfo, GameOverrides, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
    RemoveArgs, Runner, Store, UpdateRequest, UserInfo, async_trait,
};
use irori_depot::test_server::{Resp, TestServer};
use irori_extras::steamgrid::{ApiKey, Endpoints};
use parking_lot::RwLock;

use super::*;

struct StaticStore {
    runner: Runner,
    games: RwLock<Vec<Arc<GameInfo>>>,
}

impl StaticStore {
    fn new(runner: Runner, games: Vec<GameInfo>) -> Self {
        Self {
            runner,
            games: RwLock::new(games.into_iter().map(Arc::new).collect()),
        }
    }
}

#[async_trait]
impl Store for StaticStore {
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
        self.games.read().clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games
            .read()
            .iter()
            .find(|g| g.app_name == app_name)
            .cloned()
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

fn mock_sgdb_server(match_title: bool) -> TestServer {
    TestServer::start(move |req| {
        if !match_title {
            return Resp::json(serde_json::json!({ "success": true, "data": [] }));
        }
        if req.path.starts_with("/search/autocomplete/") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 777, "name": "Tibia", "types": [], "release_date": 852076800 }]
            }))
        } else if req.path.starts_with("/grids/game/777") {
            let is_wide = req.path.contains("920x430");
            let url = if is_wide {
                "https://cdn2.steamgriddb.com/grid/tibia-wide.png"
            } else {
                "https://cdn2.steamgriddb.com/grid/tibia-cover.png"
            };
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 1, "url": url, "thumb": url, "width": 600, "height": 900, "score": 10 }]
            }))
        } else if req.path.starts_with("/heroes/game/777") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 2, "url": "https://cdn2.steamgriddb.com/hero/tibia.png", "thumb": "", "width": 1920, "height": 620, "score": 10 }]
            }))
        } else if req.path.starts_with("/logos/game/777") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 3, "url": "https://cdn2.steamgriddb.com/logo/tibia.png", "thumb": "", "width": 800, "height": 300, "score": 10 }]
            }))
        } else if req.path.starts_with("/icons/game/777") {
            Resp::json(serde_json::json!({
                "success": true,
                "data": [{ "id": 4, "url": "https://cdn2.steamgriddb.com/icon/tibia.png", "thumb": "", "width": 256, "height": 256, "score": 10 }]
            }))
        } else {
            Resp::status(404)
        }
    })
}

#[test]
fn cleared_art_excludes_slots_from_missing_check() {
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "tibia".into(),
        title: "Tibia".into(),
        art_cover: Some("https://img/cover.jpg".into()),
        art_background: Some("https://img/bg.jpg".into()),
        art_wide: Some("https://img/wide.jpg".into()),
        art_logo: Some("https://img/logo.png".into()),
        ..Default::default()
    };
    assert!(has_missing_artwork(&game, None));
    let mut cleared = BTreeSet::new();
    cleared.insert(ArtSlotKind::Icon);
    let overrides = GameOverrides {
        cleared_art: cleared,
        ..Default::default()
    };
    assert!(!has_missing_artwork(&game, Some(&overrides)));
}

#[tokio::test]
async fn find_missing_artwork_fills_empty_slots_respects_cleared_and_undoes() {
    crate::tests::isolate_paths();
    let app = format!("tibia-fill-{}", irori_core::util::unix_now());
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: app.clone(),
        title: "Tibia".into(),
        // Existing store/user cover MUST NOT be replaced.
        art_cover: Some("https://store.example/existing-cover.jpg".into()),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Sideload, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.settings.update_app(|s| {
        s.gamedb = false;
        s.lutris = false;
        s.igdb = false;
    });
    let server = mock_sgdb_server(true);
    backend.set_steamgrid_endpoints(Endpoints {
        base: server.url(""),
    });
    backend.set_test_steamgrid_key(ApiKey::new("test-key-artwork-fill"));

    // Mark Logo as explicitly cleared by the user so it must stay empty.
    let mut cleared = BTreeSet::new();
    cleared.insert(ArtSlotKind::Logo);
    backend.userdata.set_overrides(
        &id,
        GameOverrides {
            cleared_art: cleared,
            ..Default::default()
        },
    );
    backend.rebuild_library();

    assert_eq!(backend.missing_artwork_backlog_count(), 1);
    let cancel = CancellationToken::new();
    let report = backend
        .find_missing_artwork(std::slice::from_ref(&id), true, cancel, |_| {}, None)
        .await;
    assert_eq!(report.attempted, 1);
    assert_eq!(report.filled_games, 1);
    assert_eq!(report.no_match, 0);
    assert!(!report.cancelled);
    assert_eq!(report.undo_entries.len(), 1);

    let updated = backend.game(&id).unwrap();
    assert_eq!(
        updated.art_cover.as_deref(),
        Some("https://store.example/existing-cover.jpg"),
        "existing cover must never be overwritten"
    );
    assert_eq!(
        updated.art_background.as_deref(),
        Some("https://cdn2.steamgriddb.com/hero/tibia.png")
    );
    assert_eq!(
        updated.art_wide.as_deref(),
        Some("https://cdn2.steamgriddb.com/grid/tibia-wide.png")
    );
    assert_eq!(
        updated.art_icon.as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/tibia.png")
    );
    assert_eq!(
        updated.art_logo, None,
        "cleared_art tombstone must block Logo fill"
    );
    assert_eq!(
        backend.learned_art_slot(&id, ArtSlotKind::Icon).as_deref(),
        Some("https://cdn2.steamgriddb.com/icon/tibia.png")
    );
    assert_eq!(backend.missing_artwork_backlog_count(), 0);

    // Undo restores previous learned artwork state atomically.
    let undo_pairs: Vec<_> = report
        .undo_entries
        .iter()
        .map(|e| (e.key.clone(), e.previous.clone()))
        .collect();
    backend.store_facts.restore_art_batch(&undo_pairs);
    backend.rebuild_library();
    let reverted = backend.game(&id).unwrap();
    assert_eq!(
        reverted.art_cover.as_deref(),
        Some("https://store.example/existing-cover.jpg")
    );
    assert_eq!(reverted.art_background, None);
    assert_eq!(reverted.art_wide, None);
    assert_eq!(reverted.art_icon, None);
    assert_eq!(reverted.art_logo, None);
}

#[tokio::test]
async fn negative_match_memory_skips_rechecks_unless_forced() {
    crate::tests::isolate_paths();
    let app = format!("unknown-miss-{}", irori_core::util::unix_now());
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: app,
        title: "Nonexistent Indie Title XYZ".into(),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Sideload, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.settings.update_app(|s| {
        s.gamedb = false;
        s.lutris = false;
        s.igdb = false;
    });
    let server = mock_sgdb_server(false);
    backend.set_steamgrid_endpoints(Endpoints {
        base: server.url(""),
    });
    backend.set_test_steamgrid_key(ApiKey::new("test-key-miss"));
    backend.rebuild_library();

    assert_eq!(backend.missing_artwork_backlog_count(), 1);
    let report = backend
        .find_missing_artwork(
            std::slice::from_ref(&id),
            false,
            CancellationToken::new(),
            |_| {},
            None,
        )
        .await;
    assert_eq!(report.attempted, 1);
    assert_eq!(report.filled_games, 0);
    assert_eq!(report.no_match, 1);
    assert!(backend.store_facts.is_auto_art_checked(&id.key()));
    // Negative memory excludes the game from automatic/backlog count.
    assert_eq!(backend.missing_artwork_backlog_count(), 0);

    // Non-forced repeat run skips it with zero attempts.
    let repeat = backend
        .find_missing_artwork(
            std::slice::from_ref(&id),
            false,
            CancellationToken::new(),
            |_| {},
            None,
        )
        .await;
    assert_eq!(repeat.attempted, 0);

    // Forced manual retry attempts it again.
    let forced = backend
        .find_missing_artwork(
            std::slice::from_ref(&id),
            true,
            CancellationToken::new(),
            |_| {},
            None,
        )
        .await;
    assert_eq!(forced.attempted, 1);
}

#[tokio::test]
async fn pre_cancelled_run_stops_immediately() {
    crate::tests::isolate_paths();
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "cancel-test".into(),
        title: "Cancel Game".into(),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Sideload, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.rebuild_library();

    let cancel = CancellationToken::new();
    cancel.cancel();
    let report = backend
        .find_missing_artwork(std::slice::from_ref(&id), true, cancel, |_| {}, None)
        .await;
    assert!(report.cancelled);
    assert_eq!(report.filled_games, 0);
}

#[tokio::test]
async fn emulated_game_fills_from_gamedb_and_lutris_wikipedia_service_lookups_work() {
    crate::tests::isolate_paths();
    let app = format!("zelda-oot-{}", irori_core::util::unix_now());
    let game = GameInfo {
        runner: Some(Runner::Emulation),
        app_name: app,
        title: "The Legend of Zelda: Ocarina of Time".into(),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Emulation, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.settings.update_app(|s| {
        s.gamedb = true;
        s.lutris = true;
        s.wikipedia = true;
        s.igdb = false;
    });

    let gamedb_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/buckets/th.json" => Resp::json(serde_json::json!({
                "1029": {
                    "name": "The Legend of Zelda: Ocarina of Time",
                    "slug": "the-legend-of-zelda-ocarina-of-time"
                }
            })),
            "/games/1029.json" => Resp::json(serde_json::json!({
                "id": 1029,
                "name": "The Legend of Zelda: Ocarina of Time",
                "summary": "N64 and Switch classic.",
                "first_release_date": 911606400,
                "platforms": [{ "id": 4, "name": "Nintendo 64" }, { "id": 130, "name": "Nintendo Switch" }],
                "genres": [{ "id": 31, "name": "Adventure" }],
                "involved_companies": [
                    { "company": { "name": "Nintendo EAD" }, "developer": true, "publisher": false },
                    { "company": { "name": "Nintendo" }, "developer": false, "publisher": true }
                ],
                "cover": { "image_id": "co_oot" },
                "artworks": [{ "image_id": "ar_oot" }]
            })),
            _ => Resp::status(404),
        }
    });
    let lutris_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/api/games/zelda-totk" => Resp::json(serde_json::json!({
                "slug": "zelda-totk",
                "name": "The Legend of Zelda: Tears of the Kingdom",
                "year": 2023,
                "description": "Full Lutris detail description.",
                "genres": [{"name": "Adventure"}],
                "coverart": "https://lutris.net/media/totk-cover.jpg",
                "banner_url": "https://lutris.net/media/totk-bg.jpg"
            })),
            _ => Resp::status(404),
        }
    });
    let wiki_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/w/rest.php/v1/search/title" => Resp::json(serde_json::json!({
                "pages": [{
                    "key": "Obscure_ROM",
                    "title": "Obscure ROM",
                    "description": "1996 video game"
                }]
            })),
            "/api/rest_v1/page/summary/Obscure_ROM" => Resp::json(serde_json::json!({
                "type": "standard",
                "title": "Obscure ROM",
                "description": "1996 video game",
                "extract": "Wikipedia description for Obscure ROM."
            })),
            _ => Resp::status(404),
        }
    });

    backend.set_gamedb_endpoints(irori_extras::gamedb::Endpoints {
        base: gamedb_srv.base(),
        pace: std::time::Duration::ZERO,
    });
    backend.set_lutris_endpoints(irori_extras::lutris::Endpoints {
        base: lutris_srv.base(),
        pace: std::time::Duration::ZERO,
    });
    backend.set_wikipedia_endpoints(irori_extras::wikipedia::Endpoints {
        en_base: wiki_srv.base(),
        localized_base: None,
        pace: std::time::Duration::ZERO,
    });
    backend.rebuild_library();

    // 1. Scoped GameDB search filters console-only titles when pc_only = true,
    // and returns them when pc_only = false.
    let pc_hits = backend
        .search_gamedb_scoped("The Legend of Zelda: Ocarina of Time", true, 3)
        .await
        .unwrap();
    assert!(pc_hits.is_empty());
    let all_hits = backend
        .search_gamedb_scoped("The Legend of Zelda: Ocarina of Time", false, 3)
        .await
        .unwrap();
    assert_eq!(all_hits.len(), 1);
    assert_eq!(all_hits[0].id, 1029);

    // 2. Emulated game receives GameDB cover + background via find_missing_artwork.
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
    let updated = backend.game(&id).unwrap();
    assert!(
        updated
            .art_cover
            .as_deref()
            .is_some_and(|u| u.contains("co_oot"))
    );
    assert!(
        updated
            .art_background
            .as_deref()
            .is_some_and(|u| u.contains("ar_oot"))
    );

    // 3. Lutris detail fetch by slug populates description, genres, and background.
    let lutris_full = backend
        .lutris_game_by_slug("zelda-totk")
        .await
        .unwrap()
        .expect("full Lutris record");
    assert_eq!(
        lutris_full.description.as_deref(),
        Some("Full Lutris detail description.")
    );
    assert_eq!(lutris_full.genres, ["Adventure"]);
    assert_eq!(
        lutris_full.background_url.as_deref(),
        Some("https://lutris.net/media/totk-bg.jpg")
    );

    // 4. Wikipedia title lookup returns summary when enabled and None when disabled.
    let wiki = backend
        .wikipedia_summary_for_title("Obscure ROM", Some(1996))
        .await
        .expect("Wikipedia summary");
    assert_eq!(wiki.description, "Wikipedia description for Obscure ROM.");
    backend.settings.update_app(|s| s.wikipedia = false);
    assert!(
        backend
            .wikipedia_summary_for_title("Obscure ROM", Some(1996))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn speculative_libretro_cover_is_replaced_and_metadata_persisted_on_bulk_fill() {
    crate::tests::isolate_paths();
    let app = format!("metroid-spec-{}", irori_core::util::unix_now());
    let game = GameInfo {
        runner: Some(Runner::Emulation),
        app_name: app,
        title: "Metroid Prime".into(),
        // Speculative Libretro URL that would 404 for a non-No-Intro ROM name.
        art_cover: Some(
            "https://thumbnails.libretro.com/Nintendo%20-%20GameCube/Named_Boxarts/Metroid.png"
                .into(),
        ),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Emulation, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.settings.update_app(|s| {
        s.gamedb = true;
        s.lutris = false;
        s.igdb = false;
        s.wikipedia = false;
    });

    let gamedb_srv = TestServer::start(|req| {
        let path = req.path.split('?').next().unwrap_or("");
        match path {
            "/buckets/me.json" => Resp::json(serde_json::json!({
                "1030": {
                    "name": "Metroid Prime",
                    "slug": "metroid-prime"
                }
            })),
            "/games/1030.json" => Resp::json(serde_json::json!({
                "id": 1030,
                "name": "Metroid Prime",
                "summary": "Tallon IV adventure saved during bulk fill.",
                "first_release_date": 1037491200,
                "platforms": [{ "id": 21, "name": "Nintendo GameCube" }],
                "genres": [{ "id": 5, "name": "Shooter" }],
                "involved_companies": [
                    { "company": { "name": "Retro Studios" }, "developer": true, "publisher": false },
                    { "company": { "name": "Nintendo" }, "developer": false, "publisher": true }
                ],
                "cover": { "image_id": "co_mp_verified" },
                "artworks": [{ "image_id": "ar_mp_verified" }]
            })),
            _ => Resp::status(404),
        }
    });
    backend.set_gamedb_endpoints(irori_extras::gamedb::Endpoints {
        base: gamedb_srv.base(),
        pace: std::time::Duration::ZERO,
    });
    backend.rebuild_library();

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

    let updated = backend.game(&id).unwrap();
    assert!(
        updated
            .art_cover
            .as_deref()
            .is_some_and(|u| u.contains("co_mp_verified")),
        "verified GameDB cover must replace speculative Libretro URL: {:?}",
        updated.art_cover
    );
    assert!(
        updated
            .art_background
            .as_deref()
            .is_some_and(|u| u.contains("ar_mp_verified"))
    );
    assert_eq!(updated.developer.as_deref(), Some("Retro Studios"));
    assert_eq!(updated.publisher.as_deref(), Some("Nintendo"));
    assert_eq!(updated.genres, ["Shooter"]);
}

#[test]
fn extension_artwork_hits_fill_only_empty_non_cleared_slots() {
    use irori_extensions::ExtensionArtworkHit;

    let mut found = ExtraInfo {
        art_cover: Some("https://store.example/existing-cover.png".into()),
        ..Default::default()
    };
    // Cover already populated, Logo cleared (needed[4] == false); Wide & Icon needed.
    let needed = [true, false, true, true, false, true];
    let hits = vec![
        ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "cover".into(),
            url: "https://cdn.ext.example/override-cover.png".into(),
            width: Some(600),
            height: Some(900),
        },
        ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "wide".into(),
            url: "https://cdn.ext.example/wide.png".into(),
            width: Some(920),
            height: Some(430),
        },
        ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "logo".into(),
            url: "https://cdn.ext.example/logo.png".into(),
            width: Some(800),
            height: Some(300),
        },
        ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "icon".into(),
            url: "https://cdn.ext.example/icon.png".into(),
            width: Some(256),
            height: Some(256),
        },
        ExtensionArtworkHit {
            ext_id: "community.art".into(),
            slot: "unknown".into(),
            url: "https://cdn.ext.example/bad.png".into(),
            width: None,
            height: None,
        },
    ];

    apply_extension_artwork_hits(&mut found, &hits, needed);
    strip_disallowed(&mut found, needed);

    assert_eq!(
        found.art_cover.as_deref(),
        Some("https://store.example/existing-cover.png"),
        "existing cover must never be overwritten by extension fallback"
    );
    assert_eq!(
        found.art_wide.as_deref(),
        Some("https://cdn.ext.example/wide.png")
    );
    assert_eq!(
        found.art_icon.as_deref(),
        Some("https://cdn.ext.example/icon.png")
    );
    assert_eq!(
        found.art_logo, None,
        "cleared slot must stay empty even when extension supplies a hit"
    );
    assert_eq!(found.art_square, None);
}

#[tokio::test]
async fn extension_artwork_fallback_respects_cancellation_and_suppression() {
    crate::tests::isolate_paths();
    let app = format!("ext-cancel-{}", irori_core::util::unix_now());
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: app,
        title: "Extension Fallback Game".into(),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Sideload, vec![game]));
    let backend = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    backend.settings.update_app(|s| {
        s.gamedb = false;
        s.lutris = false;
        s.igdb = false;
    });
    backend.ext_host.register_extension(
        "default",
        irori_extensions::ExtensionManifest {
            manifest_version: 1,
            id: "community.art".into(),
            name: "Community Art".into(),
            version: "1.0.0".into(),
            api_version: "1".into(),
            entry: "index.js".into(),
            permissions: irori_extensions::ExtensionPermissions {
                hosts: vec!["https://cdn.ext.example".into()],
                ..Default::default()
            },
        },
        String::new(),
    );
    backend.rebuild_library();

    // Cancelled token must stop before invoking ext_host (zero worker spawns).
    let cancel = CancellationToken::new();
    cancel.cancel();
    let report = backend
        .find_missing_artwork(std::slice::from_ref(&id), true, cancel, |_| {}, None)
        .await;
    assert!(report.cancelled);
    assert_eq!(report.filled_games, 0);
    assert_eq!(backend.ext_host.active_worker_count(), 0);

    // Suppressed ext_host must also spawn zero workers during normal fill.
    backend.ext_host.set_suppressed(true);
    let report = backend
        .find_missing_artwork(
            std::slice::from_ref(&id),
            true,
            CancellationToken::new(),
            |_| {},
            None,
        )
        .await;
    assert!(!report.cancelled);
    assert_eq!(backend.ext_host.active_worker_count(), 0);
}

#[tokio::test]
async fn backlog_selection_must_be_reviewed_before_writing() {
    crate::tests::isolate_paths();
    let game = GameInfo {
        runner: Some(Runner::Sideload),
        app_name: "review-tibia".into(),
        title: "Tibia".into(),
        ..Default::default()
    };
    let id = game.id();
    let store = Arc::new(StaticStore::new(Runner::Sideload, vec![game]));
    let b = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    b.settings.update_app(|s| {
        s.gamedb = false;
        s.lutris = false;
        s.igdb = false;
    });
    let server = mock_sgdb_server(true);
    b.set_steamgrid_endpoints(Endpoints {
        base: server.url(""),
    });
    b.set_test_steamgrid_key(ApiKey::new("test-key-artwork-fill"));
    b.rebuild_library();
    b.run_coordinated_artwork_fill(
        vec![id.clone()],
        ArtworkFillKind::LibraryBacklog,
        true,
        true,
    )
    .await;
    assert!(
        b.game(&id).unwrap().art_background.is_none(),
        "No game artwork should change until review is accepted"
    );
    let ArtworkFillState::Review {
        revision,
        games: 1,
        backgrounds: 1,
        ..
    } = b.artwork_fill_state()
    else {
        panic!("missing review")
    };
    b.resolve_artwork_review(revision, false);
    assert_eq!(b.artwork_fill_state(), ArtworkFillState::Idle);
    assert!(b.game(&id).unwrap().art_background.is_none());
    b.run_coordinated_artwork_fill(
        vec![id.clone()],
        ArtworkFillKind::LibraryBacklog,
        true,
        true,
    )
    .await;
    let ArtworkFillState::Review { revision: new, .. } = b.artwork_fill_state() else {
        panic!("missing second review")
    };
    b.resolve_artwork_review(revision, true);
    assert!(b.game(&id).unwrap().art_background.is_none());
    b.userdata.set_overrides(
        &id,
        GameOverrides {
            cleared_art: [ArtSlotKind::Logo].into_iter().collect(),
            ..Default::default()
        },
    );
    b.resolve_artwork_review(new, true);
    assert!(b.game(&id).unwrap().art_background.is_some());
    assert!(b.game(&id).unwrap().art_logo.is_none());
    assert_eq!(b.undo_last_artwork_fill(), 1);
    assert!(b.game(&id).unwrap().art_background.is_none());
}

#[tokio::test]
async fn activity_defers_new_art_without_consuming_user_request_or_negative_cache() {
    use irori_core::activity::Origin;
    crate::tests::isolate_paths();
    let games: Vec<_> = (0..320)
        .map(|n| GameInfo {
            runner: Some(Runner::Sideload),
            app_name: format!("new-{n}"),
            title: "Tibia".into(),
            ..Default::default()
        })
        .collect();
    let ids: Vec<_> = games.iter().map(GameInfo::id).collect();
    let first = ids.first().unwrap().clone();
    let store = Arc::new(StaticStore::new(Runner::Sideload, games));
    let b = Backend::start_for_tests(move |_, _| vec![store as Arc<dyn Store>]).unwrap();
    b.settings.update_app(|s| {
        s.gamedb = false;
        s.lutris = false;
        s.igdb = false;
        s.auto_fill_artwork = true;
    });
    b.rebuild_library();
    let server = mock_sgdb_server(true);
    b.set_steamgrid_endpoints(Endpoints {
        base: server.url(""),
    });
    b.set_test_steamgrid_key(ApiKey::new("test-key-artwork-fill"));
    let _playing = b
        .session_events
        .begin(&first, Origin::Recovered, None)
        .unwrap();
    for id in &ids {
        b.run_coordinated_artwork_fill(
            vec![id.clone(), id.clone()],
            ArtworkFillKind::AutoNewGames,
            false,
            false,
        )
        .await;
    }
    assert_eq!(b.artwork_fill.automatic.ids.lock().len(), ids.len());
    assert!(!b.store_facts.is_auto_art_checked(&first.key()));
    assert!(matches!(b.artwork_fill_state(), ArtworkFillState::Idle));
    b.run_coordinated_artwork_fill(
        vec![first.clone()],
        ArtworkFillKind::ManualSelection,
        true,
        false,
    )
    .await;
    assert!(b.game(&first).unwrap().art_background.is_some());
    assert!(b.activity.busy());
}
