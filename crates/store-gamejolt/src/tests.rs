use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use irori_core::LaunchEnvironment;
use irori_depot::test_server::{Resp, TestServer};
use irori_settings_schema::{AppSettings, LaunchRequest};
use serde_json::json;

use super::*;

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, data) in entries {
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(0o755);
            zip.start_file(*name, opts).expect("start file");
            zip.write_all(data).expect("write data");
        }
        zip.finish().expect("finish zip");
    }
    out.into_inner()
}

fn settings_fn(dir: &Path, enabled: bool, show_browser: Arc<AtomicBool>) -> SettingsFn {
    let base = dir.to_string_lossy().into_owned();
    Arc::new(move || {
        Arc::new(AppSettings {
            default_install_path: base.clone(),
            game_jolt: enabled,
            game_jolt_include_followed: true,
            game_jolt_include_playlists: true,
            game_jolt_show_browser_only: show_browser.load(Ordering::Relaxed),
            ..Default::default()
        })
    })
}

#[tokio::test]
async fn full_lifecycle_login_refresh_install_update_launch_trophies_and_cleanup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let zip_v1 = Arc::new(zip_bytes(&[("Bin/game.x86_64", b"#!/bin/sh\necho v1\n")]));
    let zip_v2 = Arc::new(zip_bytes(&[("Bin/game.x86_64", b"#!/bin/sh\necho v2\n")]));
    let dl_v1 = zip_v1.clone();
    let dl_v2 = zip_v2.clone();

    let server = TestServer::start(move |req| {
        let host = req.header("host").unwrap_or("127.0.0.1");
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/web/touch") => Resp::json(json!({
                "payload": [],
                "user": {"id": 7, "username": "ada", "display_name": "Ada"}
            })),
            ("GET", "/web/library") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {
                    "ownedCollection": {"id": "ada", "type": "owned"},
                    "followedCollection": {"id": "ada", "type": "followed"},
                    "collections": [
                        {"id": "101", "type": "playlist", "from_subscription": false},
                        {"id": "202", "type": "playlist", "from_subscription": true}
                    ]
                }
            })),
            ("GET", "/web/library/games/owned/@ada?page=1") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {
                    "gamesCount": 1,
                    "perPage": 36,
                    "games": [{
                        "id": 18991,
                        "title": "Thief",
                        "slug": "thief",
                        "img_thumbnail": "https://m.gjcdn.net/thumb.webp",
                        "header_media_item": {"mediaserver_url": "https://m.gjcdn.net/header.webp"},
                        "compatibility": {"os_linux_64": true, "os_windows_64": true}
                    }]
                }
            })),
            ("GET", "/web/library/games/followed/@ada?page=1") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {
                    "gamesCount": 1,
                    "perPage": 36,
                    "games": [{
                        "id": 50000,
                        "title": "Devlog Only",
                        "compatibility": {"type_html": true}
                    }]
                }
            })),
            ("GET", "/web/library/games/playlist/101?page=1") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {"gamesCount": 0, "perPage": 36, "games": []}
            })),
            ("GET", "/web/library/games/playlist/202?page=1") => {
                panic!("must not fetch subscribed third-party playlists")
            }
            ("GET", "/web/discover/games/overview/18991") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {
                    "packages": [{"id": 10, "game_id": 18991, "title": "Main", "sort": 1}],
                    "releases": [{"id": 20, "game_id": 18991, "game_package_id": 10, "version_number": "1.0.0", "published_on": 1000}],
                    "builds": [{
                        "id": 301,
                        "game_id": 18991,
                        "game_package_id": 10,
                        "game_release_id": 20,
                        "type": "downloadable",
                        "status": "active",
                        "os_linux_64": true,
                        "modified_on": 1000,
                        "primary_file": {"id": 1, "filename": "thief.zip", "filesize": dl_v1.len()}
                    }],
                    "launchOptions": [{"id": 1, "game_build_id": 301, "os": "linux_64", "executable_path": "Bin/game.x86_64"}],
                    "sellables": [{"id": 1, "type": "free", "is_owned": false, "resource_model": {"id": 10}}]
                }
            })),
            ("POST", "/web/discover/games/builds/get-download-url/301") => Resp::json(json!({
                "payload": {"url": format!("http://{host}/cdn/v1.zip")},
                "user": null
            })),
            ("GET", "/cdn/v1.zip") => Resp {
                status: 200,
                body: (*dl_v1).clone(),
                ..Default::default()
            },
            ("GET", "/cdn/v2.zip") => Resp {
                status: 200,
                body: (*dl_v2).clone(),
                ..Default::default()
            },
            ("POST", "/web/client/sync") => Resp::json(json!({
                "payload": {"updateBuilds": [{"packageId": 10, "newBuildId": 302}]},
                "user": null
            })),
            ("GET", "/web/dash/token/get-for-game?game_id=18991") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {"username": "ada", "token": "gameTok777"}
            })),
            ("GET", "/web/discover/games/trophies/18991") => Resp::json(json!({
                "user": {"id": 7, "username": "ada"},
                "payload": {
                    "trophies": [{
                        "id": 9,
                        "game_id": 18991,
                        "difficulty": 2,
                        "title": "Sneaky",
                        "description": "Win",
                        "experience": 15,
                        "img_thumbnail": "https://m.gjcdn.net/t.jpg",
                        "secret": false,
                        "visible": true
                    }],
                    "trophiesAchieved": [{
                        "id": 1,
                        "game_id": 18991,
                        "game_trophy_id": 9,
                        "logged_on": 1700000000000u64
                    }]
                }
            })),
            _ => Resp::status(404),
        }
    });

    let show_browser = Arc::new(AtomicBool::new(false));
    let store = GameJoltStore::with_layout(
        EventBus::new(),
        settings_fn(tmp.path(), true, show_browser.clone()),
        Layout {
            config: tmp.path().join("cfg"),
            cache: tmp.path().join("cache"),
        },
        &server.base(),
    );

    store.init().await.expect("init");
    let user = store
        .login(r#"{"frontend":"validtoken12345678"}"#)
        .await
        .expect("login");
    assert_eq!(user.display_name, "Ada");

    store.refresh(false).await.expect("refresh");
    // Browser-only devlog is hidden by default.
    assert_eq!(store.games().len(), 1);
    assert_eq!(
        store.games()[0].art_wide.as_deref(),
        Some("https://m.gjcdn.net/thumb.webp")
    );
    assert_eq!(
        store.games()[0].art_background.as_deref(),
        Some("https://m.gjcdn.net/header.webp")
    );
    assert!(store.games()[0].art_cover.is_none());

    // Dynamic toggle reveals browser-only game immediately with zero network.
    show_browser.store(true, Ordering::Relaxed);
    assert_eq!(store.games().len(), 2);
    show_browser.store(false, Ordering::Relaxed);

    let info = store
        .install_info(
            "18991",
            InstallPlatform::Linux,
            &InstallInfoQuery::default(),
        )
        .await
        .expect("install_info");
    assert_eq!(info.version.as_deref(), Some("1.0.0"));

    let out = store
        .install(
            "18991",
            &InstallRequest {
                path: tmp.path().join("Games"),
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect("install");
    assert_eq!(out, Outcome::Done);

    let installed = store.game("18991").expect("game");
    assert!(installed.is_installed);
    assert_eq!(
        installed.install.as_ref().expect("install").executable,
        "Bin/game.x86_64"
    );

    // Batch update check detects build 302; pinning suppresses it.
    assert_eq!(store.updatable_games().await.expect("upd"), vec!["18991"]);
    store.set_version_pinned("18991", true).await.expect("pin");
    assert!(
        store
            .updatable_games()
            .await
            .expect("upd pinned")
            .is_empty()
    );

    // Launch writes ephemeral .gj-credentials; after_exit deletes it.
    let plan = store
        .launch(
            "18991",
            &LaunchRequest {
                settings: irori_settings_schema::GameSettings::default(),
                environment: LaunchEnvironment::default(),
                option: None,
                extra_args: Vec::new(),
                offline: false,
                skip_version_check: true,
                log_file: tmp.path().join("launch.log"),
            },
            OpContext::detached(),
        )
        .await
        .expect("launch");
    assert!(
        plan.command
            .env
            .iter()
            .any(|(k, v)| k == "STORE" && v == "gamejolt")
    );
    let game_dir = installed.install_path().expect("install_path");
    assert!(game_dir.join(".gj-credentials").is_file());
    store.after_exit("18991", 60).await.expect("after_exit");
    assert!(!game_dir.join(".gj-credentials").exists());

    // Achievements fetch and cache.
    let achs = store.achievements("18991", "en").await.expect("achs");
    assert_eq!(achs.len(), 1);
    assert!(achs[0].is_unlocked());
    assert_eq!(achs[0].rarity_label, "Silver");
    assert_eq!(achs[0].points, 15);
}
