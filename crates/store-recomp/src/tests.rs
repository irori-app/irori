//! Offline unit and integration tests for `RecompStore` using `tempfile` and
//! `irori_test_server::TestServer`.

mod achievements;
mod dual_and_import;
mod web_release;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, LaunchEnvironment, RemoveArgs, Runner, Store as _,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};

fn test_launch_request() -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings::default(),
        environment: LaunchEnvironment::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
    }
}
use irori_test_server::{Resp, TestServer};
use sha2::{Digest as _, Sha256};

use crate::{ByodState, Layout, RecompFilesMissing, RecompStore};

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    buf.into_inner()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

struct Fixture {
    _tmp: tempfile::TempDir,
    games_dir: PathBuf,
    roms_dir: PathBuf,
    store: Arc<RecompStore>,
    _server: TestServer,
}

fn start_fixture(zip_bytes: Vec<u8>, with_matching_rom: bool) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    // Nest under a deeper path so `fs_guard::ensure_deletable` accepts test dirs.
    let root = tmp.path().join("irori-test").join("sandbox");
    let games_dir = root.join("games");
    let roms_dir = root.join("roms").join("N64");
    std::fs::create_dir_all(&games_dir).unwrap();
    std::fs::create_dir_all(&roms_dir).unwrap();

    if with_matching_rom {
        std::fs::write(roms_dir.join("Ocarina of Time (USA).z64"), b"ROMDATA").unwrap();
    }

    let digest = sha256_hex(&zip_bytes);
    let zip_len = zip_bytes.len() as u64;

    let server_bytes = zip_bytes.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "apps": [{
                    "id": "shipwright", "name": "Ocarina of Time",
                    "game": "The Legend of Zelda: Ocarina of Time",
                    "origin": "n64",
                    "author": "HarbourMasters",
                    "license": "CC0-1.0",
                    "stars": 6184,
                    "downloads": 2615386,
                    "blurb": "Ocarina of Time as a native PC game.",
                    "features": ["Save states", "Custom asset mods"],
                    "tags": ["Save States", "Mods"],
                    "repo": "HarbourMasters/Shipwright", "version": "9.3.1", "tag": "9.3.1",
                    "systems": ["linux", "windows"],
                    "assets": {"linux": "SoH-*-Linux.zip", "windows": "SoH-*-Win64.zip"},
                    "needs": "Your Ocarina of Time ROM (.z64)",
                    "handheld": {"ok": true, "devices": ["Steam Deck"], "n": 21},
                    "about": {
                        "summary": "Classic N64 action-adventure.",
                        "developer": "Nintendo EAD",
                        "publisher": "Nintendo",
                        "released": "1998-11-21",
                        "genres": ["Puzzle", "Adventure"],
                        "modes": ["Single player"],
                        "rating": 92,
                        "series": "The Legend of Zelda",
                        "url": "https://www.igdb.com/games/the-legend-of-zelda-ocarina-of-time"
                    },
                    "boot": {
                        "kind": "portable", "start": "soh.elf", "start_is": "game",
                        "files": {"how": "folder", "folder": ".", "accepts": "file", "what": "Your Ocarina of Time ROM (.z64)"}
                    }
                }]
            }));
        }
        if req
            .path
            .starts_with("/repos/HarbourMasters/Shipwright/releases")
        {
            let download_url = format!(
                "http://{}/download/SoH-9.3.1-Linux.zip",
                req.header("host").unwrap_or("127.0.0.1")
            );
            return Resp::json(serde_json::json!([{
                "tag_name": "9.3.1",
                "name": "Dewey Bravo 9.3.1",
                "body": "## Changes\n* Fix crash on startup",
                "html_url": "https://github.com/HarbourMasters/Shipwright/releases/tag/9.3.1",
                "prerelease": false, "draft": false,
                "assets": [{
                    "name": "SoH-9.3.1-Linux.zip", "browser_download_url": download_url,
                    "size": zip_len, "digest": format!("sha256:{digest}")
                }]
            }]));
        }
        if req.path == "/download/SoH-9.3.1-Linux.zip" {
            return Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "application/zip".into())],
                body: server_bytes.clone(),
                ..Default::default()
            };
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let roms_str = roms_dir.parent().unwrap().to_string_lossy().into_owned();
    let settings = Arc::new(move || {
        Arc::new(AppSettings {
            rom_folders: vec![roms_str.clone()],
            ..AppSettings::default()
        })
    });
    let store = RecompStore::with_layout(EventBus::new(), settings, layout);
    Fixture {
        _tmp: tmp,
        games_dir,
        roms_dir,
        store,
        _server: server,
    }
}

#[tokio::test]
async fn install_auto_links_rom_and_safe_uninstall_preserves_saves_and_restores() {
    let zip = make_zip(&[
        ("SoH-9.3.1/soh.elf", b"\x7fELFbinary"),
        ("SoH-9.3.1/readme.txt", b"hello"),
    ]);
    let f = start_fixture(zip, true);
    f.store.init().await.unwrap();
    assert!(
        f.store.games().is_empty(),
        "uninstalled catalog items stay out of Library"
    );

    f.store.refresh_catalog(true).await.unwrap();
    assert!(
        f.store.game("shipwright").is_some(),
        "Store::game resolves catalog items"
    );
    assert!(f.store.games().is_empty());

    let req = InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let outcome = f
        .store
        .install("shipwright", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome.is_done());

    let games = f.store.games();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].runner, Some(Runner::Recomp));

    let rec = f.store.record("shipwright").unwrap();
    assert!(
        matches!(rec.byod, ByodState::Linked { .. }),
        "exact ROM match auto-links"
    );

    // Simulate player saves, HD textures, and regenerable shader cache inside install dir.
    let install_dir = PathBuf::from(&rec.install_path);
    std::fs::create_dir_all(install_dir.join("Save")).unwrap();
    std::fs::write(install_dir.join("Save/slot1.sav"), b"MY_40H_SAVE").unwrap();
    std::fs::create_dir_all(install_dir.join("mods")).unwrap();
    std::fs::write(install_dir.join("mods/hd_textures.otr"), b"HD_PACK").unwrap();
    std::fs::create_dir_all(install_dir.join("shaders")).unwrap();
    std::fs::write(install_dir.join("shaders/pipe.vkpipeline"), b"CACHE").unwrap();

    // Default uninstall (`remove_user_data: false`) removes binaries + shader cache,
    // preserves saves & mods, and never touches the original ROM.
    f.store
        .uninstall(
            "shipwright",
            RemoveArgs {
                delete_files: true,
                remove_user_data: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert!(!install_dir.exists());
    assert!(
        f.roms_dir.join("Ocarina of Time (USA).z64").is_file(),
        "original ROM untouched"
    );

    // Reinstalling restores preserved saves and mods automatically, without shader cache.
    let outcome2 = f
        .store
        .install("shipwright", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome2.is_done());
    assert_eq!(
        std::fs::read(install_dir.join("Save/slot1.sav")).unwrap(),
        b"MY_40H_SAVE"
    );
    assert_eq!(
        std::fs::read(install_dir.join("mods/hd_textures.otr")).unwrap(),
        b"HD_PACK"
    );
    assert!(!install_dir.join("shaders/pipe.vkpipeline").exists());

    // Full clean uninstall (`remove_user_data: true`) wipes preserved data too,
    // still never touching the original ROM.
    f.store
        .uninstall(
            "shipwright",
            RemoveArgs {
                delete_files: true,
                remove_user_data: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.roms_dir.join("Ocarina of Time (USA).z64").is_file());
    assert!(!Path::new(&f.store.layout.app_data_dir("shipwright")).exists());
}

#[tokio::test]
async fn launch_returns_recomp_files_missing_until_byod_configured() {
    let zip = make_zip(&[("soh.elf", b"\x7fELFbinary")]);
    let f = start_fixture(zip, false);
    f.store.refresh_catalog(true).await.unwrap();

    let req = InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    assert!(
        f.store
            .install("shipwright", &req, OpContext::detached())
            .await
            .unwrap()
            .is_done()
    );
    assert_eq!(
        f.store.record("shipwright").unwrap().byod,
        ByodState::Pending
    );
    assert!(f.store.pending_setup_apps().contains("shipwright"));
    assert!(f.store.install_dir("shipwright").is_some());

    let err = f
        .store
        .launch("shipwright", &test_launch_request(), OpContext::detached())
        .await
        .unwrap_err();
    assert!(RecompFilesMissing::of(&err).is_some());

    // Configure a one-off ROM outside global folders.
    let one_off = f._tmp.path().join("loose-oot.z64");
    std::fs::write(&one_off, b"ONE_OFF_ROM").unwrap();
    f.store
        .configure_byod("shipwright", one_off.clone())
        .await
        .unwrap();
    assert!(!f.store.pending_setup_apps().contains("shipwright"));

    let plan = f
        .store
        .launch("shipwright", &test_launch_request(), OpContext::detached())
        .await
        .unwrap();
    assert!(
        plan.command
            .env
            .iter()
            .any(|(k, _)| k == "RECOMPLAUNCHER_DATA")
    );
    assert!(one_off.is_file());
}

#[tokio::test]
async fn installed_game_exposes_rich_metadata_and_release_changelog() {
    let zip_bytes = make_zip(&[("soh.elf", b"#!/bin/sh\necho hi\n")]);
    let f = start_fixture(zip_bytes, true);
    f.store.init().await.unwrap();
    f.store.refresh_catalog(true).await.unwrap();

    let req = InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    assert!(
        f.store
            .install("shipwright", &req, OpContext::detached())
            .await
            .unwrap()
            .is_done()
    );

    let game = f.store.game("shipwright").unwrap();
    assert_eq!(game.developer.as_deref(), Some("Nintendo EAD"));
    assert_eq!(game.publisher.as_deref(), Some("Nintendo"));
    assert_eq!(game.release_date.as_deref(), Some("1998-11-21"));
    assert_eq!(game.genres, vec!["Puzzle", "Adventure"]);
    assert_eq!(game.tags, vec!["Save States", "Mods"]);
    assert_eq!(game.rating, Some(92));
    assert_eq!(game.game_modes, vec![irori_core::GameMode::Single]);
    assert!(
        game.alt_titles
            .iter()
            .any(|t| t == "The Legend of Zelda: Ocarina of Time")
    );
    let install = game.install.as_ref().unwrap();
    assert!(install.install_size_bytes > 0);
    assert!(!install.install_size.chars().all(|c| c.is_ascii_digit()));

    let status = f.store.recomp_status("shipwright").unwrap();
    assert_eq!(status.port_author.as_deref(), Some("HarbourMasters"));
    assert_eq!(status.license.as_deref(), Some("CC0-1.0"));
    assert_eq!(status.accepts.as_deref(), Some("file"));
    assert!(status.steam_deck_supported);
    assert_eq!(
        status.igdb_score,
        Some((
            92,
            Some("https://www.igdb.com/games/the-legend-of-zelda-ocarina-of-time".into())
        ))
    );

    let extra = f.store.extra_info("shipwright").await.unwrap();
    assert!(
        extra
            .description
            .as_deref()
            .unwrap_or("")
            .contains("### Port features")
    );
    assert!(
        extra
            .description
            .as_deref()
            .unwrap_or("")
            .contains("Classic N64 action-adventure.")
    );
    assert!(
        extra
            .changelog
            .as_deref()
            .unwrap_or("")
            .contains("Dewey Bravo 9.3.1")
    );
    assert!(
        extra
            .changelog
            .as_deref()
            .unwrap_or("")
            .contains("Fix crash on startup")
    );
}

#[tokio::test]
async fn direct_catalog_download_bypasses_rate_limited_github_api_and_falls_back_on_404() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let zip_bytes = make_zip(&[("tenkaichi.elf", b"\x7fELFtenkaichi")]);
    let digest = sha256_hex(&zip_bytes);
    let zip_len = zip_bytes.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("direct-sandbox");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_srv = api_hits.clone();
    let server_bytes = zip_bytes.clone();
    let digest_srv = digest.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [{"id": "ps2", "name": "PlayStation 2"}],
                "apps": [
                    {
                        "id": "tenkaichi",
                        "name": "Tenkaichi3Decomp",
                        "origin": "ps2",
                        "repo": "nawaf/Tenkaichi3Decomp",
                        "version": "0.1.35.2",
                        "tag": "v0.1.35.2",
                        "systems": ["linux"],
                        "assets": {"linux": "Tenkaichi3Decomp-linux-x64.zip"},
                        "files": {
                            "linux": {
                                "name": "Tenkaichi3Decomp-linux-x64.zip",
                                "sha256": digest_srv,
                                "scan": "green"
                            }
                        }
                    },
                    {
                        "id": "stale-port",
                        "name": "StalePort",
                        "origin": "ps2",
                        "repo": "example/StalePort",
                        "version": "1.0.0",
                        "tag": "v1.0.0",
                        "systems": ["linux"],
                        "assets": {"linux": "StalePort-*.zip"},
                        "files": {
                            "linux": {
                                "name": "StalePort-1.0.0-linux.zip",
                                "sha256": digest_srv
                            }
                        }
                    }
                ]
            }));
        }
        if req.path
            == "/nawaf/Tenkaichi3Decomp/releases/download/v0.1.35.2/Tenkaichi3Decomp-linux-x64.zip"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), zip_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    server_bytes.clone()
                },
                ..Default::default()
            };
        }
        if req
            .path
            .starts_with("/repos/nawaf/Tenkaichi3Decomp/releases")
        {
            api_hits_srv.fetch_add(1, Ordering::SeqCst);
            return Resp {
                status: 403,
                headers: vec![
                    ("x-ratelimit-limit".into(), "60".into()),
                    ("x-ratelimit-remaining".into(), "0".into()),
                    ("x-ratelimit-reset".into(), "4000000000".into()),
                ],
                body: b"rate limit exceeded".to_vec(),
                ..Default::default()
            };
        }
        if req.path.starts_with("/repos/example/StalePort/releases") {
            let download_url = format!(
                "http://{}/download/StalePort-2.0.0-linux.zip",
                req.header("host").unwrap_or("127.0.0.1")
            );
            return Resp::json(serde_json::json!([{
                "tag_name": "v2.0.0",
                "html_url": "https://github.com/example/StalePort/releases/tag/v2.0.0",
                "prerelease": false, "draft": false,
                "assets": [{
                    "name": "StalePort-2.0.0-linux.zip",
                    "browser_download_url": download_url,
                    "size": zip_len,
                    "digest": format!("sha256:{digest_srv}")
                }]
            }]));
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout);
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    // Direct catalog resolution succeeds with zero GitHub API hits even when API is 403 rate-limited.
    let info = store
        .install_info("tenkaichi", InstallPlatform::Linux, &Default::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, zip_len);
    assert_eq!(info.version.as_deref(), Some("v0.1.35.2"));
    assert_eq!(api_hits.load(Ordering::SeqCst), 0);

    let req = InstallRequest {
        path: games_dir,
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let outcome = store
        .install("tenkaichi", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome.is_done());
    assert_eq!(api_hits.load(Ordering::SeqCst), 0);

    // When the direct catalog URL returns 404 (stale tag), fallback to GitHub API succeeds.
    let stale_info = store
        .install_info("stale-port", InstallPlatform::Linux, &Default::default())
        .await
        .unwrap();
    assert_eq!(stale_info.version.as_deref(), Some("v2.0.0"));
}

#[tokio::test]
async fn installs_native_linux_archive_offline_without_network_and_keeps_source() {
    let zip = make_zip(&[
        ("SoH-9.3.1/soh.elf", b"\x7fELFbinary"),
        ("SoH-9.3.1/readme.txt", b"hello"),
    ]);
    let f = start_fixture(zip.clone(), true);
    f.store.init().await.unwrap();
    f.store.refresh_catalog(true).await.unwrap();

    let archive_path = f._tmp.path().join("downloads/SoH-9.3.1-Linux.zip");
    std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
    std::fs::write(&archive_path, &zip).unwrap();

    // Point a restarted store at an unreachable API base so any accidental
    // network fetch fails immediately.
    let offline_layout = Layout {
        catalog_url: Some("http://127.0.0.1:1/pc-catalog.json".into()),
        github_api_base: Some("http://127.0.0.1:1".into()),
        ..f.store.layout.clone()
    };
    let offline_store =
        RecompStore::with_layout(EventBus::new(), f.store.settings.clone(), offline_layout);
    offline_store.init().await.unwrap();

    let req = InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        installer: Some(archive_path.clone()),
        ..Default::default()
    };
    let outcome = offline_store
        .install("shipwright", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome.is_done());

    let game = offline_store.game("shipwright").unwrap();
    assert!(game.is_installed);
    let inst = game.install.as_ref().unwrap();
    assert_eq!(inst.platform, InstallPlatform::Linux);
    assert_eq!(inst.executable, "soh.elf");
    let install_dir = PathBuf::from(&inst.install_path);
    assert!(install_dir.join("soh.elf").is_file());
    assert!(install_dir.join("readme.txt").is_file());
    assert!(
        archive_path.is_file(),
        "original offline archive must remain untouched on disk"
    );
    assert!(offline_store.updatable_games().await.unwrap().is_empty());
}

#[tokio::test]
async fn insufficient_free_space_leaves_no_staging_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let games_dir = root.join("Games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [{"id": "ps2", "name": "PlayStation 2"}],
                "apps": [{
                    "id": "huge-port",
                    "name": "Huge Port",
                    "origin": "ps2",
                    "repo": "example/HugePort",
                    "version": "1.0.0",
                    "tag": "v1.0.0",
                    "systems": ["linux"],
                    "assets": {"linux": "HugePort-*.zip"}
                }]
            }));
        }
        if req.path.starts_with("/repos/example/HugePort/releases") {
            return Resp::json(serde_json::json!([{
                "tag_name": "v1.0.0",
                "html_url": "https://github.com/example/HugePort/releases/tag/v1.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [{
                    "name": "HugePort-1.0.0-linux.zip",
                    "browser_download_url": "http://127.0.0.1:9/huge.zip",
                    "size": u64::MAX / 4
                }]
            }]));
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout);
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    let outcome = store
        .install(
            "huge-port",
            &InstallRequest {
                path: games_dir.clone(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    match outcome {
        irori_core::Outcome::Error(msg) => assert!(
            msg.contains("Not enough free disk space"),
            "unexpected error: {msg}"
        ),
        other => panic!("expected insufficient-space error, got {other:?}"),
    }
    assert!(
        !games_dir.join(".recomp-download").exists(),
        "refused install must not leave .recomp-download behind"
    );
}

#[tokio::test]
async fn init_skips_catalog_when_empty_and_clear_catalog_cache_preserves_installed() {
    let zip = make_zip(&[("SoH-9.3.1/soh.elf", b"\x7fELFbinary")]);
    let f = start_fixture(zip, true);
    let layout = f.store.layout.clone();

    // Populate the on-disk catalog cache, leaving zero installed recomps.
    f.store.init().await.unwrap();
    assert!(f.store.catalog_snapshot().is_none());
    f.store.refresh_catalog(true).await.unwrap();
    assert!(f.store.catalog_snapshot().is_some());

    // A fresh store with a warm catalog cache on disk but zero installed ports
    // must keep `catalog_snapshot()` empty at startup.
    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let cold = RecompStore::with_layout(EventBus::new(), settings, layout);
    cold.init().await.unwrap();
    assert!(
        cold.catalog_snapshot().is_none(),
        "init must skip loading the storefront catalog when nothing is installed"
    );

    // Opening the Recomp tab loads the cached catalog on demand; leaving it
    // releases the in-memory catalog.
    cold.refresh_catalog(false).await.unwrap();
    assert!(cold.catalog_snapshot().is_some());
    cold.clear_catalog_cache();
    assert!(cold.catalog_snapshot().is_none());

    // After installing a port, clearing the storefront catalog must preserve
    // the installed Library entry.
    let outcome = f
        .store
        .install(
            "shipwright",
            &InstallRequest {
                path: f.games_dir.clone(),
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(outcome.is_done());
    assert_eq!(f.store.games().len(), 1);
    f.store.clear_catalog_cache();
    assert!(f.store.catalog_snapshot().is_none());
    assert_eq!(f.store.games().len(), 1);
    assert!(f.store.game("shipwright").is_some());
}

#[tokio::test]
async fn updatable_games_refreshes_stale_catalog_without_pinning_evicted_cache() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    let zip = make_zip(&[("Gaia/gaia.elf", b"\x7fELFbinary")]);
    let digest = sha256_hex(&zip);
    let zip_len = zip.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("recomp-updates");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let served_tag = Arc::new(parking_lot::RwLock::new("v0.4.6".to_string()));
    let catalog_hits = Arc::new(AtomicUsize::new(0));
    let api_hits = Arc::new(AtomicUsize::new(0));

    let tag_ref = Arc::clone(&served_tag);
    let cat_hits_ref = Arc::clone(&catalog_hits);
    let api_hits_ref = Arc::clone(&api_hits);
    let server_bytes = zip.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            cat_hits_ref.fetch_add(1, Ordering::SeqCst);
            let tag = tag_ref.read().clone();
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [{"id": "snes", "name": "SNES"}],
                "apps": [{
                    "id": "babel-recomp-companion",
                    "name": "Illusion of Gaia Companion",
                    "origin": "snes",
                    "repo": "Example/GaiaCompanion",
                    "version": tag,
                    "tag": tag,
                    "systems": ["linux"],
                    "files": {
                        "linux": {
                            "name": "Gaia-Linux.zip",
                            "sha256": digest
                        }
                    },
                    "boot": {
                        "kind": "portable",
                        "start": "gaia.elf",
                        "start_is": "game"
                    }
                }]
            }));
        }
        if req.path.starts_with("/repos/") {
            api_hits_ref.fetch_add(1, Ordering::SeqCst);
            return Resp::status(500);
        }
        if req.path.ends_with("/Gaia-Linux.zip") {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), zip_len.to_string()),
                ],
                body: server_bytes.clone(),
                ..Default::default()
            };
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let settings = Arc::new(|| Arc::new(AppSettings::default()));
    let store = RecompStore::with_layout(EventBus::new(), settings, layout.clone());
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    let outcome = store
        .install(
            "babel-recomp-companion",
            &InstallRequest {
                path: games_dir,
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(outcome.is_done());
    assert!(store.updatable_games().await.unwrap().is_empty());

    let expire_catalog_cache = || {
        let stale =
            SystemTime::now() - Duration::from_secs(crate::catalog::CATALOG_FRESH_SECS + 60);
        std::fs::OpenOptions::new()
            .write(true)
            .open(layout.catalog_file())
            .unwrap()
            .set_modified(stale)
            .unwrap();
    };

    // Case 1: in-memory catalog holds stale v0.4.6 while upstream has v0.4.10.
    *served_tag.write() = "v0.4.10".to_string();
    expire_catalog_cache();
    let updates = store.updatable_games().await.unwrap();
    assert_eq!(updates, vec!["babel-recomp-companion"]);
    assert_eq!(api_hits.load(Ordering::SeqCst), 0);
    assert_eq!(
        store
            .catalog_snapshot()
            .and_then(|c| c.find("babel-recomp-companion").and_then(|e| e.tag.clone()))
            .as_deref(),
        Some("v0.4.10")
    );

    // Case 2: catalog was evicted from RAM; update check uses refreshed catalog
    // without hitting api.github.com and without re-pinning the catalog in RAM.
    *served_tag.write() = "v0.4.11".to_string();
    store.clear_catalog_cache();
    assert!(store.catalog_snapshot().is_none());
    expire_catalog_cache();
    let updates = store.updatable_games().await.unwrap();
    assert_eq!(updates, vec!["babel-recomp-companion"]);
    assert_eq!(api_hits.load(Ordering::SeqCst), 0);
    assert!(
        store.catalog_snapshot().is_none(),
        "update check must not re-pin catalog in memory after clear_catalog_cache"
    );

    // Case 3: pinned ports are excluded from update checks.
    store
        .set_version_pinned("babel-recomp-companion", true)
        .await
        .unwrap();
    assert!(store.updatable_games().await.unwrap().is_empty());
    assert!(catalog_hits.load(Ordering::SeqCst) >= 3);
}

#[tokio::test]
async fn uninstall_with_keep_in_library_keeps_recomp_uninstalled_and_reinstall_restores() {
    let zip = make_zip(&[("soh.elf", b"\x7fELFbinary")]);
    let f = start_fixture(zip, true);
    f.store.refresh_catalog(true).await.unwrap();

    let req = InstallRequest {
        path: f.games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let outcome = f
        .store
        .install("shipwright", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome.is_done());

    let install_dir = PathBuf::from(&f.store.record("shipwright").unwrap().install_path);
    std::fs::create_dir_all(install_dir.join("Save")).unwrap();
    std::fs::write(install_dir.join("Save/slot1.sav"), b"KEEP_SAVE").unwrap();

    // Uninstall with keep_in_library: true removes port files, preserves saves,
    // and keeps the port listed in library as uninstalled.
    f.store
        .uninstall(
            "shipwright",
            RemoveArgs {
                delete_files: true,
                remove_user_data: false,
                keep_in_library: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert!(!install_dir.exists());
    let kept = f.store.game("shipwright").expect("stays in library");
    assert!(!kept.is_installed);
    assert!(kept.install.is_none());
    assert!(kept.installable);
    assert_eq!(f.store.games().len(), 1);
    assert!(!f.store.games()[0].is_installed);
    assert!(f.store.recomp_status("shipwright").is_none());
    assert!(f.store.install_dir("shipwright").is_none());
    assert!(f.store.pending_setup_apps().is_empty());
    assert!(f.store.updatable_games().await.unwrap().is_empty());
    assert!(
        f.store
            .launch("shipwright", &test_launch_request(), OpContext::detached())
            .await
            .is_err()
    );
    assert!(
        f.store
            .update("shipwright", &Default::default(), OpContext::detached())
            .await
            .is_err()
    );

    // Reloading from disk keeps `installed: false`.
    let reloaded = RecompStore::with_layout(
        EventBus::new(),
        f.store.settings.clone(),
        f.store.layout.clone(),
    );
    reloaded.init().await.unwrap();
    assert_eq!(reloaded.games().len(), 1);
    assert!(!reloaded.games()[0].is_installed);

    // Reinstalling flips `installed` back to true and restores preserved saves.
    let outcome2 = f
        .store
        .install("shipwright", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(outcome2.is_done());
    assert!(f.store.game("shipwright").unwrap().is_installed);
    assert!(f.store.recomp_status("shipwright").is_some());
    assert_eq!(
        std::fs::read(install_dir.join("Save/slot1.sav")).unwrap(),
        b"KEEP_SAVE"
    );

    // Keeping uninstalled and then permanently removing with keep_in_library: false drops it.
    f.store
        .uninstall(
            "shipwright",
            RemoveArgs {
                delete_files: true,
                keep_in_library: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(f.store.games().len(), 1);
    f.store
        .uninstall(
            "shipwright",
            RemoveArgs {
                delete_files: false,
                keep_in_library: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(f.store.games().is_empty());
    assert!(f.store.record("shipwright").is_none());
}

#[test]
fn legacy_installed_record_json_without_installed_field_defaults_to_true() {
    let legacy = serde_json::json!({
        "title": "Ocarina of Time",
        "platform": "linux",
        "install_path": "/games/soh",
        "executable": "soh.elf"
    });
    let rec: crate::InstalledRecord = serde_json::from_value(legacy).unwrap();
    assert!(rec.installed);
    let info = rec.to_game_info("shipwright", None);
    assert!(info.is_installed);
    assert!(info.install.is_some());
}

#[tokio::test]
async fn empty_init_and_refresh_emit_no_library_changed_and_cache_writes_are_compact() {
    let zip = make_zip(&[("soh.elf", b"\x7fELFbinary")]);
    let f = start_fixture(zip, false);
    let mut rx = f.store.bus.subscribe();

    f.store.init().await.unwrap();
    f.store.refresh(false).await.unwrap();
    assert!(
        rx.try_recv().is_err(),
        "empty Recomp init and refresh must not emit spurious LibraryChanged"
    );

    // Refreshing catalog + fetching release writes compact (single-line) cache files.
    f.store.refresh_catalog(true).await.unwrap();
    let _ = f
        .store
        .install_info("shipwright", InstallPlatform::Linux, &Default::default())
        .await
        .unwrap();

    for path in [
        f.store.layout.catalog_tag_file(),
        f.store
            .layout
            .release_cache_file("HarbourMasters", "Shipwright"),
    ] {
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(
            !raw.trim().contains('\n'),
            "expected compact single-line JSON cache in {}, got:\n{raw}",
            path.display()
        );
    }
}

fn write_steam_acf(steamapps: &Path, app_id: &str, name: &str, install_dir: &str) {
    let acf = format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"{install_dir}\"\n}}\n"
    );
    std::fs::write(steamapps.join(format!("appmanifest_{app_id}.acf")), acf).unwrap();
}

#[tokio::test]
async fn steam_byod_resolves_store_prefix_and_normalizes_proton_vs_wine_launch_env() {
    use irori_core::{WineKind, WineLaunch};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("steam-pfx-sandbox");
    let games_dir = root.join("games");
    let prefixes_dir = root.join("prefixes");
    let steamapps = root.join("SteamLibrary").join("steamapps");
    let majora_common = steamapps.join("common").join("Majora");
    let majora_rom = majora_common.join("data").join("Majora.z64");
    let compat_dir = steamapps.join("compatdata").join("12345");
    let compat_pfx = compat_dir.join("pfx");

    std::fs::create_dir_all(&games_dir).unwrap();
    std::fs::create_dir_all(&prefixes_dir).unwrap();
    std::fs::create_dir_all(majora_rom.parent().unwrap()).unwrap();
    std::fs::write(&majora_rom, b"MM_ROM_DATA").unwrap();
    std::fs::create_dir_all(compat_pfx.join("drive_c")).unwrap();
    std::fs::write(compat_pfx.join("system.reg"), "WINE REGISTRY Version 2\n").unwrap();

    // Unrelated manifest plus case-insensitive `installdir` match (`majora` vs `Majora`).
    write_steam_acf(&steamapps, "99999", "Other Game", "OtherGame");
    write_steam_acf(&steamapps, "12345", "Majora Collection", "majora");

    let zip_bytes = make_zip(&[("Zelda64Recompiled.exe", b"MZrecomp")]);
    let digest = sha256_hex(&zip_bytes);
    let zip_len = zip_bytes.len() as u64;
    let server_bytes = zip_bytes.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "apps": [{
                    "id": "zelda64recomp",
                    "name": "Zelda 64: Recompiled",
                    "origin": "n64",
                    "repo": "Zelda64Recomp/Zelda64Recomp",
                    "version": "1.2.0",
                    "tag": "v1.2.0",
                    "systems": ["windows"],
                    "files": {
                        "windows": {
                            "name": "Zelda64Recomp-v1.2.0-Windows.zip",
                            "sha256": digest,
                            "scan": "green"
                        }
                    },
                    "boot": {
                        "kind": "portable",
                        "start": "Zelda64Recompiled.exe",
                        "start_is": "game",
                        "files": {
                            "how": "flag",
                            "flag": "--rom",
                            "accepts": "file",
                            "what": "Majora ROM"
                        }
                    }
                }]
            }));
        }
        if req.path
            == "/Zelda64Recomp/Zelda64Recomp/releases/download/v1.2.0/Zelda64Recomp-v1.2.0-Windows.zip"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), zip_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    server_bytes.clone()
                },
                ..Default::default()
            };
        }
        Resp::status(404)
    });

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        quiver_api_url: Some(String::new()),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let app_settings = AppSettings {
        default_wine_prefix_dir: prefixes_dir.to_string_lossy().into_owned(),
        ..AppSettings::default()
    };
    let settings_arc = Arc::new(app_settings.clone());
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(move || settings_arc.clone()),
        layout,
    );
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    let install_outcome = store
        .install(
            "zelda64recomp",
            &InstallRequest {
                path: games_dir.clone(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert!(install_outcome.is_done());

    // Before BYOD is linked, `store_prefix` is `None`.
    let before_link = store.game("zelda64recomp").unwrap();
    assert_eq!(
        before_link
            .install
            .as_ref()
            .and_then(|i| i.store_prefix.as_deref()),
        None
    );

    // Link BYOD source residing inside `steamapps/common/Majora/...`.
    store
        .configure_byod("zelda64recomp", majora_rom.clone())
        .await
        .unwrap();

    let game = store.game("zelda64recomp").unwrap();
    let expected_pfx_str = compat_pfx.to_string_lossy().into_owned();
    let expected_compat_str = compat_dir.to_string_lossy().into_owned();
    assert_eq!(
        game.install
            .as_ref()
            .and_then(|i| i.store_prefix.as_deref()),
        Some(expected_pfx_str.as_str()),
        "store_prefix must resolve to the Steam game's compatdata/<appid>/pfx"
    );

    // Without a per-game override, `irori_runtime::prefix_path` reuses Steam's prefix
    // and marks it as shared so uninstalling never deletes it.
    let resolved_default =
        irori_runtime::prefix_path(&app_settings, &GameSettings::default(), &game);
    assert_eq!(resolved_default, compat_pfx);
    assert!(irori_runtime::prefix_is_shared(
        &app_settings,
        &game,
        &compat_pfx
    ));

    let rec = store.record("zelda64recomp").unwrap();
    let data_dir = store.layout.app_data_dir("zelda64recomp");

    // 1. Proton launch sets `STEAM_COMPAT_DATA_PATH` to `.../compatdata/12345`
    //    (not `.../compatdata/12345/pfx` or `.../pfx/pfx`), even when runtime
    //    env also pre-populated `STEAM_COMPAT_DATA_PATH` with `resolved_default`.
    let mut proton_req = test_launch_request();
    proton_req
        .environment
        .env
        .insert("STEAM_COMPAT_DATA_PATH".into(), expected_pfx_str.clone());
    proton_req.environment.wine = Some(WineLaunch {
        bin: PathBuf::from("/opt/proton/proton"),
        build_bin: PathBuf::from("/opt/proton/proton"),
        kind: WineKind::Proton,
        prefix: resolved_default.clone(),
        uses_umu: false,
        proton_verb: "waitforexitandrun",
    });
    let proton_plan =
        crate::launch::build_plan("zelda64recomp", &rec, &data_dir, &proton_req).unwrap();
    assert_eq!(
        proton_plan
            .command
            .env
            .get("STEAM_COMPAT_DATA_PATH")
            .map(String::as_str),
        Some(expected_compat_str.as_str())
    );

    // 2. Wine launch sets `WINEPREFIX` to `.../compatdata/12345/pfx` (both when
    //    `wine.prefix` is `.../pfx` and when it is `.../compatdata/12345`).
    for candidate_prefix in [&resolved_default, &compat_dir] {
        let mut wine_req = test_launch_request();
        wine_req.environment.wine = Some(WineLaunch {
            bin: PathBuf::from("/usr/bin/wine"),
            build_bin: PathBuf::from("/usr/bin/wine"),
            kind: WineKind::Wine,
            prefix: candidate_prefix.clone(),
            uses_umu: false,
            proton_verb: "waitforexitandrun",
        });
        let wine_plan =
            crate::launch::build_plan("zelda64recomp", &rec, &data_dir, &wine_req).unwrap();
        assert_eq!(
            wine_plan.command.env.get("WINEPREFIX").map(String::as_str),
            Some(expected_pfx_str.as_str())
        );
    }

    // Uninstalling the recomp never deletes Steam's prefix or BYOD source.
    store
        .uninstall(
            "zelda64recomp",
            RemoveArgs {
                delete_files: true,
                remove_user_data: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(compat_pfx.join("system.reg").is_file());
    assert!(majora_rom.is_file());
}

#[test]
fn explicit_user_wine_prefix_override_and_non_steam_byod_are_untouched() {
    use irori_core::{WineKind, WineLaunch};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("override-sandbox");
    let prefixes_dir = root.join("prefixes");
    let install_dir = root.join("games").join("Zelda64");
    let data_dir = root.join("data").join("zelda64recomp");
    let steamapps = root.join("SteamLibrary").join("steamapps");
    let majora_common = steamapps.join("common").join("Majora");
    let majora_rom = majora_common.join("Majora.z64");
    let compat_pfx = steamapps.join("compatdata").join("12345").join("pfx");

    std::fs::create_dir_all(&prefixes_dir).unwrap();
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("Zelda64Recompiled.exe"), b"MZrecomp").unwrap();
    std::fs::create_dir_all(&majora_common).unwrap();
    std::fs::write(&majora_rom, b"MM_ROM_DATA").unwrap();
    std::fs::create_dir_all(compat_pfx.join("drive_c")).unwrap();
    write_steam_acf(&steamapps, "12345", "Majora Collection", "Majora");

    let app_settings = AppSettings {
        default_wine_prefix_dir: prefixes_dir.to_string_lossy().into_owned(),
        ..AppSettings::default()
    };

    let rec = crate::InstalledRecord {
        title: "Zelda 64: Recompiled".into(),
        platform: InstallPlatform::Windows,
        install_path: install_dir.to_string_lossy().into_owned(),
        executable: "Zelda64Recompiled.exe".into(),
        byod: ByodState::Linked {
            source: majora_common.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: crate::LinkKind::FlagOrEnv,
        },
        ..Default::default()
    };
    let game = rec.to_game_info("zelda64recomp", None);
    assert_eq!(
        game.install
            .as_ref()
            .and_then(|i| i.store_prefix.as_deref()),
        Some(compat_pfx.to_string_lossy().as_ref())
    );

    // 1. Explicit user `wine_prefix` override wins over `store_prefix`.
    let custom_override = root.join("custom-user-prefix");
    let custom_override_str = custom_override.to_string_lossy().into_owned();
    let overridden_settings = GameSettings {
        wine_prefix: custom_override_str.clone(),
        ..GameSettings::default()
    };
    let resolved_override = irori_runtime::prefix_path(&app_settings, &overridden_settings, &game);
    assert_eq!(resolved_override, custom_override);

    let mut override_proton_req = test_launch_request();
    override_proton_req.settings = overridden_settings;
    override_proton_req.environment.wine = Some(WineLaunch {
        bin: PathBuf::from("/opt/proton/proton"),
        build_bin: PathBuf::from("/opt/proton/proton"),
        kind: WineKind::Proton,
        prefix: resolved_override,
        uses_umu: false,
        proton_verb: "waitforexitandrun",
    });
    let override_plan =
        crate::launch::build_plan("zelda64recomp", &rec, &data_dir, &override_proton_req).unwrap();
    assert_eq!(
        override_plan
            .command
            .env
            .get("STEAM_COMPAT_DATA_PATH")
            .map(String::as_str),
        Some(custom_override_str.as_str())
    );

    // 2. Non-Steam BYOD source (even under a `common/` folder without Steam
    //    `steamapps` / `appmanifest_*.acf`) leaves `store_prefix` as `None`.
    let non_steam_rom = root
        .join("GOG")
        .join("common")
        .join("Majora")
        .join("Majora.z64");
    std::fs::create_dir_all(non_steam_rom.parent().unwrap()).unwrap();
    std::fs::write(&non_steam_rom, b"GOG_COPY").unwrap();
    let non_steam_rec = crate::InstalledRecord {
        byod: ByodState::Linked {
            source: non_steam_rom.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: crate::LinkKind::FlagOrEnv,
        },
        ..rec.clone()
    };
    let non_steam_game = non_steam_rec.to_game_info("zelda64recomp", None);
    assert_eq!(
        non_steam_game
            .install
            .as_ref()
            .and_then(|i| i.store_prefix.as_deref()),
        None
    );
    assert_eq!(
        irori_runtime::prefix_path(&app_settings, &GameSettings::default(), &non_steam_game),
        prefixes_dir.join(irori_core::paths::sanitize(&non_steam_game.title))
    );

    // 3. External launcher `brought.prefix` wins when `kept_by_external()` is active.
    let ext_prefix = root.join("quiver-prefix");
    let ext_rec = crate::InstalledRecord {
        brought: Some(crate::BroughtRecord {
            prefix: Some(ext_prefix.clone()),
            handed_over: false,
            ..Default::default()
        }),
        ..rec
    };
    assert_eq!(
        ext_rec.to_installed_info().store_prefix.as_deref(),
        Some(ext_prefix.to_string_lossy().as_ref())
    );
}
