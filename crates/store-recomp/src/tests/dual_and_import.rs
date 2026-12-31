use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{
    EventBus, InstallPlatform, InstallRequest, RemoveArgs, Store as _, UpdateRequest,
};
use irori_settings_schema::{AppSettings, OpContext};
use irori_test_server::{Resp, TestServer};

use super::{make_zip, sha256_hex};
use crate::{CatalogSource, Layout, RecompStore};

#[tokio::test]
async fn update_preserves_user_edited_shipped_config_and_unpacks_nested_zip() {
    let inner_v1 = make_zip(&[
        ("game.elf", b"\x7fELFversion1"),
        ("config.ini", b"volume=50\n"),
    ]);
    let outer_v1 = make_zip(&[("inner-v1.zip", &inner_v1)]);
    let digest_v1 = sha256_hex(&outer_v1);
    let len_v1 = outer_v1.len() as u64;

    let v2 = make_zip(&[
        ("game.elf", b"\x7fELFversion2"),
        ("config.ini", b"volume=50\n"),
    ]);
    let digest_v2 = sha256_hex(&v2);
    let len_v2 = v2.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("hash-nested");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let use_v2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let use_v2_srv = use_v2.clone();
    let b1 = outer_v1.clone();
    let b2 = v2.clone();
    let d1 = digest_v1.clone();
    let d2 = digest_v2.clone();

    let server = TestServer::start(move |req| {
        let is_v2 = use_v2_srv.load(std::sync::atomic::Ordering::SeqCst);
        if req.path == "/pc-catalog.json" {
            let (tag, name, sha) = if is_v2 {
                ("v1.0", "nested-linux.zip", d2.as_str())
            } else {
                ("v1.0", "nested-linux.zip", d1.as_str())
            };
            return Resp::json(serde_json::json!({
                "apps": [{
                    "id": "nestedport",
                    "name": "Nested Port",
                    "origin": "n64",
                    "repo": "team/nestedport",
                    "tag": tag,
                    "systems": ["linux"],
                    "files": {
                        "linux": {"name": name, "sha256": sha, "scan": "green"}
                    }
                }]
            }));
        }
        if req.path == "/team/nestedport/releases/download/v1.0/nested-linux.zip" {
            let (body, len) = if is_v2 {
                (b2.clone(), len_v2)
            } else {
                (b1.clone(), len_v1)
            };
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    body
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
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();
    store.refresh_catalog(true).await.unwrap();

    let req = InstallRequest {
        path: games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    assert!(
        store
            .install("nestedport", &req, OpContext::detached())
            .await
            .unwrap()
            .is_done()
    );

    let rec = store.record("nestedport").unwrap();
    let install_dir = PathBuf::from(&rec.install_path);
    assert_eq!(
        std::fs::read(install_dir.join("game.elf")).unwrap(),
        b"\x7fELFversion1"
    );
    assert_eq!(
        std::fs::read(install_dir.join("config.ini")).unwrap(),
        b"volume=50\n"
    );

    // User modifies the shipped default config.ini.
    std::fs::write(install_dir.join("config.ini"), b"volume=95\nfullscreen=1\n").unwrap();

    // Upstream silently rebuilds v1.0 with a new SHA-256.
    use_v2.store(true, std::sync::atomic::Ordering::SeqCst);
    store.refresh_catalog(true).await.unwrap();
    let updatable = store.updatable_games().await.unwrap();
    assert_eq!(updatable, vec!["nestedport"]);

    assert!(
        store
            .update(
                "nestedport",
                &UpdateRequest::default(),
                OpContext::detached()
            )
            .await
            .unwrap()
            .is_done()
    );
    assert_eq!(
        std::fs::read(install_dir.join("game.elf")).unwrap(),
        b"\x7fELFversion2"
    );
    assert_eq!(
        std::fs::read(install_dir.join("config.ini")).unwrap(),
        b"volume=95\nfullscreen=1\n",
        "edited default config must survive update"
    );
}

#[tokio::test]
async fn dual_catalog_merges_quiver_and_falls_back_from_unverified_rl_scan() {
    let quiver_zip = make_zip(&[("quiver-game.elf", b"\x7fELFquiver")]);
    let quiver_sha = sha256_hex(&quiver_zip);
    let quiver_len = quiver_zip.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("dual-quiver");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let q_bytes = quiver_zip.clone();
    let q_sha = quiver_sha.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "apps": [{
                    "id": "shared-port",
                    "name": "Shared Port",
                    "origin": "n64",
                    "repo": "Team/SharedPort",
                    "tag": "v1.0",
                    "systems": ["linux"],
                    "files": {
                        "linux": {"name": "shared.zip", "sha256": "00".repeat(32), "scan": "pending", "reviewed": false}
                    }
                }]
            }));
        }
        if req.path == "/quiver/apps?limit=100" {
            return Resp::json(serde_json::json!({
                "items": [
                    {
                        "catalogId": "q_shared",
                        "slug": "shared-port",
                        "name": "Shared Port",
                        "projectType": "port",
                        "basedOn": {"console": "n64"},
                        "supportedOS": ["linux"],
                        "releaseFormats": ["archive"],
                        "verified": {"version": "v1.1-q", "pinned": true},
                        "launcher": {"preferredExecutables": {"linux": ["quiver-game.elf"]}}
                    },
                    {
                        "catalogId": "q_only",
                        "slug": "quiver-only",
                        "name": "Quiver Only",
                        "projectType": "port",
                        "basedOn": {"console": "gcn"},
                        "supportedOS": ["linux"],
                        "releaseFormats": ["archive"],
                        "verified": {"version": "v2.0", "pinned": true}
                    }
                ],
                "isDone": true
            }));
        }
        if req.path == "/quiver/release-status?limit=100" {
            return Resp::json(serde_json::json!({
                "items": [
                    {"slug": "shared-port", "provider": "github", "repository": "Team/SharedPort"},
                    {"slug": "quiver-only", "provider": "github", "repository": "Team/QuiverOnly"}
                ],
                "isDone": true
            }));
        }
        if req.path.starts_with("/quiver/apps/shared-port/releases") {
            let host = req.header("host").unwrap_or("127.0.0.1");
            let x64_url = format!("http://{host}/downloads/shared-quiver-linux-x64.zip");
            let arm64_url = format!("http://{host}/downloads/shared-quiver-linux-arm64.zip");
            return Resp::json(serde_json::json!({
                "items": [{
                    "version": "v1.1-q",
                    "assets": [
                        {
                            "filename": "shared-quiver-linux-x64.zip",
                            "url": x64_url,
                            "os": "linux",
                            "architecture": "x64",
                            "size": quiver_len,
                            "checksum": format!("sha256:{q_sha}")
                        },
                        {
                            "filename": "shared-quiver-linux-arm64.zip",
                            "url": arm64_url,
                            "os": "linux",
                            "architecture": "arm64",
                            "size": quiver_len,
                            "checksum": format!("sha256:{q_sha}")
                        }
                    ]
                }]
            }));
        }
        if req.path == "/downloads/shared-quiver-linux-x64.zip"
            || req.path == "/downloads/shared-quiver-linux-arm64.zip"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), quiver_len.to_string()),
                ],
                body: q_bytes.clone(),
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
        quiver_api_url: Some(server.url("/quiver")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();
    let cat = store.refresh_catalog(true).await.unwrap();
    assert_eq!(cat.apps.len(), 2);
    assert!(store.catalog_warnings().is_empty());

    let shared = cat.find("shared-port").unwrap();
    assert_eq!(
        shared.effective_sources(),
        vec![CatalogSource::RecompLauncher, CatalogSource::Quiver]
    );
    assert!(cat.find("quiver:q_only").is_some());

    // Unverified RecompLauncher scan falls back to verified Quiver build.
    let req = InstallRequest {
        path: games_dir,
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    assert!(
        store
            .install("shared-port", &req, OpContext::detached())
            .await
            .unwrap()
            .is_done()
    );
    let rec = store.record("shared-port").unwrap();
    assert_eq!(rec.effective_source(), CatalogSource::Quiver);
    assert_eq!(rec.version, "v1.1-q");
    let expected_asset = if cfg!(target_arch = "aarch64") {
        "shared-quiver-linux-arm64.zip"
    } else {
        "shared-quiver-linux-x64.zip"
    };
    assert_eq!(rec.asset_name, expected_asset);
}

#[tokio::test]
async fn discovers_imports_follows_and_safely_uninstalls_external_launcher_recomp() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("ext-import");
    let rl_data = root.join("rl-data");
    let ext_game_dir = root.join("rl-games/soh");
    std::fs::create_dir_all(&rl_data).unwrap();
    std::fs::create_dir_all(&ext_game_dir).unwrap();
    std::fs::write(ext_game_dir.join("soh.elf"), b"\x7fELFsoh-v1").unwrap();

    let write_rl = |tag: &str| {
        std::fs::write(
            rl_data.join("library.json"),
            serde_json::json!({
                "installed": {
                    "shipwright": {
                        "name": "Ship of Harkinian",
                        "game": "Ocarina of Time",
                        "repo": "HarbourMasters/Shipwright",
                        "tag": tag,
                        "path": ext_game_dir,
                        "exe": "soh.elf",
                        "played_secs": 5400,
                        "last_played": 1700005000,
                        "sessions": [[1700001000, 1800]]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
    };
    write_rl("9.3.1");

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        external_launcher_dirs: Some(vec![(CatalogSource::RecompLauncher, rl_data.clone())]),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();

    let found = store.discover_external_recomps().await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "recomplauncher:shipwright");
    assert_eq!(found[0].played_secs, 5400);
    assert!(!found[0].dismissed);

    // Dismissing marks it dismissed without removing it from manual discovery.
    store
        .dismiss_external_recomps(&[found[0].key.clone()])
        .await
        .unwrap();
    assert!(store.discover_external_recomps().await[0].dismissed);

    // Import into Irori.
    let imported = store
        .import_external_recomp("recomplauncher:shipwright")
        .await
        .unwrap();
    assert_eq!(imported.played_secs, 5400);
    assert_eq!(imported.sessions.len(), 1);
    let rec = store.record(&imported.app_name).unwrap();
    assert!(rec.kept_by_external().is_some());

    // External launcher updates to 9.3.2 -> follow_external_updates picks it up.
    write_rl("9.3.2");
    assert!(store.follow_external_updates().await.unwrap());
    assert_eq!(store.record(&imported.app_name).unwrap().version, "9.3.2");

    // Uninstalling before handover forgets it in Irori without deleting external files.
    store
        .uninstall(
            &imported.app_name,
            RemoveArgs {
                delete_files: true,
                remove_user_data: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(store.record(&imported.app_name).is_none());
    assert!(
        ext_game_dir.join("soh.elf").is_file(),
        "external launcher files must remain untouched before handover"
    );
}

#[tokio::test]
async fn discovers_and_imports_quiver_v3_default_location_with_null_install_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("quiver-v3-import");
    let q3_dir = root.join("QuiverLauncher");
    let apps_dir = root.join("MyQuiverApps");
    let game_dir = apps_dir.join("ConkerRecomp");
    std::fs::create_dir_all(&q3_dir).unwrap();
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("ConkerRecomp.elf"), b"\x7fELFconker-v1").unwrap();
    std::fs::write(game_dir.join("version.txt"), "1.0.2").unwrap();
    std::fs::write(
        game_dir.join("selected_executable.txt"),
        "ConkerRecomp.elf\n",
    )
    .unwrap();
    std::fs::write(
        q3_dir.join("settings.json"),
        format!("\u{FEFF}{}", serde_json::json!({ "AppsPath": apps_dir })),
    )
    .unwrap();
    std::fs::write(
        q3_dir.join("apps.json"),
        serde_json::json!({
            "apps": [{
                "name": "Conker Recompiled",
                "repository": "team/conker-recomp",
                "catalogEntryId": "q_conker",
                "folderName": "ConkerRecomp",
                "installPath": null
            }]
        })
        .to_string(),
    )
    .unwrap();

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        external_launcher_dirs: Some(vec![(CatalogSource::Quiver, q3_dir)]),
        ..Layout::default()
    };
    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();

    let found = store.discover_external_recomps().await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "quiver:q_conker");
    assert_eq!(found[0].folder, game_dir);
    assert_eq!(found[0].version, "1.0.2");
    assert_eq!(found[0].executable, game_dir.join("ConkerRecomp.elf"));

    let imported = store
        .import_external_recomp("quiver:q_conker")
        .await
        .unwrap();
    let rec = store.record(&imported.app_name).unwrap();
    assert_eq!(rec.install_path, game_dir.to_string_lossy());
    assert_eq!(rec.executable, "ConkerRecomp.elf");
    assert_eq!(rec.version, "1.0.2");
    assert!(rec.kept_by_external().is_some());
}

#[tokio::test]
async fn three_feed_merge_handles_partial_failure_and_installs_resolved_unbaked_project() {
    let zip_bytes = make_zip(&[("dhewm3.exe", b"MZfake-pe-binary")]);
    let zip_len = zip_bytes.len() as u64;
    let zip_sha = sha256_hex(&zip_bytes);
    let zip_srv = zip_bytes.clone();
    let sha_srv = zip_sha.clone();

    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "origins": [{"id": "n64", "name": "Nintendo 64"}],
                "apps": [{
                    "id": "shipwright",
                    "name": "Ship of Harkinian",
                    "game": "Ocarina of Time",
                    "origin": "n64",
                    "repo": "HarbourMasters/Shipwright",
                    "systems": ["windows", "linux"]
                }]
            }));
        }
        if req.path.starts_with("/quiver/") {
            return Resp::status(500);
        }
        if req.path == "/unbaked/games.json" {
            return Resp::json(serde_json::json!({
                "games": [
                    {
                        "slug": "ocarina-of-time",
                        "title": "Ocarina of Time",
                        "platform": "N64",
                        "year": 1998,
                        "methods": ["Matching decomp"],
                        "has_public_code": true,
                        "native_build": true,
                        "stars": 6500,
                        "runs_on": ["Windows", "Linux"]
                    },
                    {
                        "slug": "doom-3",
                        "title": "Doom 3",
                        "platform": "PC",
                        "year": 2004,
                        "methods": ["Source port"],
                        "has_public_code": true,
                        "native_build": true,
                        "stars": 2600,
                        "runs_on": ["Windows", "Linux"]
                    }
                ]
            }));
        }
        if req.path == "/unbaked/games/doom-3.json" {
            return Resp::json(serde_json::json!({
                "slug": "doom-3",
                "title": "Doom 3",
                "platform": "PC",
                "year": 2004,
                "projects": [
                    {
                        "name": "dhewm3",
                        "url": "https://github.com/dhewm/dhewm3",
                        "methods": ["Source port"],
                        "stars": 2600,
                        "runs_on": ["Windows", "Linux"],
                        "license": "GPL-3.0",
                        "archived": false,
                        "description": "Doom 3 native PC port"
                    }
                ]
            }));
        }
        if req.path == "/dhewm/dhewm3/releases/latest" {
            return Resp {
                status: 302,
                headers: vec![("Location".into(), "/dhewm/dhewm3/releases/tag/1.5.4".into())],
                ..Default::default()
            };
        }
        if req.path == "/dhewm/dhewm3/releases/tag/1.5.4" {
            return Resp::status(200);
        }
        if req.path == "/dhewm/dhewm3/releases/expanded_assets/1.5.4" {
            let html = format!(
                "<ul><li><a href=\"/dhewm/dhewm3/releases/download/1.5.4/dhewm3-win64.zip\">dhewm3-win64.zip</a><span>sha256:{sha_srv}</span></li></ul>"
            );
            return Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html".into())],
                body: html.into_bytes(),
                ..Default::default()
            };
        }
        if req.path == "/dhewm/dhewm3/releases/download/1.5.4/dhewm3-win64.zip" {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), zip_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    zip_srv.clone()
                },
                ..Default::default()
            };
        }
        Resp::status(404)
    });

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("unbaked-merge-install");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        catalog_url: Some(server.url("/pc-catalog.json")),
        quiver_api_url: Some(server.url("/quiver")),
        unbaked_api_url: Some(server.url("/unbaked")),
        github_api_base: Some(server.url("")),
        ..Layout::default()
    };

    // Custom catalog URL without explicit unbaked_api_url disables default unbaked feed.
    let custom_layout = Layout {
        catalog_url: Some(server.url("/pc-catalog.json")),
        ..Layout::default()
    };
    assert!(crate::catalog::unbaked_api_url(&custom_layout, "").is_none());

    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store.init().await.unwrap();
    let cat = store.refresh_catalog(true).await.unwrap();

    // Quiver 500 surfaces as a non-fatal warning while RL + unbaked merge cleanly.
    let warnings = store.catalog_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].source, CatalogSource::Quiver);
    assert_eq!(cat.apps.len(), 2, "Ocarina of Time merged, Doom 3 appended");
    let soh = cat.find("shipwright").unwrap();
    assert!(soh.sources.contains(&CatalogSource::Unbaked));
    assert!(cat.find("unbaked:doom-3").is_some());

    // Lazy project resolution caches GitHub PC project and enables 1-click install.
    let projects = store.resolve_unbaked_projects("doom-3").await.unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].id, "unbaked-proj:doom-3:0");
    assert!(store.game("unbaked-proj:doom-3:0").is_some());

    let req = InstallRequest {
        path: games_dir,
        platform: InstallPlatform::Windows,
        ..Default::default()
    };
    assert!(
        store
            .install("unbaked-proj:doom-3:0", &req, OpContext::detached())
            .await
            .unwrap()
            .is_done()
    );
    let installed = store.record("unbaked-proj:doom-3:0").unwrap();
    assert!(installed.installed);
    assert_eq!(installed.catalog_source, Some(CatalogSource::Unbaked));
    assert_eq!(installed.effective_source(), CatalogSource::Unbaked);
}
