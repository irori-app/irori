// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline unit and integration tests for opt-in Battle.net auto-login
//! (`iroriBattlenetServices`), `st_token` lifecycle, mock BGS WebSocket
//! handshakes, `login-<product>.json` generation, and error fallbacks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use irori_battlenet_api::bgs::BGS_SUBPROTOCOL;
use irori_battlenet_api::bgs::mock::{MockBgsBehavior, MockBgsServer};
use irori_battlenet_api::game_token::SERVICES_SIGN_IN_URL;
use irori_core::{
    Event, EventBus, HostPlatform, InstallPlatform, LaunchEnvironment, LoginApproval, LoginFlow,
    Runner, SessionExpired, Store as _, WineKind, WineLaunch,
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext, SettingsFn};
use parking_lot::RwLock;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::autologin::{GAMELOGIN_HELPER, launch_dir};
use crate::credentials;
use crate::records::InstalledRecord;
use crate::{BattleNetStore, Endpoints, Layout};

const SAMPLE_ST: &str = "US-0123456789abcdef0123456789abcdef-123456";
const SAMPLE_GAME_TOKEN: &str = "US-fedcba9876543210fedcba9876543210-99";

struct DynamicSettings {
    inner: Arc<RwLock<AppSettings>>,
}

impl DynamicSettings {
    fn new(enabled: bool, services: bool, region: &str) -> Self {
        let app = AppSettings {
            battlenet: enabled,
            battlenet_services: services,
            battlenet_region: region.to_string(),
            ..AppSettings::default()
        };
        Self {
            inner: Arc::new(RwLock::new(app)),
        }
    }

    fn as_fn(&self) -> SettingsFn {
        let inner = Arc::clone(&self.inner);
        Arc::new(move || Arc::new(inner.read().clone()))
    }

    fn set_services(&self, enabled: bool) {
        self.inner.write().battlenet_services = enabled;
    }
}

struct MiniAccountServer {
    base_url: String,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MiniAccountServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MiniAccountServer {
    async fn start() -> Self {
        let mut routes: HashMap<String, String> = HashMap::new();
        routes.insert(
            "/api/".into(),
            r#"{"authenticated":true,"accountId":42}"#.into(),
        );
        routes.insert(
            "/api/overview".into(),
            r#"{"accountId":42,"battleTag":"Thrall#1234","region":"US"}"#.into(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let routes = Arc::new(routes);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (status, body) = match routes.get(path) {
                        Some(b) => ("200 OK", b.as_str()),
                        None => ("404 Not Found", "not found"),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        Self {
            base_url: format!("http://{addr}"),
            handle,
        }
    }
}

fn cookie_payload() -> String {
    serde_json::json!({
        "cookies": [
            {
                "name": "SESSION",
                "value": "web-session-cookie-xyz",
                "domain": "account.battle.net",
                "path": "/",
                "secure": true,
                "http_only": true
            }
        ]
    })
    .to_string()
}

fn services_payload(st_token: &str, with_cookie: bool) -> String {
    let cookies = if with_cookie {
        serde_json::json!([
            {
                "name": "BA-tassadar",
                "value": "extra-cookie-abc",
                "domain": ".battle.net",
                "path": "/",
                "secure": true,
                "http_only": true
            }
        ])
    } else {
        serde_json::json!([])
    };
    serde_json::json!({
        "st_token": st_token,
        "cookies": cookies
    })
    .to_string()
}

fn temp_layout(dir: &tempfile::TempDir) -> Layout {
    Layout::new(dir.path().join("config"), dir.path().join("cache"))
}

fn write_fake_game(dir: &Path, exe_name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("mkdir game");
    let exe = dir.join(exe_name);
    std::fs::write(&exe, b"MZ-game").expect("write game exe");
    exe
}

fn write_fake_helper(dir: &Path) -> PathBuf {
    let helper = dir.join(GAMELOGIN_HELPER);
    std::fs::write(&helper, b"MZ-gamelogin-helper").expect("write helper");
    helper
}

fn make_launch_request(
    log_dir: &Path,
    wine: Option<WineLaunch>,
    launcher_args: &str,
) -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings {
            launcher_args: launcher_args.to_string(),
            ..Default::default()
        },
        environment: LaunchEnvironment {
            wine,
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: log_dir.join("launch.log"),
    }
}

fn linux_proton(dir: &Path) -> WineLaunch {
    WineLaunch {
        bin: PathBuf::from("/usr/bin/umu-run"),
        build_bin: PathBuf::from("/opt/GE-Proton/proton"),
        kind: WineKind::Proton,
        prefix: dir.join("proton-pfx"),
        uses_umu: true,
        proton_verb: "waitforexitandrun",
    }
}

#[tokio::test]
async fn st_token_storage_cookie_merge_logout_and_services_toggle_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let account_srv = MiniAccountServer::start().await;
    let bus = EventBus::new();
    let settings = DynamicSettings::new(true, false, "us");
    let layout = temp_layout(&dir);

    let store = BattleNetStore::with_endpoints(
        bus.clone(),
        settings.as_fn(),
        layout.clone(),
        Endpoints {
            account_base: Some(account_srv.base_url.clone()),
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    store.init().await.expect("init");

    // Services-only payload is rejected while iroriBattlenetServices is off.
    assert!(
        store
            .login(&services_payload(SAMPLE_ST, false))
            .await
            .is_err()
    );

    // 1. User signs in via web cookies while services is off.
    let user = store.login(&cookie_payload()).await.expect("web login");
    assert_eq!(user.display_name, "Thrall#1234");
    let saved = credentials::load_auth(&layout.auth_file()).expect("saved auth");
    assert_eq!(saved.cookies.len(), 1);
    assert!(saved.st_token.is_none());

    // 2. User enables iroriBattlenetServices and authorizes auto-login.
    settings.set_services(true);
    match store.login_flow() {
        LoginFlow::Browser { url, .. } => assert_eq!(url, SERVICES_SIGN_IN_URL),
        other => panic!("expected Browser flow, got {other:?}"),
    }
    let updated_user = store
        .login(&services_payload(SAMPLE_ST, true))
        .await
        .expect("services login");
    assert_eq!(updated_user.display_name, "Thrall#1234");
    assert!(store.has_st_token());

    // Existing SESSION cookie was preserved AND new BA-tassadar cookie + st_token saved.
    let saved_with_st = credentials::load_auth(&layout.auth_file()).expect("saved with st");
    assert_eq!(saved_with_st.st_token.as_deref(), Some(SAMPLE_ST));
    assert_eq!(saved_with_st.cookies.len(), 2);
    assert!(
        saved_with_st
            .cookies
            .iter()
            .any(|c| c.name == "SESSION" && c.value == "web-session-cookie-xyz")
    );
    assert!(
        saved_with_st
            .cookies
            .iter()
            .any(|c| c.name == "BA-tassadar" && c.value == "extra-cookie-abc")
    );
    assert!(!format!("{saved_with_st:?}").contains(SAMPLE_ST));

    // 3. Turning iroriBattlenetServices off clears st_token immediately via Event::SettingsChanged,
    //    while keeping existing web cookies intact.
    let mut events = bus.subscribe();
    settings.set_services(false);
    bus.emit(Event::SettingsChanged);
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match events.recv().await {
                Ok(Event::AccountChanged(Runner::BattleNet)) => break,
                Ok(_) => {}
                Err(e) => panic!("event bus error: {e}"),
            }
        }
    })
    .await
    .expect("AccountChanged after clearing st_token");

    assert!(!store.has_st_token());
    let after_toggle_off = credentials::load_auth(&layout.auth_file()).expect("cookies kept");
    assert!(after_toggle_off.st_token.is_none());
    assert_eq!(after_toggle_off.cookies.len(), 2);

    // 4. Re-authorize st_token, then verify logout() clears everything immediately.
    settings.set_services(true);
    store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("re-authorize");
    assert!(store.has_st_token());
    store.logout().await.expect("logout");
    assert!(!store.has_st_token());
    assert!(store.user().is_none());
    assert!(!layout.auth_file().exists());

    // 5. Services-only login (empty cookies): init() with services=false strips auth completely.
    store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("services-only login");
    assert!(store.has_st_token());
    assert!(layout.auth_file().is_file());

    let off_settings = DynamicSettings::new(true, false, "us");
    let reopened_off = BattleNetStore::with_endpoints(
        EventBus::new(),
        off_settings.as_fn(),
        layout.clone(),
        Endpoints {
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            ..Default::default()
        },
    );
    reopened_off.init().await.expect("init with services off");
    assert!(!reopened_off.has_st_token());
    assert!(reopened_off.user().is_none());
    assert!(!layout.auth_file().exists());
}

#[tokio::test]
async fn end_to_end_mock_bgs_hearthstone_linux_diablo4_windows_and_wow_macos_bottle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("data");
    let helper_src = write_fake_helper(dir.path());

    // --- 1. Hearthstone (hsb) on Linux Proton/umu via MockBgsServer (v1) ---
    let hs_dir = dir.path().join("Hearthstone");
    let hs_exe = write_fake_game(&hs_dir, "Hearthstone.exe");
    let mock_hs = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 777,
        game_token: SAMPLE_GAME_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs");

    let settings = DynamicSettings::new(true, true, "us");
    let hs_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock_hs.ws_url().to_owned()),
            gamelogin_helper_override: Some(helper_src.clone()),
            data_dir_override: Some(data_dir.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    hs_store.init().await.expect("init");
    hs_store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("services login");
    hs_store
        .update_installed(|m| {
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: hs_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    locale: "enUS".into(),
                    executable: "Hearthstone.exe".into(),
                    launch_arguments: vec!["-win".into()],
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed hsb");

    // With services on + st_token present, delegates_launch is false (uses gamelogin helper).
    assert!(
        !hs_store
            .delegates_launch("hsb", &GameSettings::default(), false)
            .await
    );

    let plan = hs_store
        .launch(
            "hsb",
            &make_launch_request(dir.path(), Some(linux_proton(dir.path())), "--windowed"),
            OpContext::detached(),
        )
        .await
        .expect("launch hearthstone with autologin");
    let observed = mock_hs.finish().await;
    assert_eq!(observed.subprotocol.as_deref(), Some(BGS_SUBPROTOCOL));
    assert_eq!(observed.verified_st_token.as_deref(), Some(SAMPLE_ST));
    assert_eq!(
        observed.requested_v1_program,
        Some(u32::from_be_bytes(*b"WTCG"))
    );

    let staged_helper = launch_dir(&data_dir).join(GAMELOGIN_HELPER);
    let login_json_path = launch_dir(&data_dir).join("login-hsb.json");
    assert!(staged_helper.is_file());
    assert!(login_json_path.is_file());

    assert_eq!(plan.command.program, PathBuf::from("/usr/bin/umu-run"));
    assert!(plan.track_wineserver);
    assert!(plan.command.env.contains_key("STEAM_COMPAT_DATA_PATH"));
    let cmd_args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(cmd_args.len(), 2);
    assert_eq!(cmd_args[0], staged_helper.to_string_lossy());
    assert!(
        cmd_args[1].starts_with("Z:\\") && cmd_args[1].ends_with("\\login-hsb.json"),
        "expected Wine Z: path to login-hsb.json, got {}",
        cmd_args[1]
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&login_json_path)
            .expect("meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "login-hsb.json must have 0600 permissions");
    }

    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&login_json_path).expect("read login json"))
            .expect("parse login json");
    assert_eq!(json["key"], "WTCG");
    assert_eq!(json["values"]["REGION"], "US");
    assert_eq!(json["values"]["GAME_ACCOUNT"], "");
    assert_eq!(json["values"]["LOCALE"], "enUS");
    assert_eq!(json["values"]["LOCALE_AUDIO"], "enUS");
    assert_eq!(json["values"]["LAUNCH_64BIT"], "false");
    assert_eq!(json["values"]["CONNECTION_STRING"], "");
    assert_eq!(json["secrets"]["WEB_TOKEN"], SAMPLE_GAME_TOKEN);
    assert_eq!(
        json["shared"]["BNA"]["CONNECTION_STRING_US"],
        "us.actual.battle.net"
    );
    assert_eq!(
        json["shared"]["BNA"]["CONNECTION_STRING_EU"],
        "eu.actual.battle.net"
    );
    assert_eq!(
        json["shared"]["BNA"]["CONNECTION_STRING_KR"],
        "kr.actual.battle.net"
    );
    let expected_exe = crate::autologin::format_windows_path(&hs_exe, true);
    assert!(
        expected_exe.starts_with("Z:\\") && expected_exe.ends_with("\\Hearthstone.exe"),
        "expected Wine Z: path to Hearthstone.exe, got {expected_exe}"
    );
    assert_eq!(json["exe"], expected_exe);
    assert_eq!(
        json["args"],
        serde_json::json!(["-win", "-uid", "hs_beta", "--windowed"])
    );

    // --- 2. Diablo IV (fenris) on native Windows (v2 fallback + REGION=GLOBAL) ---
    let d4_dir = dir.path().join("Diablo IV");
    let d4_exe = write_fake_game(&d4_dir, "Diablo IV.exe");
    let mock_d4 = MockBgsServer::start(MockBgsBehavior::IssueV2Fallback {
        account_id: 777,
        game_token: SAMPLE_GAME_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs d4");

    let d4_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        Layout::new(dir.path().join("cfg-d4"), dir.path().join("cache-d4")),
        Endpoints {
            bgs_ws_url: Some(mock_d4.ws_url().to_owned()),
            gamelogin_helper_override: Some(helper_src.clone()),
            data_dir_override: Some(data_dir.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    );
    d4_store.init().await.expect("init d4");
    d4_store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("login d4");
    d4_store
        .update_installed(|m| {
            m.insert(
                "fenris".into(),
                InstalledRecord {
                    product_code: "fenris".into(),
                    uid: "fenris".into(),
                    title: "Diablo IV".into(),
                    install_path: d4_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    locale: "enUS".into(),
                    executable: "Diablo IV.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed fenris");

    let d4_plan = d4_store
        .launch(
            "fenris",
            &make_launch_request(dir.path(), None, ""),
            OpContext::detached(),
        )
        .await
        .expect("launch d4 native windows");
    let d4_obs = mock_d4.finish().await;
    assert_eq!(
        d4_obs.requested_v2_program,
        Some(u32::from_be_bytes(*b"\0Fen"))
    );
    assert_eq!(d4_plan.command.program, staged_helper);
    assert!(!d4_plan.track_wineserver);
    let d4_json_path = launch_dir(&data_dir).join("login-fenris.json");
    assert_eq!(
        d4_plan.command.args[0].to_string_lossy(),
        d4_json_path.to_string_lossy()
    );
    let d4_json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&d4_json_path).expect("read d4 json"))
            .expect("parse d4 json");
    assert_eq!(d4_json["key"], "Fen");
    assert_eq!(d4_json["values"]["REGION"], "GLOBAL");
    assert_eq!(d4_json["exe"], d4_exe.to_string_lossy().as_ref());
    assert_eq!(d4_json["args"], serde_json::json!(["-uid", "fenris"]));

    // --- 3. World of Warcraft (wow) Windows bottle on macOS ---
    let wow_dir = dir.path().join("World of Warcraft");
    write_fake_game(&wow_dir, "Wow.exe");
    let mock_wow = MockBgsServer::start(MockBgsBehavior::IssueV1 {
        account_id: 777,
        game_token: SAMPLE_GAME_TOKEN.to_owned(),
    })
    .await
    .expect("start mock bgs wow");

    let wow_store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        Layout::new(dir.path().join("cfg-wow"), dir.path().join("cache-wow")),
        Endpoints {
            bgs_ws_url: Some(mock_wow.ws_url().to_owned()),
            gamelogin_helper_override: Some(helper_src),
            data_dir_override: Some(data_dir.clone()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Mac),
            ..Default::default()
        },
    );
    wow_store.init().await.expect("init wow");
    wow_store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("login wow");
    wow_store
        .update_installed(|m| {
            m.insert(
                "wow".into(),
                InstalledRecord {
                    product_code: "wow".into(),
                    uid: "wow".into(),
                    title: "World of Warcraft".into(),
                    install_path: wow_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    locale: "deDE".into(),
                    executable: "Wow.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed wow");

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
    let wow_plan = wow_store
        .launch(
            "wow",
            &make_launch_request(dir.path(), Some(mac_wine), ""),
            OpContext::detached(),
        )
        .await
        .expect("launch wow macos bottle");
    let _ = mock_wow.finish().await;
    assert!(wow_plan.track_wineserver);
    assert!(wow_plan.command.env.contains_key("WINEPREFIX"));
    let wow_json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(launch_dir(&data_dir).join("login-wow.json")).expect("read wow json"),
    )
    .expect("parse wow json");
    assert_eq!(wow_json["key"], "WoW");
    assert_eq!(wow_json["values"]["LOCALE"], "deDE");
    assert_eq!(
        wow_json["args"],
        serde_json::json!(["-launcherlogin", "-uid", "wow"])
    );
}

#[tokio::test]
async fn bgs_refused_clears_st_token_and_returns_session_expired() {
    let dir = tempfile::tempdir().expect("tempdir");
    let account_srv = MiniAccountServer::start().await;
    let helper_src = write_fake_helper(dir.path());
    let hs_dir = dir.path().join("Hearthstone");
    write_fake_game(&hs_dir, "Hearthstone.exe");

    let mock = MockBgsServer::start(MockBgsBehavior::RefuseTokenNotFound)
        .await
        .expect("start mock refused");

    let layout = temp_layout(&dir);
    let settings = DynamicSettings::new(true, true, "us");
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        layout.clone(),
        Endpoints {
            account_base: Some(account_srv.base_url.clone()),
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            gamelogin_helper_override: Some(helper_src),
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store.login(&cookie_payload()).await.expect("web login");
    store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("services login");
    assert!(store.has_st_token());

    store
        .update_installed(|m| {
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: hs_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "Hearthstone.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed hsb");

    let err = store
        .launch(
            "hsb",
            &make_launch_request(dir.path(), Some(linux_proton(dir.path())), ""),
            OpContext::detached(),
        )
        .await
        .expect_err("refused st_token must fail");
    let _ = mock.finish().await;

    let se = SessionExpired::of(&err).expect("SessionExpired in error chain");
    assert_eq!(se.runner, Runner::BattleNet);
    assert!(!store.has_st_token());
    let saved = credentials::load_auth(&layout.auth_file()).expect("web cookies preserved");
    assert!(saved.st_token.is_none());
    assert!(!saved.cookies.is_empty());
}

#[tokio::test]
async fn bgs_checkpoint_returns_login_approval() {
    let dir = tempfile::tempdir().expect("tempdir");
    let helper_src = write_fake_helper(dir.path());
    let hs_dir = dir.path().join("Hearthstone");
    write_fake_game(&hs_dir, "Hearthstone.exe");
    let challenge_url = "https://us.account.battle.net/login/challenge/verify-999";

    let mock = MockBgsServer::start(MockBgsBehavior::Checkpoint(challenge_url.to_owned()))
        .await
        .expect("start mock checkpoint");

    let settings = DynamicSettings::new(true, true, "us");
    let store = BattleNetStore::with_endpoints(
        EventBus::new(),
        settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            bgs_ws_url: Some(mock.ws_url().to_owned()),
            gamelogin_helper_override: Some(helper_src),
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store.init().await.expect("init");
    store
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("services login");
    store
        .update_installed(|m| {
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: hs_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "Hearthstone.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed hsb");

    let err = store
        .launch(
            "hsb",
            &make_launch_request(dir.path(), Some(linux_proton(dir.path())), ""),
            OpContext::detached(),
        )
        .await
        .expect_err("checkpoint must return LoginApproval");
    let _ = mock.finish().await;

    let approval = LoginApproval::of(&err).expect("LoginApproval in error chain");
    assert_eq!(approval.url, challenge_url);
    assert!(!format!("{approval:?}").contains("verify-999"));
}

#[tokio::test]
async fn services_off_mandatory_autologin_returns_clear_error_and_keeps_macos_native_working() {
    let dir = tempfile::tempdir().expect("tempdir");
    let hs_dir = dir.path().join("Hearthstone");
    write_fake_game(&hs_dir, "Hearthstone.exe");

    // 1. Services OFF + no official client -> clear actionable error (no silent black screen).
    let off_settings = DynamicSettings::new(true, false, "us");
    let store_off = BattleNetStore::with_endpoints(
        EventBus::new(),
        off_settings.as_fn(),
        temp_layout(&dir),
        Endpoints {
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Linux),
            ..Default::default()
        },
    );
    store_off.init().await.expect("init");
    store_off
        .update_installed(|m| {
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: hs_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    executable: "Hearthstone.exe".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed hsb");

    let err_off = store_off
        .launch(
            "hsb",
            &make_launch_request(dir.path(), Some(linux_proton(dir.path())), ""),
            OpContext::detached(),
        )
        .await
        .expect_err("Hearthstone without services or official client must fail clearly");
    let msg_off = err_off.to_string();
    assert!(msg_off.contains("Hearthstone"), "{msg_off}");
    assert!(msg_off.contains("Authorize auto-login"), "{msg_off}");
    assert!(msg_off.contains("Stores -> Battle.net"), "{msg_off}");

    // 2. Services ON without st_token + no official client -> clear error asking to authorize.
    off_settings.set_services(true);
    let err_no_token = store_off
        .launch(
            "hsb",
            &make_launch_request(dir.path(), Some(linux_proton(dir.path())), ""),
            OpContext::detached(),
        )
        .await
        .expect_err("Hearthstone without st_token must fail clearly");
    assert!(
        err_no_token.to_string().contains("Authorize auto-login")
            && err_no_token.to_string().contains("Stores -> Battle.net"),
        "{err_no_token}"
    );

    // 3. macOS native .app builds:
    //    - In-game login (wow) launches directly even with services=true + st_token;
    //    - Mandatory auto-login (hsb) delegates to Battle.net.app or returns clear error.
    let mac_dir = dir.path().join("mac-games");
    let make_bundle = |name: &str, bin_name: &str| -> PathBuf {
        let bundle = mac_dir.join(format!("{name}.app"));
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).expect("mkdir bundle");
        std::fs::write(
            bundle.join("Contents/Info.plist"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                 <plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>{bin_name}</string></dict></plist>"
            ),
        )
        .expect("write plist");
        let bin = bundle.join("Contents/MacOS").join(bin_name);
        std::fs::write(&bin, b"\xcf\xfa\xed\xfe").expect("write mac bin");
        bin
    };
    let wow_mac_bin = make_bundle("WorldOfWarcraft", "WowMac");
    let _hs_mac_bin = make_bundle("Hearthstone", "HearthstoneMac");
    let bnet_mac_bin = make_bundle("Battle.net", "Battle.net");

    let mac_settings = DynamicSettings::new(true, true, "us");
    let mac_store_no_client = BattleNetStore::with_endpoints(
        EventBus::new(),
        mac_settings.as_fn(),
        Layout::new(dir.path().join("cfg-mac1"), dir.path().join("cache-mac1")),
        Endpoints {
            data_dir_override: Some(dir.path().join("data")),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Mac),
            ..Default::default()
        },
    );
    mac_store_no_client.init().await.expect("init mac");
    mac_store_no_client
        .login(&services_payload(SAMPLE_ST, false))
        .await
        .expect("login mac");
    mac_store_no_client
        .update_installed(|m| {
            m.insert(
                "wow".into(),
                InstalledRecord {
                    product_code: "wow".into(),
                    uid: "wow".into(),
                    title: "World of Warcraft".into(),
                    install_path: mac_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Mac,
                    executable: "WorldOfWarcraft.app".into(),
                    ..Default::default()
                },
            );
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: mac_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Mac,
                    executable: "Hearthstone.app".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed mac games");

    // In-game login native macOS .app launches directly.
    let wow_mac_plan = mac_store_no_client
        .launch(
            "wow",
            &make_launch_request(dir.path(), None, ""),
            OpContext::detached(),
        )
        .await
        .expect("mac native wow direct launch");
    assert_eq!(wow_mac_plan.command.program, wow_mac_bin);
    assert!(!wow_mac_plan.track_wineserver);

    // Mandatory auto-login native macOS .app without Battle.net.app returns clear error.
    let hs_mac_err = mac_store_no_client
        .launch(
            "hsb",
            &make_launch_request(dir.path(), None, ""),
            OpContext::detached(),
        )
        .await
        .expect_err("mac native hsb without Battle.net.app must fail clearly");
    assert!(
        hs_mac_err
            .to_string()
            .contains("/Applications/Battle.net.app"),
        "{hs_mac_err}"
    );

    // Mandatory auto-login native macOS .app WITH Battle.net.app delegates cleanly.
    let mac_store_with_client = BattleNetStore::with_endpoints(
        EventBus::new(),
        mac_settings.as_fn(),
        Layout::new(dir.path().join("cfg-mac2"), dir.path().join("cache-mac2")),
        Endpoints {
            data_dir_override: Some(dir.path().join("data")),
            official_client_override: Some(mac_dir.join("Battle.net.app")),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Mac),
            ..Default::default()
        },
    );
    mac_store_with_client.init().await.expect("init mac2");
    mac_store_with_client
        .update_installed(|m| {
            m.insert(
                "hsb".into(),
                InstalledRecord {
                    product_code: "hsb".into(),
                    uid: "hs_beta".into(),
                    title: "Hearthstone".into(),
                    install_path: mac_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Mac,
                    executable: "Hearthstone.app".into(),
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed mac hsb");

    let hs_mac_plan = mac_store_with_client
        .launch(
            "hsb",
            &make_launch_request(dir.path(), None, ""),
            OpContext::detached(),
        )
        .await
        .expect("mac native hsb delegated launch");
    assert_eq!(hs_mac_plan.command.program, bnet_mac_bin);
    assert_eq!(
        hs_mac_plan.command.args[0].to_string_lossy(),
        "--exec=launch WTCG"
    );
}
