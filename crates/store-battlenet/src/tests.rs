// SPDX-License-Identifier: GPL-3.0-or-later
//! Comprehensive offline tests for [`BattleNetStore`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use irori_core::{
    EventBus, HostPlatform, InstallInfoQuery, InstallPlatform, InstallRequest, LaunchEnvironment,
    LoginFlow, Outcome, RemoveArgs, Runner, SessionExpired, Store as _, UpdateRequest, WineKind,
    WineLaunch,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use irori_tact::{Key, blte, fixtures};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::records::InstalledRecord;
use crate::{BattleNetStore, Endpoints, Layout, store_impl};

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
    routes: Arc<Mutex<HashMap<String, MockReply>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockServer {
    async fn start(routes: HashMap<String, MockReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let routes = Arc::new(Mutex::new(routes));
        let routes_bg = Arc::clone(&routes);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes_bg);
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
                    let mut range_hdr = None;
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("range")
                        {
                            range_hdr = Some(v.trim().to_owned());
                        }
                    }

                    let reply = routes
                        .lock()
                        .expect("routes lock")
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| MockReply::status(404, "text/plain", b"not found"));

                    let (status, body) = if let Some(range) = range_hdr
                        && reply.status == 200
                        && let Some(spec) = range.strip_prefix("bytes=")
                        && let Some((s, e)) = spec.split_once('-')
                        && let (Ok(start), Ok(end)) = (s.parse::<usize>(), e.parse::<usize>())
                        && start <= end
                        && end < reply.body.len()
                    {
                        (206, reply.body[start..=end].to_vec())
                    } else {
                        (reply.status, reply.body)
                    };

                    let reason = match status {
                        200 => "OK",
                        206 => "Partial Content",
                        302 => "Found",
                        401 => "Unauthorized",
                        403 => "Forbidden",
                        404 => "Not Found",
                        503 => "Service Unavailable",
                        _ => "Status",
                    };
                    let mut head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        reply.content_type,
                        body.len()
                    );
                    if let Some(loc) = reply.location {
                        head.push_str(&format!("Location: {loc}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            routes,
            handle,
        }
    }

    fn set_route(&self, path: impl Into<String>, reply: MockReply) {
        self.routes
            .lock()
            .expect("routes lock")
            .insert(path.into(), reply);
    }
}

fn settings_fn(enabled: bool, region: &str) -> SettingsFn {
    let app = AppSettings {
        battlenet: enabled,
        battlenet_region: region.to_string(),
        ..AppSettings::default()
    };
    let arc = Arc::new(app);
    Arc::new(move || Arc::clone(&arc))
}

fn temp_layout(dir: &tempfile::TempDir) -> Layout {
    Layout::new(dir.path().join("config"), dir.path().join("cache"))
}

fn sharded(prefix: &str, hash: &str) -> String {
    let p1 = hash.get(..2).unwrap_or("");
    let p2 = hash.get(2..4).unwrap_or("");
    format!("{prefix}/{p1}/{p2}/{hash}")
}

fn ekey_of(blte_bytes: &[u8]) -> Key {
    blte::encoding_key(blte_bytes).expect("blte encoding key")
}

fn sample_signin_payload() -> String {
    serde_json::json!({
        "cookies": [
            {
                "name": "SESSION",
                "value": "bnet-test-session-token-123",
                "domain": "account.battle.net",
                "path": "/",
                "secure": true,
                "http_only": true
            }
        ]
    })
    .to_string()
}

fn add_catalog_routes(routes: &mut HashMap<String, MockReply>) {
    let wow_cover_hash = "22222222222222222222222222222222";
    let wow_banner_hash = "33333333333333333333333333333333";
    let ow2_cover_hash = "44444444444444444444444444444444";

    let root_doc = serde_json::json!({
        "types": {
            "definitions": [
                { "id": "retail", "category": "cat_live" }
            ]
        },
        "installs": {
            "wow": { "tact_product": "wow" },
            "prometheus": { "tact_product": "pro" }
        },
        "strings": {
            "default": {
                "wow#NAME": "World of Warcraft",
                "wow#GENRE": "MMORPG",
                "pro#NAME": "Overwatch 2",
                "pro#GENRE": "FPS"
            }
        },
        "files": {
            "default": {
                "wow#COVER": { "hash": wow_cover_hash, "name": "wow-cover.jpg" },
                "wow#BANNER": { "hash": wow_banner_hash, "name": "wow-banner.jpg" },
                "pro#COVER": { "hash": ow2_cover_hash, "name": "ow2-cover.jpg" }
            }
        },
        "products": [
            {
                "id": "WoW",
                "base": {
                    "uid": "wow",
                    "tab_order": 1,
                    "name": "wow#NAME",
                    "genre": "wow#GENRE",
                    "key_art": "wow#COVER",
                    "background": "wow#BANNER",
                    "supported_platforms": ["win", "mac"],
                    "types": { "retail": {} }
                }
            },
            {
                "id": "Pro",
                "base": {
                    "uid": "prometheus",
                    "tab_order": 2,
                    "name": "pro#NAME",
                    "genre": "pro#GENRE",
                    "key_art": "pro#COVER",
                    "misc_flags": ["play_for_free"],
                    "supported_platforms": ["win"],
                    "types": { "retail": {} }
                }
            }
        ],
        "fragments": []
    })
    .to_string()
    .into_bytes();
    let root_hash = Key::md5(&root_doc).to_hex();

    let catalog_cfg = format!("root = {root_hash}\n").into_bytes();
    let cfg_hash = Key::md5(&catalog_cfg).to_hex();

    let cat_versions = fixtures::bpsv_table(
        &[
            ("Region", "STRING:0"),
            ("BuildConfig", "HEX:16"),
            ("CDNConfig", "HEX:16"),
            ("KeyRing", "HEX:16"),
            ("BuildId", "DEC:4"),
            ("VersionsName", "STRING:0"),
            ("ProductConfig", "HEX:16"),
        ],
        &[&["PUB-30", &cfg_hash, "", "", "1", "10", ""]],
        Some(1),
    );

    routes.insert(
        "/v2/products/catalogs/versions".into(),
        MockReply::ok("text/plain", cat_versions),
    );
    routes.insert(
        sharded("/tpr/catalogs/config", &cfg_hash),
        MockReply::ok("text/plain", catalog_cfg),
    );
    routes.insert(
        sharded("/tpr/catalogs/data", &root_hash),
        MockReply::ok("application/json", root_doc),
    );
}

fn add_tact_product_routes(
    routes: &mut HashMap<String, MockReply>,
    product: &str,
    version_name: &str,
    build_id: &str,
    win_payload: &[u8],
    include_mac: bool,
) {
    let mac_plist_bytes =
        b"<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>".to_vec();
    let mac_exe_bytes = b"\xcf\xfa\xed\xfe-synthetic-macos-macho-binary".to_vec();
    let casc_payload = format!("CASC-object-{version_name}").into_bytes();

    let win_ckey = Key::md5(win_payload);
    let mac_plist_ckey = Key::md5(&mac_plist_bytes);
    let mac_exe_ckey = Key::md5(&mac_exe_bytes);

    let win_blte = fixtures::blte_encode(win_payload);
    let win_ekey = ekey_of(&win_blte);
    let mac_plist_blte = fixtures::blte_encode(&mac_plist_bytes);
    let mac_plist_ekey = ekey_of(&mac_plist_blte);
    let mac_exe_blte = fixtures::blte_encode(&mac_exe_bytes);
    let mac_exe_ekey = ekey_of(&mac_exe_blte);
    let casc_blte = fixtures::blte_encode(&casc_payload);
    let casc_ekey = ekey_of(&casc_blte);

    let archive_pad = vec![0xAAu8; 16];
    let casc_offset = archive_pad.len() as u32;
    let mut archive_bytes = archive_pad;
    archive_bytes.extend_from_slice(&casc_blte);
    let archive_index =
        fixtures::archive_index(&[(casc_ekey, casc_blte.len() as u32, casc_offset)]);
    let archive_key = archive_index.name();

    let install_raw = if include_mac {
        fixtures::install_manifest(
            &[
                ("Windows", 1, &[0]),
                ("OSX", 1, &[1, 2]),
                ("enUS", 4, &[0, 1, 2]),
            ],
            &[
                ("Demo.exe", win_ckey, win_payload.len() as u32),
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
        )
    } else {
        fixtures::install_manifest(
            &[("Windows", 1, &[0]), ("enUS", 4, &[0])],
            &[("Demo.exe", win_ckey, win_payload.len() as u32)],
        )
    };
    let install_ckey = Key::md5(&install_raw);
    let install_blte = fixtures::blte_encode(&install_raw);
    let install_ekey = ekey_of(&install_blte);

    let download_raw = fixtures::download_manifest(
        3,
        &[(casc_ekey, casc_blte.len() as u64, 0)],
        &[("Windows", 1, &[0]), ("OSX", 1, &[0]), ("enUS", 4, &[0])],
    );
    let download_ckey = Key::md5(&download_raw);
    let download_blte = fixtures::blte_encode(&download_raw);
    let download_ekey = ekey_of(&download_blte);

    let encoding_raw = fixtures::encoding_table(&[
        (win_ckey, win_payload.len() as u64, vec![win_ekey]),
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

    let product_cfg = if include_mac {
        serde_json::json!({
            "all": { "config": { "product": product, "supported_locales": ["enUS"], "data_dir": "Data" } },
            "platform": {
                "win": { "config": { "tags": ["Windows"], "binaries": { "game": { "relative_path": "Demo.exe", "launch_arguments": ["-win"] } } } },
                "mac": { "config": { "tags": ["OSX"], "binaries": { "game": { "relative_path": "Demo.app", "launch_arguments": ["-mac"] } } } }
            }
        })
    } else {
        serde_json::json!({
            "all": { "config": { "product": product, "supported_locales": ["enUS"], "data_dir": "Data" } },
            "platform": {
                "win": { "config": { "tags": ["Windows"], "binaries": { "game": { "relative_path": "Demo.exe", "launch_arguments": ["-win"] } } } }
            }
        })
    }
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
            build_id,
            version_name,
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
        &[&[
            "us",
            &format!("tpr/{product}"),
            "127.0.0.1",
            "",
            "tpr/configs/data",
        ]],
        Some(2),
    );

    let data_prefix = format!("/tpr/{product}/data");
    let cfg_prefix = format!("/tpr/{product}/config");
    routes.insert(
        format!("/v2/products/{product}/versions"),
        MockReply::ok("text/plain", versions),
    );
    routes.insert(
        format!("/v2/products/{product}/cdns"),
        MockReply::ok("text/plain", cdns),
    );
    routes.insert(
        sharded("/tpr/configs/data", &product_cfg_key.to_hex()),
        MockReply::ok("application/json", product_cfg),
    );
    routes.insert(
        sharded(&cfg_prefix, &build_key.to_hex()),
        MockReply::ok("text/plain", build_cfg),
    );
    routes.insert(
        sharded(&cfg_prefix, &cdn_key.to_hex()),
        MockReply::ok("text/plain", cdn_cfg),
    );
    routes.insert(
        sharded(&data_prefix, &encoding_ekey.to_hex()),
        MockReply::ok("application/octet-stream", encoding_blte),
    );
    routes.insert(
        sharded(&data_prefix, &install_ekey.to_hex()),
        MockReply::ok("application/octet-stream", install_blte),
    );
    routes.insert(
        sharded(&data_prefix, &download_ekey.to_hex()),
        MockReply::ok("application/octet-stream", download_blte),
    );
    routes.insert(
        sharded(&data_prefix, &win_ekey.to_hex()),
        MockReply::ok("application/octet-stream", win_blte),
    );
    routes.insert(
        sharded(&data_prefix, &mac_plist_ekey.to_hex()),
        MockReply::ok("application/octet-stream", mac_plist_blte),
    );
    routes.insert(
        sharded(&data_prefix, &mac_exe_ekey.to_hex()),
        MockReply::ok("application/octet-stream", mac_exe_blte),
    );
    routes.insert(
        sharded(&data_prefix, &archive_key.to_hex()),
        MockReply::ok("application/octet-stream", archive_bytes),
    );
    routes.insert(
        format!("{}.index", sharded(&data_prefix, &archive_key.to_hex())),
        MockReply::ok("application/octet-stream", archive_index.bytes().to_vec()),
    );
}

#[tokio::test]
async fn init_and_opt_in_gating() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        BattleNetStore::with_layout(EventBus::new(), settings_fn(false, "us"), temp_layout(&dir));
    assert_eq!(store.runner(), Runner::BattleNet);
    store.init().await.expect("init");
    assert!(store.user().is_none());
    assert!(store.games().is_empty());
    assert!(store.login(&sample_signin_payload()).await.is_err());

    match store.login_flow() {
        LoginFlow::Browser { url, .. } => {
            assert_eq!(
                url,
                "https://account.battle.net/oauth2/authorization/account-settings"
            );
        }
        other => panic!("expected LoginFlow::Browser, got {other:?}"),
    }
}

#[tokio::test]
async fn login_refresh_session_expired_vs_5xx_and_logout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut routes = HashMap::new();
    add_catalog_routes(&mut routes);
    routes.insert(
        "/api/".into(),
        MockReply::ok(
            "application/json",
            r#"{"authenticated":true,"accountId":42}"#,
        ),
    );
    routes.insert(
        "/api/overview".into(),
        MockReply::ok(
            "application/json",
            r#"{"accountId":42,"battleTag":"Thrall#1234","region":"US"}"#,
        ),
    );
    routes.insert(
        "/api/games-and-subs".into(),
        MockReply::ok(
            "application/json",
            r#"{"gameAccounts":[{"titleId":5730135,"localizedGameName":"World of Warcraft","gameAccountStatus":"ACTIVE"}]}"#,
        ),
    );
    routes.insert(
        "/api/classic-games".into(),
        MockReply::ok(
            "application/json",
            r#"{"classicGames":[{"localizedGameName":"Diablo"}]}"#,
        ),
    );
    let server = MockServer::start(routes).await;

    let endpoints = Endpoints {
        ribbit_base: Some(format!("{}/v2", server.base_url)),
        cdn_base: Some(server.base_url.clone()),
        account_base: Some(server.base_url.clone()),
        skip_host_scan: true,
        ..Default::default()
    };

    let layout = temp_layout(&dir);
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        layout.clone(),
        endpoints.clone(),
    );
    store.init().await.expect("init");

    // Signed-out optional-account refresh fetches public catalog (Overwatch 2 is F2P).
    store.refresh(false).await.expect("signed-out refresh");
    assert!(store.user().is_none());
    assert!(store.game("pro").is_some());

    // Sign in with irori-sign-in JSON cookie payload.
    let user = store.login(&sample_signin_payload()).await.expect("login");
    assert_eq!(user.account_id, "42");
    assert_eq!(user.display_name, "Thrall#1234");
    assert!(layout.auth_file().is_file());

    // Refresh merges owned modern + classic games with catalog artwork.
    store.refresh(true).await.expect("signed-in refresh");
    let wow = store.game("wow").expect("owned WoW");
    assert_eq!(wow.title, "World of Warcraft");
    assert!(
        wow.art_cover.as_deref().is_some_and(
            |u| u.ends_with("/tpr/catalogs/data/22/22/22222222222222222222222222222222")
        ),
        "unexpected wow cover: {:?}",
        wow.art_cover
    );
    assert!(wow.is_mac_native);
    assert!(store.game("drtl").is_some());

    // Reopening from disk restores persisted login & library without network.
    let reopened = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        layout.clone(),
        endpoints.clone(),
    );
    reopened.init().await.expect("reopened init");
    assert_eq!(
        reopened.user().expect("restored user").display_name,
        "Thrall#1234"
    );
    assert!(reopened.game("wow").is_some());

    // 503 must NOT produce SessionExpired.
    server.set_route(
        "/api/",
        MockReply::status(503, "text/plain", b"service unavailable"),
    );
    let err_503 = reopened.refresh(false).await.expect_err("503 fails");
    assert!(
        !store_impl::is_session_expired(&err_503),
        "503 must not trigger SessionExpired: {err_503:#}"
    );

    // 401 MUST produce SessionExpired(Runner::BattleNet).
    server.set_route(
        "/api/",
        MockReply::status(401, "text/plain", b"unauthorized"),
    );
    let err_401 = reopened.refresh(false).await.expect_err("401 fails");
    let expired = SessionExpired::of(&err_401).expect("SessionExpired on 401");
    assert_eq!(expired.runner, Runner::BattleNet);

    // Login redirect MUST also produce SessionExpired.
    server.set_route(
        "/api/",
        MockReply::redirect("https://account.battle.net/login/en/"),
    );
    let err_redir = reopened.refresh(false).await.expect_err("redirect fails");
    assert!(SessionExpired::of(&err_redir).is_some());

    // Logout removes encrypted auth file and clears account games.
    reopened.logout().await.expect("logout");
    assert!(reopened.user().is_none());
    assert!(!layout.auth_file().exists());
}

#[tokio::test]
async fn install_info_chooses_mac_when_available_else_windows() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut routes = HashMap::new();
    add_tact_product_routes(&mut routes, "wow", "11.0.0.1", "100", b"MZ-wow-v1", true);
    add_tact_product_routes(&mut routes, "pro", "2.10.0.1", "200", b"MZ-ow2-v1", false);
    let server = MockServer::start(routes).await;

    let mac_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        temp_layout(&dir),
        Endpoints {
            ribbit_base: Some(format!("{}/v2", server.base_url)),
            cdn_base: Some(server.base_url.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Mac),
            ..Default::default()
        },
    );

    let wow_info = mac_store
        .install_info("wow", InstallPlatform::Mac, &InstallInfoQuery::default())
        .await
        .expect("wow mac install_info");
    assert_eq!(wow_info.platform, InstallPlatform::Mac);
    assert!(wow_info.is_native);
    assert_eq!(wow_info.version.as_deref(), Some("11.0.0.1"));
    assert!(wow_info.download_size > 0);

    // Overwatch 2 has no OSX build -> falls back to Windows on macOS.
    let pro_info = mac_store
        .install_info("pro", InstallPlatform::Mac, &InstallInfoQuery::default())
        .await
        .expect("pro fallback install_info");
    assert_eq!(pro_info.platform, InstallPlatform::Windows);
    assert!(!pro_info.is_native);
}

#[tokio::test]
async fn mock_http_install_update_repair_pin_and_uninstall_lifecycle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut routes = HashMap::new();
    add_tact_product_routes(&mut routes, "demo", "1.0.0.100", "100", b"MZ-demo-v1", true);
    let server = MockServer::start(routes).await;

    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        temp_layout(&dir),
        Endpoints {
            ribbit_base: Some(format!("{}/v2", server.base_url)),
            cdn_base: Some(server.base_url.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    );

    // 1. Install v1 with progress tracking.
    let install_base = dir.path().join("games");
    let progress_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&progress_hits);
    let mut ctx = OpContext::detached();
    ctx.progress = Arc::new(move |_| {
        hits_clone.fetch_add(1, Ordering::Relaxed);
    });
    let outcome = store
        .install(
            "demo",
            &InstallRequest {
                path: install_base.clone(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            ctx,
        )
        .await
        .expect("install v1");
    assert_eq!(outcome, Outcome::Done);
    assert!(progress_hits.load(Ordering::Relaxed) > 0);

    let game = store.game("demo").expect("installed demo");
    let install_dir = game.install_path().expect("install_path");
    assert_eq!(
        std::fs::read(install_dir.join("Demo.exe")).expect("read Demo.exe"),
        b"MZ-demo-v1"
    );
    assert!(install_dir.join(".build.info").is_file());
    assert!(install_dir.join(".product.db").is_file());
    assert_eq!(
        game.install.as_ref().map(|i| i.version.as_str()),
        Some("1.0.0.100")
    );

    // 2. Publish v2 on mock server; check pinned vs unpinned updatable_games.
    let mut v2_routes = HashMap::new();
    add_tact_product_routes(
        &mut v2_routes,
        "demo",
        "2.0.0.200",
        "200",
        b"MZ-demo-v2-new",
        true,
    );
    for (k, v) in v2_routes {
        server.set_route(k, v);
    }

    store
        .set_version_pinned("demo", true)
        .await
        .expect("pin version");
    assert!(
        store
            .updatable_games()
            .await
            .expect("updatable pinned")
            .is_empty()
    );

    store
        .set_version_pinned("demo", false)
        .await
        .expect("unpin version");
    assert_eq!(
        store.updatable_games().await.expect("updatable unpinned"),
        vec!["demo".to_string()]
    );

    // 3. Update to v2.
    let upd = store
        .update("demo", &UpdateRequest::default(), OpContext::detached())
        .await
        .expect("update v2");
    assert_eq!(upd, Outcome::Done);
    assert_eq!(
        std::fs::read(install_dir.join("Demo.exe")).expect("read updated Demo.exe"),
        b"MZ-demo-v2-new"
    );

    // 4. Corrupt Demo.exe and verify repair restores it.
    std::fs::write(install_dir.join("Demo.exe"), b"CORRUPTED").expect("corrupt file");
    let rep = store
        .repair("demo", OpContext::detached())
        .await
        .expect("repair");
    assert_eq!(rep, Outcome::Done);
    assert_eq!(
        std::fs::read(install_dir.join("Demo.exe")).expect("repaired Demo.exe"),
        b"MZ-demo-v2-new"
    );

    // 5. set_install_path updates persisted install path.
    let moved_dir = dir.path().join("moved-demo");
    std::fs::rename(&install_dir, &moved_dir).expect("rename");
    store
        .set_install_path("demo", &moved_dir)
        .await
        .expect("set_install_path");
    assert_eq!(
        store.game("demo").and_then(|g| g.install_path()),
        Some(moved_dir.clone())
    );

    // 6. Uninstall with delete_files=true removes directory via guarded helper.
    store
        .uninstall(
            "demo",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await
        .expect("uninstall");
    assert!(!moved_dir.exists());
    assert!(store.game("demo").is_none());

    // 7. Pre-cancelled install returns Outcome::Abort.
    let cancelled_ctx = OpContext::detached();
    cancelled_ctx.cancel.cancel();
    let aborted = store
        .install(
            "demo",
            &InstallRequest {
                path: install_base,
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            cancelled_ctx,
        )
        .await
        .expect("aborted install");
    assert_eq!(aborted, Outcome::Abort);
}

#[tokio::test]
async fn cross_platform_launch_plans_ricochet_block_and_delegated_fallback() {
    let dir = tempfile::tempdir().expect("tempdir");
    let game_dir = dir.path().join("game");
    std::fs::create_dir_all(&game_dir).expect("mkdir game");
    let win_exe = game_dir.join("Game.exe");
    std::fs::write(&win_exe, b"MZ").expect("write win exe");

    // macOS .app bundle with Info.plist + Mach-O binary.
    let app_bundle = game_dir.join("Game.app");
    std::fs::create_dir_all(app_bundle.join("Contents/MacOS")).expect("mkdir macos");
    std::fs::write(
        app_bundle.join("Contents/Info.plist"),
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
          <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\
          <plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>GameMac</string></dict></plist>",
    )
    .expect("write plist");
    let mac_bin = app_bundle.join("Contents/MacOS/GameMac");
    std::fs::write(&mac_bin, b"\xcf\xfa\xed\xfe").expect("write mac bin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&mac_bin, std::fs::Permissions::from_mode(0o755))
            .expect("chmod mac bin");
    }

    let make_req = |wine: Option<WineLaunch>, extra: Vec<&str>| LaunchRequest {
        settings: GameSettings {
            launcher_args: "--user-flag".into(),
            ..Default::default()
        },
        environment: LaunchEnvironment {
            wine,
            ..Default::default()
        },
        option: None,
        extra_args: extra.into_iter().map(String::from).collect(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("launch.log"),
    };

    let win_rec = InstalledRecord {
        product_code: "wow".into(),
        uid: "wow".into(),
        title: "World of Warcraft".into(),
        install_path: game_dir.to_string_lossy().into_owned(),
        platform: InstallPlatform::Windows,
        executable: "Game.exe".into(),
        launch_arguments: vec!["-launch".into()],
        ..Default::default()
    };

    // 1. Windows host -> native direct launch.
    let win_plan = crate::launch::build_plan_for_host(
        HostPlatform::Windows,
        &win_rec,
        &make_req(None, vec!["-extra"]),
        None,
        false,
    )
    .expect("windows launch plan");
    assert_eq!(win_plan.command.program, win_exe);
    assert!(!win_plan.track_wineserver);
    let win_args: Vec<String> = win_plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(win_args, vec!["-launch", "--user-flag", "-extra"]);
    assert_eq!(
        win_plan.command.env.get("STORE").map(String::as_str),
        Some("battlenet")
    );

    // 2. macOS host with native OSX .app bundle -> resolves Contents/MacOS/GameMac natively.
    let mac_rec = InstalledRecord {
        product_code: "wow".into(),
        uid: "wow".into(),
        title: "World of Warcraft".into(),
        install_path: game_dir.to_string_lossy().into_owned(),
        platform: InstallPlatform::Mac,
        executable: "Game.app".into(),
        launch_arguments: vec!["-mac".into()],
        ..Default::default()
    };
    let mac_native_plan = crate::launch::build_plan_for_host(
        HostPlatform::Mac,
        &mac_rec,
        &make_req(None, vec![]),
        None,
        false,
    )
    .expect("macOS native launch plan");
    assert_eq!(mac_native_plan.command.program, mac_bin);
    assert!(!mac_native_plan.track_wineserver);

    // 3. macOS host with Windows build -> Wine/bottle layer.
    let mac_wine = WineLaunch {
        bin: PathBuf::from("/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine"),
        build_bin: PathBuf::from(
            "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
        ),
        kind: WineKind::Crossover,
        prefix: dir.path().join("mac-bottle"),
        uses_umu: false,
        proton_verb: "waitforexitandrun",
    };
    let mac_wine_plan = crate::launch::build_plan_for_host(
        HostPlatform::Mac,
        &win_rec,
        &make_req(Some(mac_wine), vec![]),
        None,
        false,
    )
    .expect("macOS Wine launch plan");
    assert!(mac_wine_plan.track_wineserver);
    assert!(mac_wine_plan.command.env.contains_key("WINEPREFIX"));

    // 4. Linux host with Windows build -> Proton/umu runtime layer.
    let linux_proton = WineLaunch {
        bin: PathBuf::from("/usr/bin/umu-run"),
        build_bin: PathBuf::from("/opt/GE-Proton/proton"),
        kind: WineKind::Proton,
        prefix: dir.path().join("proton-pfx"),
        uses_umu: true,
        proton_verb: "waitforexitandrun",
    };
    let linux_plan = crate::launch::build_plan_for_host(
        HostPlatform::Linux,
        &win_rec,
        &make_req(Some(linux_proton.clone()), vec![]),
        None,
        false,
    )
    .expect("Linux Proton launch plan");
    assert_eq!(
        linux_plan.command.program,
        PathBuf::from("/usr/bin/umu-run")
    );
    assert!(linux_plan.track_wineserver);
    assert!(
        linux_plan
            .command
            .env
            .contains_key("STEAM_COMPAT_DATA_PATH")
    );

    // 5. Ricochet Anti-Cheat title blocked on Linux (both install & launch), allowed on Windows.
    let official_client = dir.path().join("Battle.net.exe");
    std::fs::write(&official_client, b"MZ-bnet-client").expect("write client");
    let official_ref = crate::launch::OfficialClient {
        exe: official_client.clone(),
        prefix: None,
    };
    let cod_rec = InstalledRecord {
        product_code: "codhq".into(),
        uid: "codhq".into(),
        title: "Call of Duty".into(),
        install_path: game_dir.to_string_lossy().into_owned(),
        platform: InstallPlatform::Windows,
        executable: "Game.exe".into(),
        ..Default::default()
    };
    let cod_linux_err = crate::launch::build_plan_for_host(
        HostPlatform::Linux,
        &cod_rec,
        &make_req(Some(linux_proton), vec![]),
        Some(&official_ref),
        false,
    )
    .expect_err("Ricochet blocked on Linux");
    assert!(cod_linux_err.to_string().contains("Ricochet"));

    let cod_win_plan = crate::launch::build_plan_for_host(
        HostPlatform::Windows,
        &cod_rec,
        &make_req(None, vec![]),
        Some(&official_ref),
        false,
    )
    .expect("Ricochet allowed on Windows");
    assert_eq!(cod_win_plan.command.program, official_client);

    let linux_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        temp_layout(&dir),
        Endpoints {
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    let install_err = linux_store
        .install(
            "codhq",
            &InstallRequest {
                path: dir.path().join("games"),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect_err("Ricochet install blocked on Linux");
    assert!(install_err.to_string().contains("Ricochet"));

    // 6. Delegated launch fallback for mandatory auto-login titles (Diablo IV `fenris`).
    let delegated_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        temp_layout(&dir),
        Endpoints {
            skip_host_scan: true,
            official_client_override: Some(official_client.clone()),
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    );
    delegated_store
        .import("fenris", &game_dir, InstallPlatform::Windows)
        .await
        .expect("import fenris");

    let default_gs = GameSettings::default();
    assert!(delegated_store.can_delegate_launch("fenris").await);
    assert!(
        delegated_store
            .delegates_launch("fenris", &default_gs, false)
            .await
    );
    // Offline or in-game login titles (like `wow`) do NOT delegate.
    assert!(
        !delegated_store
            .delegates_launch("fenris", &default_gs, true)
            .await
    );
    assert!(
        !delegated_store
            .delegates_launch("wow", &default_gs, false)
            .await
    );

    let delegated_plan = delegated_store
        .launch("fenris", &make_req(None, vec![]), OpContext::detached())
        .await
        .expect("delegated fenris launch");
    assert_eq!(delegated_plan.command.program, official_client);
    assert_eq!(
        delegated_plan
            .command
            .args
            .first()
            .map(|a| a.to_string_lossy().into_owned()),
        Some("--exec=launch Fen".to_string())
    );
}

#[tokio::test]
async fn local_adoption_rescan_local_and_import_work_while_signed_out() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wow_dir = dir.path().join("World of Warcraft");
    std::fs::create_dir_all(&wow_dir).expect("mkdir wow");
    std::fs::write(wow_dir.join("Wow.exe"), b"MZ").expect("write wow exe");
    let build_info = fixtures::bpsv_table(
        &[
            ("Branch", "STRING:0"),
            ("Active", "DEC:1"),
            ("Build Key", "HEX:16"),
            ("CDN Key", "HEX:16"),
            ("Install Key", "HEX:16"),
            ("IM Size", "DEC:4"),
            ("CDN Path", "STRING:0"),
            ("CDN Hosts", "STRING:0"),
            ("CDN Servers", "STRING:0"),
            ("Tags", "STRING:0"),
            ("Armadillo", "STRING:0"),
            ("Last Activated", "STRING:0"),
            ("Version", "STRING:0"),
            ("KeyRing", "HEX:16"),
            ("Product", "STRING:0"),
        ],
        &[&[
            "us",
            "1",
            "0123456789abcdef0123456789abcdef",
            "fedcba9876543210fedcba9876543210",
            "",
            "",
            "tpr/wow",
            "",
            "",
            "Windows x86_64 US? enUS text?",
            "",
            "",
            "11.0.5.57000",
            "",
            "wow",
        ]],
        None,
    );
    std::fs::write(wow_dir.join(".build.info"), build_info).expect("write .build.info");

    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings_fn(true, "us"),
        temp_layout(&dir),
        Endpoints {
            extra_scan_dirs: vec![wow_dir.clone()],
            skip_host_scan: true,
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    assert!(store.user().is_none());

    let changed = store.rescan_local().await.expect("rescan_local");
    assert!(changed);
    // Second rescan with no changes returns false.
    assert!(!store.rescan_local().await.expect("rescan_local again"));

    let wow = store.game("wow").expect("adopted WoW");
    assert!(wow.is_installed);
    assert_eq!(wow.install_path(), Some(wow_dir));
    assert_eq!(
        wow.install.as_ref().map(|i| i.version.as_str()),
        Some("11.0.5.57000")
    );

    // Extra info returns compatibility notes and Battle.net shop URL even while signed out.
    let extra = store.extra_info("wow").await.expect("extra_info");
    assert_eq!(extra.store_url.as_deref(), Some("https://shop.battle.net/"));
    assert!(extra.supported_platforms.contains(&InstallPlatform::Mac));
}
