// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline integration tests for `irori-battlenet-api` using a local
//! `tokio::net::TcpListener` mock HTTP server and `irori-tact` `fixtures`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use irori_battlenet_api::account::{AccountClient, SessionCookie};
use irori_battlenet_api::catalog::CatalogClient;
use irori_battlenet_api::detect::{self, BUILD_INFO_FILE, LOCAL_PRODUCT_DB_FILE};
use irori_battlenet_api::installer::{
    InstallOptions, InstallPhase, estimate_size, install_or_update, verify_install,
};
use irori_battlenet_api::{Error, Region, RibbitClient, TargetPlatform};
use irori_tact::{Key, blte, fixtures};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

#[derive(Clone)]
struct MockReply {
    status: u16,
    content_type: String,
    location: Option<String>,
    body: Vec<u8>,
}

impl MockReply {
    fn ok(content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            content_type: content_type.to_owned(),
            location: None,
            body: body.into(),
        }
    }

    fn status(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: content_type.to_owned(),
            location: None,
            body: body.into(),
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            content_type: "text/html".to_owned(),
            location: Some(location.to_owned()),
            body: Vec::new(),
        }
    }
}

struct MockServer {
    base_url: String,
    hits: Arc<Mutex<HashMap<String, usize>>>,
    seen_cookies: Arc<Mutex<Vec<String>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockServer {
    async fn start(routes: HashMap<String, MockReply>) -> Self {
        let listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(e) => panic!("bind failed: {e}"),
        };
        let addr = match listener.local_addr() {
            Ok(a) => a,
            Err(e) => panic!("local_addr failed: {e}"),
        };
        let routes = Arc::new(routes);
        let hits = Arc::new(Mutex::new(HashMap::new()));
        let seen_cookies = Arc::new(Mutex::new(Vec::new()));

        let hits_bg = Arc::clone(&hits);
        let cookies_bg = Arc::clone(&seen_cookies);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                let hits = Arc::clone(&hits_bg);
                let cookies = Arc::clone(&cookies_bg);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut lines = req.lines();
                    let first = lines.next().unwrap_or_default();
                    let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();

                    let mut range_header: Option<String> = None;
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.eq_ignore_ascii_case("range") {
                                range_header = Some(v.trim().to_owned());
                            } else if k.eq_ignore_ascii_case("cookie") {
                                cookies
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner)
                                    .push(v.trim().to_owned());
                            }
                        }
                    }

                    *hits
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .entry(path.clone())
                        .or_insert(0) += 1;

                    let reply = routes.get(&path).cloned().unwrap_or_else(|| {
                        MockReply::status(404, "text/plain", b"not found".to_vec())
                    });

                    let (status, payload) = match (reply.status, range_header.as_deref()) {
                        (200, Some(range)) => apply_range(range, &reply.body),
                        (code, _) => (code, reply.body),
                    };

                    let reason = match status {
                        200 => "OK",
                        206 => "Partial Content",
                        302 => "Found",
                        401 => "Unauthorized",
                        403 => "Forbidden",
                        404 => "Not Found",
                        500 => "Internal Server Error",
                        503 => "Service Unavailable",
                        _ => "Status",
                    };
                    let mut head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        reply.content_type,
                        payload.len()
                    );
                    if let Some(loc) = &reply.location {
                        head.push_str(&format!("Location: {loc}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&payload).await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            hits,
            seen_cookies,
            handle,
        }
    }

    fn hits(&self, path: &str) -> usize {
        self.hits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
            .copied()
            .unwrap_or(0)
    }
}

fn apply_range(header: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let Some(spec) = header.strip_prefix("bytes=") else {
        return (200, body.to_vec());
    };
    let Some((start_s, end_s)) = spec.split_once('-') else {
        return (200, body.to_vec());
    };
    let (Ok(start), Ok(end)) = (start_s.parse::<usize>(), end_s.parse::<usize>()) else {
        return (200, body.to_vec());
    };
    if start <= end && end < body.len() {
        (206, body[start..=end].to_vec())
    } else {
        (416, Vec::new())
    }
}

fn http_client() -> reqwest::Client {
    match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(e) => panic!("build client failed: {e}"),
    }
}

fn no_redirect_http_client() -> reqwest::Client {
    match reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(e) => panic!("build no-redirect client failed: {e}"),
    }
}

fn sharded(prefix: &str, hex: &str) -> String {
    let p1 = hex.get(..2).unwrap_or("00");
    let p2 = hex.get(2..4).unwrap_or("00");
    format!("{}/{p1}/{p2}/{hex}", prefix.trim_end_matches('/'))
}

fn ekey_of(blte_bytes: &[u8]) -> Key {
    match blte::encoding_key(blte_bytes) {
        Ok(k) => k,
        Err(e) => panic!("blte encoding key failed: {e}"),
    }
}

#[tokio::test]
async fn ribbit_fetches_summary_versions_cdns_and_enforces_4mib_cap() {
    let summary = fixtures::bpsv_table(
        &[
            ("Product", "STRING:0"),
            ("Seqn", "DEC:4"),
            ("Flags", "STRING:0"),
        ],
        &[&["wow", "1001", ""], &["wow", "1002", "cdn"]],
        Some(42),
    );
    let versions = fixtures::bpsv_table(
        &[
            ("Region", "STRING:0"),
            ("BuildConfig", "HEX:16"),
            ("CDNConfig", "HEX:16"),
            ("KeyRing", "HEX:16"),
            ("BuildId", "DEC:4"),
            ("VersionsName", "STRING:0"),
            ("ProductConfig", "HEX:16"),
        ],
        &[&[
            "us",
            "DD5E630E7A6AD6466075EB1C50E283AF",
            "989ada303d8ecd52bb65716c5dd97453",
            "",
            "24371",
            "11.0.5.57123",
            "f220f1a2d27b38e9469987ff66e61f04",
        ]],
        Some(1001),
    );
    let cdns = fixtures::bpsv_table(
        &[
            ("Name", "STRING:0"),
            ("Path", "STRING:0"),
            ("Hosts", "STRING:0"),
            ("Servers", "STRING:0"),
            ("ConfigPath", "STRING:0"),
        ],
        &[&[
            "us",
            "tpr/wow",
            "us.cdn.example",
            "https://us.cdn.example/?maxhosts=4",
            "tpr/configs/data",
        ]],
        Some(1002),
    );

    let mut routes = HashMap::new();
    routes.insert("/v2/summary".into(), MockReply::ok("text/plain", summary));
    routes.insert(
        "/v2/products/wow/versions".into(),
        MockReply::ok("text/plain", versions),
    );
    routes.insert(
        "/v2/products/wow/cdns".into(),
        MockReply::ok("text/plain", cdns),
    );
    routes.insert(
        "/v2/products/huge/versions".into(),
        MockReply::ok("text/plain", vec![b'A'; 4 * 1024 * 1024 + 64]),
    );

    let server = MockServer::start(routes).await;
    let ribbit =
        RibbitClient::with_base(http_client(), Region::Us, format!("{}/v2", server.base_url));

    let rows = ribbit.summary().await.expect("summary");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].product, "wow");

    let ver = ribbit.version("wow").await.expect("version");
    assert_eq!(ver.build_config, "dd5e630e7a6ad6466075eb1c50e283af");
    assert_eq!(ver.versions_name, "11.0.5.57123");

    let cdn = ribbit.cdn("wow").await.expect("cdn");
    assert_eq!(cdn.path, "tpr/wow");

    // Missing region returns NoBuild.
    let eu_ribbit =
        RibbitClient::with_base(http_client(), Region::Eu, format!("{}/v2", server.base_url));
    assert!(matches!(
        eu_ribbit.version("wow").await,
        Err(Error::NoBuild { .. })
    ));

    // Oversized body (> 4 MiB) is rejected.
    assert!(matches!(
        ribbit.versions("huge").await,
        Err(Error::ResponseTooLarge { .. })
    ));

    // Invalid product code is rejected before any network request.
    assert!(matches!(
        ribbit.versions("../evil").await,
        Err(Error::InvalidProduct(_))
    ));
}

#[tokio::test]
async fn catalog_fetches_root_and_fragments_and_filters_unreleased() {
    let icon_hash = "11111111111111111111111111111111";
    let cover_hash = "22222222222222222222222222222222";
    let banner_hash = "33333333333333333333333333333333";

    let frag_doc = serde_json::json!({
        "installs": {
            "s2": { "tact_product": "s2" },
            "s2_dev": { "tact_product": "s2dev" }
        },
        "strings": {
            "default": { "s2#NAME": "StarCraft II", "s2#GENRE": "RTS" }
        },
        "files": {
            "default": {
                "s2#ICON": { "hash": icon_hash, "name": "s2.svg" },
                "s2#COVER": { "hash": cover_hash, "name": "s2-cover.png" },
                "s2#BANNER": { "hash": banner_hash, "name": "s2-bg.jpg" }
            }
        },
        "products": [{
            "id": "S2",
            "base": {
                "uid": "s2",
                "tab_order": 1,
                "name": "s2#NAME",
                "genre": "s2#GENRE",
                "icon_svg": "s2#ICON",
                "key_art": "s2#COVER",
                "background": "s2#BANNER",
                "misc_flags": ["play_for_free"],
                "supported_platforms": ["win", "mac"],
                "types": {
                    "retail": {},
                    "dev": {}
                }
            }
        }]
    })
    .to_string()
    .into_bytes();
    let frag_hash = Key::md5(&frag_doc).to_hex();

    let root_doc = serde_json::json!({
        "types": {
            "definitions": [
                { "id": "retail", "category": "cat_live" },
                { "id": "dev", "category": "cat_in_development" }
            ]
        },
        "fragments": [
            { "name": "s2", "hash": frag_hash }
        ]
    })
    .to_string()
    .into_bytes();
    let root_hash = Key::md5(&root_doc).to_hex();

    let cfg_bytes = format!("root = {root_hash}\n").into_bytes();
    let cfg_hash = Key::md5(&cfg_bytes).to_hex();

    let versions = fixtures::bpsv_table(
        &[
            ("Region", "STRING:0"),
            ("BuildConfig", "HEX:16"),
            ("CDNConfig", "HEX:16"),
            ("BuildId", "DEC:4"),
            ("VersionsName", "STRING:0"),
        ],
        &[&["PUB-30", &cfg_hash, "", "10", "500"]],
        Some(1),
    );

    let mut routes = HashMap::new();
    routes.insert(
        "/v2/products/catalogs/versions".into(),
        MockReply::ok("text/plain", versions),
    );
    routes.insert(
        sharded("/tpr/catalogs/config", &cfg_hash),
        MockReply::ok("text/plain", cfg_bytes),
    );
    routes.insert(
        sharded("/tpr/catalogs/data", &root_hash),
        MockReply::ok("application/json", root_doc),
    );
    routes.insert(
        sharded("/tpr/catalogs/data", &frag_hash),
        MockReply::ok("application/json", frag_doc),
    );

    let server = MockServer::start(routes).await;
    let catalog_client = CatalogClient::with_bases(
        http_client(),
        Region::Us,
        format!("{}/v2", server.base_url),
        vec![server.base_url.clone()],
    );
    let catalog = catalog_client.fetch("enUS").await.expect("fetch catalog");
    assert_eq!(catalog.games.len(), 1);
    let s2 = &catalog.games[0];
    assert_eq!(s2.name, "StarCraft II");
    assert_eq!(s2.products, ["s2"]);
    assert!(s2.free_to_play && s2.supports_macos && s2.supports_windows);
    assert!(
        s2.artwork
            .icon_url
            .as_deref()
            .is_some_and(|u| u.ends_with(icon_hash))
    );
    assert!(
        s2.artwork
            .cover_url
            .as_deref()
            .is_some_and(|u| u.ends_with(cover_hash))
    );
    assert!(
        s2.artwork
            .banner_url
            .as_deref()
            .is_some_and(|u| u.ends_with(banner_hash))
    );
    assert!(catalog.product("s2dev").is_none());
}

#[tokio::test]
async fn account_session_expired_only_on_auth_rejection_or_login_redirect() {
    let mut routes = HashMap::new();
    routes.insert(
        "/api/".into(),
        MockReply::ok(
            "application/json",
            r#"{"authenticated":true,"accountId":999}"#,
        ),
    );
    routes.insert(
        "/api/overview".into(),
        MockReply::ok(
            "application/json",
            r#"{"account":{"battleTag":"Hero#1234","region":"US"}}"#,
        ),
    );
    routes.insert(
        "/api/games-and-subs".into(),
        MockReply::ok(
            "application/json",
            r#"{"gameAccounts":[
                {"titleId":5730135,"localizedGameName":"World of Warcraft","gameAccountStatus":"GOOD","gameAccountRegion":"US"},
                {"titleId":4613486,"localizedGameName":"Diablo IV","gameAccountStatus":"GOOD","gameAccountRegion":"US"}
            ]}"#,
        ),
    );
    routes.insert(
        "/api/classic-games".into(),
        MockReply::ok(
            "application/json",
            r#"{"classicGames":[{"localizedGameName":"Diablo II"}]}"#,
        ),
    );

    let server = MockServer::start(routes).await;
    let client = AccountClient::with_base(http_client(), &server.base_url);
    let cookies = vec![SessionCookie {
        name: "JSESSIONID".into(),
        value: "secret-cookie-123".into(),
        domain: "account.battle.net".into(),
        path: "/".into(),
        secure: true,
        http_only: true,
        expires: None,
    }];

    let lib = client.fetch_library(&cookies).await.expect("fetch library");
    assert_eq!(lib.overview.account_id, Some(999));
    assert_eq!(lib.overview.battle_tag.as_deref(), Some("Hero#1234"));
    assert_eq!(lib.game_accounts.len(), 2);
    assert_eq!(lib.game_accounts[0].product_code.as_deref(), Some("wow"));
    assert_eq!(lib.game_accounts[1].product_code.as_deref(), Some("fenris"));
    assert_eq!(lib.classic_games.len(), 1);
    assert_eq!(lib.classic_games[0].product_code.as_deref(), Some("d2"));
    assert!(
        server
            .seen_cookies
            .lock()
            .expect("lock")
            .iter()
            .any(|c| c.contains("JSESSIONID=secret-cookie-123"))
    );

    // 401 -> SessionExpired.
    let mut r401 = HashMap::new();
    r401.insert(
        "/api/".into(),
        MockReply::status(401, "application/json", r#"{"authenticated":false}"#),
    );
    let s401 = MockServer::start(r401).await;
    let c401 = AccountClient::with_base(http_client(), &s401.base_url);
    assert!(matches!(
        c401.check_session(&cookies).await,
        Err(Error::SessionExpired)
    ));

    // 403 -> SessionExpired.
    let mut r403 = HashMap::new();
    r403.insert(
        "/api/games-and-subs".into(),
        MockReply::status(403, "text/plain", "forbidden"),
    );
    let s403 = MockServer::start(r403).await;
    let c403 = AccountClient::with_base(http_client(), &s403.base_url);
    assert!(matches!(
        c403.games_and_subs(&cookies).await,
        Err(Error::SessionExpired)
    ));

    // 302 redirect to /login -> SessionExpired (both no-redirect and redirect-following).
    let mut r302 = HashMap::new();
    r302.insert("/api/".into(), MockReply::redirect("/login/en/"));
    r302.insert(
        "/login/en/".into(),
        MockReply::ok("text/html", "<html>login</html>"),
    );
    let s302 = MockServer::start(r302).await;
    let c302_nore = AccountClient::with_base(no_redirect_http_client(), &s302.base_url);
    assert!(matches!(
        c302_nore.check_session(&cookies).await,
        Err(Error::SessionExpired)
    ));
    let c302_follow = AccountClient::with_base(http_client(), &s302.base_url);
    assert!(matches!(
        c302_follow.check_session(&cookies).await,
        Err(Error::SessionExpired)
    ));

    // 503 -> Error::Http, NEVER SessionExpired!
    let mut r503 = HashMap::new();
    r503.insert(
        "/api/".into(),
        MockReply::status(503, "text/html", "maintenance"),
    );
    let s503 = MockServer::start(r503).await;
    let c503 = AccountClient::with_base(http_client(), &s503.base_url);
    assert!(matches!(
        c503.check_session(&cookies).await,
        Err(Error::Http {
            status: Some(503),
            ..
        })
    ));

    // Unreachable port (connection error) -> Error::Http, NEVER SessionExpired!
    let dead = AccountClient::with_base(http_client(), "http://127.0.0.1:9");
    assert!(matches!(
        dead.check_session(&cookies).await,
        Err(Error::Http { .. })
    ));
}

struct SyntheticBuild {
    routes: HashMap<String, MockReply>,
    win_exe_path: String,
    mac_exe_path: String,
    win_blte_route: String,
    casc_archive_route: String,
}

fn build_synthetic_tact_release(corrupt_win_file: bool, traversal_entry: bool) -> SyntheticBuild {
    let win_exe_bytes = b"MZ-synthetic-windows-binary-payload-for-testing".to_vec();
    let mac_plist_bytes =
        b"<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>".to_vec();
    let mac_exe_bytes = b"\xcf\xfa\xed\xfe-synthetic-macos-macho-binary".to_vec();
    let casc_payload = b"CASC-data-object-for-both-platforms-content".to_vec();

    let win_ckey = Key::md5(&win_exe_bytes);
    let mac_plist_ckey = Key::md5(&mac_plist_bytes);
    let mac_exe_ckey = Key::md5(&mac_exe_bytes);

    let mut win_blte = fixtures::blte_encode(&win_exe_bytes);
    let win_ekey = ekey_of(&win_blte);
    if corrupt_win_file && let Some(last) = win_blte.last_mut() {
        *last ^= 0xFF;
    }

    let mac_plist_blte = fixtures::blte_encode(&mac_plist_bytes);
    let mac_plist_ekey = ekey_of(&mac_plist_blte);

    let mac_exe_blte = fixtures::blte_encode(&mac_exe_bytes);
    let mac_exe_ekey = ekey_of(&mac_exe_blte);

    let casc_blte = fixtures::blte_encode(&casc_payload);
    let casc_ekey = ekey_of(&casc_blte);

    // Put the CASC object inside a synthetic CDN archive (with leading padding to test Range offset!).
    let archive_pad = vec![0xAAu8; 32];
    let casc_offset = archive_pad.len() as u32;
    let mut archive_bytes = archive_pad;
    archive_bytes.extend_from_slice(&casc_blte);
    let archive_index =
        fixtures::archive_index(&[(casc_ekey, casc_blte.len() as u32, casc_offset)]);
    let archive_key = archive_index.name();

    let win_entry_name = if traversal_entry {
        "../../escape.exe"
    } else {
        "Demo.exe"
    };

    // InstallManifest with both Windows (0) and OSX (1, 2) entries.
    let install_raw = fixtures::install_manifest(
        &[
            ("Windows", 1, &[0]),
            ("OSX", 1, &[1, 2]),
            ("enUS", 4, &[0, 1, 2]),
        ],
        &[
            (win_entry_name, win_ckey, win_exe_bytes.len() as u32),
            (
                "Demo.app/Contents/Info.plist",
                mac_plist_ckey,
                mac_plist_bytes.len() as u32,
            ),
            (
                "Demo.app/Contents/MacOS/Demo",
                mac_exe_ckey,
                mac_exe_bytes.len() as u32,
            ),
        ],
    );
    let install_ckey = Key::md5(&install_raw);
    let install_blte = fixtures::blte_encode(&install_raw);
    let install_ekey = ekey_of(&install_blte);

    // DownloadManifest containing the archived CASC object for both Windows & OSX.
    let download_raw = fixtures::download_manifest(
        3,
        &[(casc_ekey, casc_blte.len() as u64, 0)],
        &[("Windows", 1, &[0]), ("OSX", 1, &[0]), ("enUS", 4, &[0])],
    );
    let download_ckey = Key::md5(&download_raw);
    let download_blte = fixtures::blte_encode(&download_raw);
    let download_ekey = ekey_of(&download_blte);

    // EncodingTable mapping every content key -> encoding key.
    let encoding_raw = fixtures::encoding_table(&[
        (win_ckey, win_exe_bytes.len() as u64, vec![win_ekey]),
        (
            mac_plist_ckey,
            mac_plist_bytes.len() as u64,
            vec![mac_plist_ekey],
        ),
        (mac_exe_ckey, mac_exe_bytes.len() as u64, vec![mac_exe_ekey]),
        (install_ckey, install_raw.len() as u64, vec![install_ekey]),
        (
            download_ckey,
            download_raw.len() as u64,
            vec![download_ekey],
        ),
    ]);
    let encoding_ckey = Key::md5(&encoding_raw);
    let encoding_blte = fixtures::blte_encode(&encoding_raw);
    let encoding_ekey = ekey_of(&encoding_blte);

    let build_cfg = fixtures::build_config(&[
        ("root", &Key::md5(b"root").to_hex()),
        (
            "encoding",
            &format!("{} {}", encoding_ckey.to_hex(), encoding_ekey.to_hex()),
        ),
        (
            "encoding-size",
            &format!("{} {}", encoding_raw.len(), encoding_blte.len()),
        ),
        (
            "install",
            &format!("{} {}", install_ckey.to_hex(), install_ekey.to_hex()),
        ),
        (
            "install-size",
            &format!("{} {}", install_raw.len(), install_blte.len()),
        ),
        (
            "download",
            &format!("{} {}", download_ckey.to_hex(), download_ekey.to_hex()),
        ),
        (
            "download-size",
            &format!("{} {}", download_raw.len(), download_blte.len()),
        ),
    ]);
    let build_key = Key::md5(&build_cfg);

    let cdn_cfg = fixtures::cdn_config(&[("archives", &archive_key.to_hex())]);
    let cdn_key = Key::md5(&cdn_cfg);

    let product_cfg = serde_json::json!({
        "all": {
            "config": {
                "product": "demo",
                "supported_locales": ["enUS"],
                "data_dir": "Data"
            }
        },
        "platform": {
            "win": {
                "config": {
                    "tags": ["Windows"],
                    "binaries": { "game": { "relative_path": "Demo.exe", "launch_arguments": ["-win"] } }
                }
            },
            "mac": {
                "config": {
                    "tags": ["OSX"],
                    "binaries": { "game": { "relative_path": "Demo.app", "launch_arguments": ["-mac"] } }
                }
            }
        }
    })
    .to_string()
    .into_bytes();
    let product_cfg_key = Key::md5(&product_cfg);

    let versions = fixtures::bpsv_table(
        &[
            ("Region", "STRING:0"),
            ("BuildConfig", "HEX:16"),
            ("CDNConfig", "HEX:16"),
            ("KeyRing", "HEX:16"),
            ("BuildId", "DEC:4"),
            ("VersionsName", "STRING:0"),
            ("ProductConfig", "HEX:16"),
        ],
        &[&[
            "us",
            &build_key.to_hex(),
            &cdn_key.to_hex(),
            "",
            "100",
            "1.0.0.100",
            &product_cfg_key.to_hex(),
        ]],
        Some(1),
    );
    let cdns = fixtures::bpsv_table(
        &[
            ("Name", "STRING:0"),
            ("Path", "STRING:0"),
            ("Hosts", "STRING:0"),
            ("Servers", "STRING:0"),
            ("ConfigPath", "STRING:0"),
        ],
        &[&["us", "tpr/demo", "127.0.0.1", "", "tpr/configs/data"]],
        Some(2),
    );

    let win_blte_route = sharded("/tpr/demo/data", &win_ekey.to_hex());
    let casc_archive_route = sharded("/tpr/demo/data", &archive_key.to_hex());

    let mut routes = HashMap::new();
    routes.insert(
        "/v2/products/demo/versions".into(),
        MockReply::ok("text/plain", versions),
    );
    routes.insert(
        "/v2/products/demo/cdns".into(),
        MockReply::ok("text/plain", cdns),
    );
    routes.insert(
        sharded("/tpr/configs/data", &product_cfg_key.to_hex()),
        MockReply::ok("application/json", product_cfg),
    );
    routes.insert(
        sharded("/tpr/demo/config", &build_key.to_hex()),
        MockReply::ok("text/plain", build_cfg),
    );
    routes.insert(
        sharded("/tpr/demo/config", &cdn_key.to_hex()),
        MockReply::ok("text/plain", cdn_cfg),
    );
    routes.insert(
        sharded("/tpr/demo/data", &encoding_ekey.to_hex()),
        MockReply::ok("application/octet-stream", encoding_blte),
    );
    routes.insert(
        sharded("/tpr/demo/data", &install_ekey.to_hex()),
        MockReply::ok("application/octet-stream", install_blte),
    );
    routes.insert(
        sharded("/tpr/demo/data", &download_ekey.to_hex()),
        MockReply::ok("application/octet-stream", download_blte),
    );
    routes.insert(
        win_blte_route.clone(),
        MockReply::ok("application/octet-stream", win_blte),
    );
    routes.insert(
        sharded("/tpr/demo/data", &mac_plist_ekey.to_hex()),
        MockReply::ok("application/octet-stream", mac_plist_blte),
    );
    routes.insert(
        sharded("/tpr/demo/data", &mac_exe_ekey.to_hex()),
        MockReply::ok("application/octet-stream", mac_exe_blte),
    );
    routes.insert(
        format!("{}.index", sharded("/tpr/demo/data", &archive_key.to_hex())),
        MockReply::ok("application/octet-stream", archive_index.bytes().to_vec()),
    );
    routes.insert(
        casc_archive_route.clone(),
        MockReply::ok("application/octet-stream", archive_bytes),
    );

    SyntheticBuild {
        routes,
        win_exe_path: "Demo.exe".into(),
        mac_exe_path: "Demo.app/Contents/MacOS/Demo".into(),
        win_blte_route,
        casc_archive_route,
    }
}

#[tokio::test]
async fn installer_windows_macos_resume_verify_repair_and_metadata() {
    let synth = build_synthetic_tact_release(false, false);
    let server = MockServer::start(synth.routes).await;
    let client = http_client();

    // 1. Windows install + size estimate + resume + verify + repair.
    let win_dir = tempfile::tempdir().expect("win tempdir");
    let mut win_opts = InstallOptions::new(
        "demo",
        Region::Us,
        TargetPlatform::Windows,
        "enUS",
        win_dir.path(),
    );
    win_opts.ribbit_base_url = Some(format!("{}/v2", server.base_url));
    win_opts.cdn_base_override = Some(server.base_url.clone());

    let est = estimate_size(&client, &win_opts)
        .await
        .expect("estimate win");
    assert_eq!(est.file_count, 1);
    assert_eq!(est.object_count, 4);
    assert!(est.install_bytes > 0);

    let cancel = AtomicBool::new(false);
    let saw_download = AtomicUsize::new(0);
    let res = install_or_update(&client, &win_opts, &cancel, |p| {
        if p.phase == InstallPhase::Downloading {
            saw_download.fetch_add(1, Ordering::Relaxed);
        }
    })
    .await
    .expect("install win");
    assert_eq!(res.files_written, 1);
    assert_eq!(res.objects_written, 4);
    assert!(saw_download.load(Ordering::Relaxed) >= 1);
    assert!(win_dir.path().join(&synth.win_exe_path).is_file());
    assert!(!win_dir.path().join(&synth.mac_exe_path).exists());
    assert!(win_dir.path().join(BUILD_INFO_FILE).is_file());
    assert!(win_dir.path().join(LOCAL_PRODUCT_DB_FILE).is_file());

    let hits_after_first = server.hits(&synth.win_blte_route);
    let archive_hits_after_first = server.hits(&synth.casc_archive_route);
    assert_eq!(hits_after_first, 1);
    assert_eq!(archive_hits_after_first, 1);

    // Verify succeeds.
    let report = verify_install(&client, &win_opts, &cancel, |_| {})
        .await
        .expect("verify ok");
    assert!(report.is_ok());
    assert_eq!(report.intact_files, 1);
    assert_eq!(report.total_objects, 4);

    // Resuming / re-running skips already-intact files and CASC objects!
    let res2 = install_or_update(&client, &win_opts, &cancel, |_| {})
        .await
        .expect("resume noop");
    assert_eq!(res2.files_written, 0);
    assert_eq!(res2.objects_written, 0);
    assert_eq!(server.hits(&synth.win_blte_route), hits_after_first);
    assert_eq!(
        server.hits(&synth.casc_archive_route),
        archive_hits_after_first
    );

    // Corrupting the file is caught by verify_install and repaired by install_or_update.
    std::fs::write(win_dir.path().join(&synth.win_exe_path), b"corrupted").expect("corrupt");
    let bad_report = verify_install(&client, &win_opts, &cancel, |_| {})
        .await
        .expect("verify corrupt");
    assert!(!bad_report.is_ok());
    assert_eq!(bad_report.corrupt_or_missing_files.len(), 1);

    let repaired = install_or_update(&client, &win_opts, &cancel, |_| {})
        .await
        .expect("repair");
    assert_eq!(repaired.files_written, 1);
    assert_eq!(repaired.objects_written, 0);
    assert!(
        verify_install(&client, &win_opts, &cancel, |_| {})
            .await
            .expect("verify post-repair")
            .is_ok()
    );

    // 2. macOS install writes only `.app` bundle files and detects cleanly.
    let mac_dir = tempfile::tempdir().expect("mac tempdir");
    let mut mac_opts = InstallOptions::new(
        "demo",
        Region::Us,
        TargetPlatform::MacOs,
        "enUS",
        mac_dir.path(),
    );
    mac_opts.ribbit_base_url = Some(format!("{}/v2", server.base_url));
    mac_opts.cdn_base_override = Some(server.base_url.clone());

    let mac_res = install_or_update(&client, &mac_opts, &cancel, |_| {})
        .await
        .expect("install mac");
    assert_eq!(mac_res.files_written, 2);
    assert!(mac_dir.path().join(&synth.mac_exe_path).is_file());
    assert!(!mac_dir.path().join(&synth.win_exe_path).exists());

    let launch = mac_res
        .product_config
        .resolve_launch(mac_dir.path(), TargetPlatform::MacOs)
        .expect("mac launch");
    assert_eq!(launch.executable, mac_dir.path().join(&synth.mac_exe_path));
    assert_eq!(launch.launch_arguments, ["-mac"]);

    let detected = detect::detect_install_dir(mac_dir.path()).expect("detect mac");
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].platform, TargetPlatform::MacOs);
    assert_eq!(
        detected[0].executable.as_deref(),
        Some(mac_dir.path().join(&synth.mac_exe_path).as_path())
    );
}

#[tokio::test]
async fn installer_rejects_corrupt_md5_traversal_and_honors_cancel() {
    let client = http_client();

    // 1. Corrupt BLTE chunk rejected before committing to disk.
    let bad_synth = build_synthetic_tact_release(true, false);
    let bad_server = MockServer::start(bad_synth.routes).await;
    let dir1 = tempfile::tempdir().expect("tempdir1");
    let mut opts1 = InstallOptions::new(
        "demo",
        Region::Us,
        TargetPlatform::Windows,
        "enUS",
        dir1.path(),
    );
    opts1.ribbit_base_url = Some(format!("{}/v2", bad_server.base_url));
    opts1.cdn_base_override = Some(bad_server.base_url.clone());

    let cancel = AtomicBool::new(false);
    let err = install_or_update(&client, &opts1, &cancel, |_| {})
        .await
        .expect_err("corrupt object must fail");
    assert!(
        matches!(
            err,
            Error::Integrity { .. } | Error::Tact(irori_tact::Error::Integrity { .. })
        ),
        "unexpected error: {err}"
    );
    assert!(!dir1.path().join("Demo.exe").exists());

    // 2. Path traversal entry in manifest rejected cleanly.
    let trav_synth = build_synthetic_tact_release(false, true);
    let trav_server = MockServer::start(trav_synth.routes).await;
    let dir2 = tempfile::tempdir().expect("tempdir2");
    let mut opts2 = InstallOptions::new(
        "demo",
        Region::Us,
        TargetPlatform::Windows,
        "enUS",
        dir2.path(),
    );
    opts2.ribbit_base_url = Some(format!("{}/v2", trav_server.base_url));
    opts2.cdn_base_override = Some(trav_server.base_url.clone());

    let err2 = install_or_update(&client, &opts2, &cancel, |_| {})
        .await
        .expect_err("traversal must fail");
    assert!(
        matches!(
            err2,
            Error::UnsafePath(_) | Error::Tact(irori_tact::Error::UnsafePath(_))
        ),
        "unexpected error: {err2}"
    );

    // 3. Cancellation aborts immediately with Error::Cancelled.
    let pre_cancelled = AtomicBool::new(true);
    let err3 = install_or_update(&client, &opts2, &pre_cancelled, |_| {})
        .await
        .expect_err("cancelled must fail");
    assert!(matches!(err3, Error::Cancelled), "unexpected error: {err3}");
}
