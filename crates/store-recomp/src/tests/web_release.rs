use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_core::{EventBus, InstallPlatform, InstallRequest, Store as _};
use irori_depot::test_server::{Resp, TestServer};
use irori_settings_schema::{AppSettings, OpContext};

use super::{make_zip, sha256_hex};
use crate::{Layout, RecompStore};

#[tokio::test]
async fn web_release_resolution_bypasses_rate_limited_api_for_missing_files_globs_and_stale_tags() {
    let linux_zip = make_zip(&[("game.elf", b"\x7fELFlinuxport")]);
    let linux_digest = sha256_hex(&linux_zip);
    let linux_len = linux_zip.len() as u64;

    let appimage_bytes = b"\x7fELFappimage-payload".to_vec();
    let appimage_digest = sha256_hex(&appimage_bytes);
    let appimage_len = appimage_bytes.len() as u64;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("web-release-sandbox");
    let games_dir = root.join("games");
    std::fs::create_dir_all(&games_dir).unwrap();

    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_srv = api_hits.clone();
    let expanded_hits = Arc::new(AtomicUsize::new(0));
    let expanded_hits_srv = expanded_hits.clone();

    let zip_srv = linux_zip.clone();
    let zip_digest_srv = linux_digest.clone();
    let app_srv = appimage_bytes.clone();
    let app_digest_srv = appimage_digest.clone();

    let server = TestServer::start(move |req| {
        if req.path == "/pc-catalog.json" {
            return Resp::json(serde_json::json!({
                "catalogVersion": 1,
                "origins": [
                    {"id": "pc", "name": "PC"},
                    {"id": "n64", "name": "Nintendo 64"}
                ],
                "apps": [
                    {
                        "id": "devilutionx",
                        "name": "DevilutionX",
                        "origin": "pc",
                        "repo": "diasurgical/DevilutionX",
                        "version": "1.5.5",
                        "tag": "1.5.5",
                        "systems": ["windows", "linux"],
                        "assets": {
                            "windows": "devilutionx-windows-i386.zip",
                            "linux": "devilutionx-linux-x86_64.appimage"
                        },
                        "files": {
                            "windows": {
                                "name": "devilutionx-windows-i386.zip",
                                "sha256": zip_digest_srv
                            }
                        }
                    },
                    {
                        "id": "zelda64recomp",
                        "name": "Zelda64Recomp",
                        "origin": "n64",
                        "repo": "Zelda64Recomp/Zelda64Recomp",
                        "version": "1.2.2",
                        "tag": "v1.2.2",
                        "systems": ["linux", "windows"],
                        "assets": {
                            "linux": "Zelda64Recompiled-*-Linux-X64.zip",
                            "windows": "Zelda64Recompiled-*-Windows.zip"
                        }
                    },
                    {
                        "id": "stale-web-port",
                        "name": "StaleWebPort",
                        "origin": "n64",
                        "repo": "example/StaleWebPort",
                        "version": "1.0.0",
                        "tag": "v1.0.0",
                        "systems": ["linux"],
                        "assets": {
                            "linux": "StaleWebPort-*-Linux-X64.zip"
                        }
                    },
                    {
                        "id": "exact-asset-fallback",
                        "name": "ExactAssetFallback",
                        "origin": "pc",
                        "repo": "example/ExactAssetFallback",
                        "version": "2.0.0",
                        "tag": "v2.0.0",
                        "systems": ["linux"],
                        "assets": {
                            "linux": "exact-port-linux.zip"
                        }
                    }
                ]
            }));
        }

        // Every GitHub API call fails with 403 rate limit exceeded.
        if req.path.starts_with("/repos/") {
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

        // Case 1: DevilutionX (files.linux absent, exact assets.linux, served via expanded_assets).
        if req.path == "/diasurgical/DevilutionX/releases/expanded_assets/1.5.5" {
            expanded_hits_srv.fetch_add(1, Ordering::SeqCst);
            let html = format!(
                r#"<ul>
                    <li class="Box-row">
                      <a href="/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage">AppImage</a>
                      <span class="Truncate-text">sha256:{app_digest_srv}</span>
                    </li>
                    <li class="Box-row">
                      <a href="/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-windows-i386.zip">Win</a>
                    </li>
                  </ul>"#
            );
            return Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html".into())],
                body: html.into_bytes(),
                ..Default::default()
            };
        }
        if req.path
            == "/diasurgical/DevilutionX/releases/download/1.5.5/devilutionx-linux-x86_64.appimage"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/octet-stream".into()),
                    ("Content-Length".into(), appimage_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    app_srv.clone()
                },
                ..Default::default()
            };
        }

        // Case 2: Wildcard glob pattern in assets.linux resolved via expanded_assets.
        if req.path == "/Zelda64Recomp/Zelda64Recomp/releases/expanded_assets/v1.2.2" {
            let html = format!(
                r#"<ul>
                    <li class="Box-row">
                      <a href="/Zelda64Recomp/Zelda64Recomp/releases/download/v1.2.2/Zelda64Recompiled-v1.2.2-Linux-ARM64.zip">ARM64</a>
                    </li>
                    <li class="Box-row">
                      <a href="/Zelda64Recomp/Zelda64Recomp/releases/download/v1.2.2/Zelda64Recompiled-v1.2.2-Linux-X64.zip">X64</a>
                      <span class="Truncate-text">sha256:{zip_digest_srv}</span>
                    </li>
                    <li class="Box-row">
                      <a href="/Zelda64Recomp/Zelda64Recomp/archive/refs/tags/v1.2.2.zip">Source</a>
                    </li>
                  </ul>"#
            );
            return Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html".into())],
                body: html.into_bytes(),
                ..Default::default()
            };
        }
        if req.path
            == "/Zelda64Recomp/Zelda64Recomp/releases/download/v1.2.2/Zelda64Recompiled-v1.2.2-Linux-X64.zip"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), linux_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    zip_srv.clone()
                },
                ..Default::default()
            };
        }

        // Case 3: Stale catalog tag v1.0.0 recovered via /releases/latest redirect to v1.1.0.
        if req.path == "/example/StaleWebPort/releases/latest" {
            return Resp {
                status: 302,
                headers: vec![(
                    "Location".into(),
                    "/example/StaleWebPort/releases/tag/v1.1.0".into(),
                )],
                ..Default::default()
            };
        }
        if req.path == "/example/StaleWebPort/releases/tag/v1.1.0" {
            return Resp::status(200);
        }
        if req.path == "/example/StaleWebPort/releases/expanded_assets/v1.1.0" {
            let html = format!(
                r#"<ul>
                    <li class="Box-row">
                      <a href="/example/StaleWebPort/releases/download/v1.1.0/StaleWebPort-1.1.0-Linux-X64.zip">X64</a>
                      <span class="Truncate-text">sha256:{zip_digest_srv}</span>
                    </li>
                  </ul>"#
            );
            return Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html".into())],
                body: html.into_bytes(),
                ..Default::default()
            };
        }
        if req.path
            == "/example/StaleWebPort/releases/download/v1.1.0/StaleWebPort-1.1.0-Linux-X64.zip"
        {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), linux_len.to_string()),
                ],
                body: if req.method.eq_ignore_ascii_case("HEAD") {
                    Vec::new()
                } else {
                    zip_srv.clone()
                },
                ..Default::default()
            };
        }

        // Case 4: expanded_assets returns 404, exact assets.linux fallback downloads directly.
        if req.path == "/example/ExactAssetFallback/releases/download/v2.0.0/exact-port-linux.zip" {
            return Resp {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), "application/zip".into()),
                    ("Content-Length".into(), linux_len.to_string()),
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

    // 1. DevilutionX install_info + install reuses the cached web release with 0 API hits.
    let dev_info = store
        .install_info("devilutionx", InstallPlatform::Linux, &Default::default())
        .await
        .unwrap();
    assert_eq!(dev_info.download_size, appimage_len);
    assert_eq!(dev_info.version.as_deref(), Some("1.5.5"));
    assert_eq!(expanded_hits.load(Ordering::SeqCst), 1);

    let req = InstallRequest {
        path: games_dir.clone(),
        platform: InstallPlatform::Linux,
        ..Default::default()
    };
    let dev_outcome = store
        .install("devilutionx", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(dev_outcome.is_done());
    assert_eq!(
        expanded_hits.load(Ordering::SeqCst),
        1,
        "install reuses freshly cached web release from install_info"
    );

    // 2. Wildcard glob asset resolves and installs via expanded_assets with 0 API hits.
    let zelda_info = store
        .install_info("zelda64recomp", InstallPlatform::Linux, &Default::default())
        .await
        .unwrap();
    assert_eq!(zelda_info.download_size, linux_len);
    assert_eq!(zelda_info.version.as_deref(), Some("v1.2.2"));
    let zelda_outcome = store
        .install("zelda64recomp", &req, OpContext::detached())
        .await
        .unwrap();
    assert!(zelda_outcome.is_done());

    // 3. Stale catalog tag recovers via /releases/latest redirect with 0 API hits.
    let stale_info = store
        .install_info(
            "stale-web-port",
            InstallPlatform::Linux,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(stale_info.download_size, linux_len);
    assert_eq!(stale_info.version.as_deref(), Some("v1.1.0"));

    // 4. Exact assets[os] fallback works even if expanded_assets returns 404.
    let exact_info = store
        .install_info(
            "exact-asset-fallback",
            InstallPlatform::Linux,
            &Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(exact_info.download_size, linux_len);
    assert_eq!(exact_info.version.as_deref(), Some("v2.0.0"));

    assert_eq!(api_hits.load(Ordering::SeqCst), 0);
}
