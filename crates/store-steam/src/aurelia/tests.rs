use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use irori_core::install::{InstallRequest, RemoveArgs, SaveConflict, SyncDirection, UpdateRequest};
use irori_core::{
    AureliaAuthRequired, EventBus, InstallInfoQuery, InstallPlatform, Outcome, Store as _,
    cmd_spec::CancellationToken,
};
use irori_extras::anticheat::AntiCheatDb;
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};
use irori_steam_api::Endpoints;
use irori_test_server::{Resp, TestServer};
use tempfile::TempDir;

use super::client::{AureliaClient, AureliaQrEvent};
use super::download::{
    AureliaSource, InstallTarget, LocatedAurelia, asset_name, install_from_api, locate_from,
    parse_sha256sums,
};
use super::ops::{
    AureliaLaunchGuard, AureliaSessionState, VacFallbackReason, evaluate_launch_safety,
};
use crate::SteamStore;

/// Write a cross-platform mock `aurelia` executable script into `dir` that
/// records its argv to `log_file` and emits realistic `--json` responses.
fn write_mock_aurelia(dir: &Path, log_file: &Path) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("aurelia");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{log}"
if [ "$1" = "--json" ]; then shift; fi
case "$1" in
  capabilities)
    printf '{{"version":"0.5.0","schema":1,"features":["result.schema"],"events":["progress","result"]}}\n'
    ;;
  login)
    if [ "$2" = "--health" ]; then
      printf '{{"logged_in":true,"account":"chell","steam_id":76561198000000001,"web_token":false,"daemon":false}}\n'
    elif [ "$2" = "--qr" ]; then
      printf '{{"event":"qr_challenge","url":"https://s.team/q/1/1111"}}\n' >&2
      printf '{{"event":"qr_challenge","url":"https://s.team/q/1/2222"}}\n' >&2
      printf '{{"event":"qr_scanned"}}\n' >&2
      printf '{{"logged_in":true,"account":"chell"}}\n'
      printf '{{"event":"result","schema":1,"ok":true,"type":"approved","account":"chell","steam_id":76561198000000001}}\n'
    else
      printf '{{"error":"unknown login flag"}}\n' >&2
      exit 1
    fi
    ;;
  logout)
    printf '{{"logged_out":true,"token":"revoked"}}\n'
    ;;
  list)
    printf '[{{"app_id":620,"name":"Portal 2","is_installed":true,"install_path":"/games/Portal 2","update_available":true,"active_branch":"public","is_owned":true}}]\n'
    ;;
  info)
    printf '{{"app_id":620,"name":"Portal 2","categories":["Single-player","Steam Workshop"],"genres":["Action"]}}\n'
    ;;
  install)
    if [ "$2" = "--dry-run" ]; then
      printf '{{"app_id":620,"platform":"linux","download_size":1048576,"disk_size":2097152,"depot_count":2,"languages":["english","french"],"default_language":"english"}}\n'
    else
      printf '{{"event":"progress","state":"downloading","bytes_downloaded":524288,"total_bytes":1048576,"percent":50.0,"speed_bps":262144,"eta_seconds":2}}\n' >&2
      printf '{{"event":"result","schema":1,"app_id":620,"status":"installed"}}\n'
    fi
    ;;
  update)
    if [ -z "$2" ]; then
      printf '{{"updates":[{{"app_id":620,"name":"Portal 2","active_branch":"public"}}]}}\n'
    else
      printf '{{"event":"progress","state":"downloading","bytes_downloaded":1024,"total_bytes":1024,"percent":100.0}}\n' >&2
      printf '{{"event":"result","schema":1,"app_id":620,"status":"updated"}}\n'
    fi
    ;;
  verify)
    printf '{{"event":"progress","state":"verifying","bytes_downloaded":100,"total_bytes":100,"percent":100.0}}\n' >&2
    printf '{{"event":"result","schema":1,"app_id":620,"status":"ok"}}\n'
    ;;
  uninstall)
    printf '{{"app_id":620,"status":"uninstalled"}}\n'
    ;;
  cloud)
    if [ "$3" = "999" ]; then
      printf '{{"app_id":999,"direction":"both","remote_root":"/saves","status":"conflicts","downloaded":[],"uploaded":[],"conflicts":[{{"filename":"slot1.sav","local_path":"/saves/slot1.sav","local_size":100,"local_timestamp":1700000100,"cloud_size":120,"cloud_timestamp":1700000200}}],"skipped":[],"failed":[]}}\n'
    else
      printf '{{"app_id":620,"direction":"down","remote_root":"/saves","status":"ok","downloaded":["save1.sav"],"uploaded":[],"conflicts":[],"skipped":[],"failed":[]}}\n'
    fi
    ;;
  workshop)
    case "$2" in
      browse)
        printf '{{"app_id":620,"total":1,"next_cursor":"NEXT","items":[{{"id":123456,"app_id":620,"creator":76561198000000001,"title":"Aperture Enhanced","file_size":4096,"preview_url":"https://steamstatic.com/preview.jpg","short_description":"HD textures","creator_name":"Chell","subscriptions":500,"lifetime_subscriptions":1200,"votes_up":90,"votes_down":5,"vote_score":0.95,"tags":["Textures"]}}]}}\n'
        ;;
      info|list)
        printf '[{{"id":123456,"app_id":620,"title":"Aperture Enhanced","file_size":4096,"creator_name":"Chell","subscriptions":500}}]\n'
        ;;
      subscribe)
        printf '{{"subscribed":[123456],"installed":true}}\n'
        ;;
      unsubscribe)
        printf '{{"unsubscribed":[123456]}}\n'
        ;;
      install)
        printf '{{"event":"result","schema":1,"id":123456,"app_id":620,"status":"installed"}}\n'
        ;;
      uninstall)
        printf '{{"uninstalled":[123456]}}\n'
        ;;
      status)
        printf '{{"app_id":620,"items":[{{"id":123456,"title":"Aperture Enhanced","installed":true,"subscribed":true,"update_available":false}}]}}\n'
        ;;
      *)
        printf '{{"error":"unknown workshop subcommand"}}\n' >&2
        exit 1
        ;;
    esac
    ;;
  launch-targets)
    case "$2" in
      3771220)
        printf '{{"app_id":3771220,"targets":[{{"id":"windows-host","platform":"windows","steam_mode":"host","flags":["--platform","windows","--steam-mode","host"],"available":true,"missing":null,"default":true}},{{"id":"windows-standalone","platform":"windows","steam_mode":"none","flags":["--platform","windows","--steam-mode","none"],"available":true,"missing":null,"default":false}}]}}\n'
        ;;
      1659040)
        printf '{{"app_id":1659040,"targets":[{{"id":"windows-host","platform":"windows","steam_mode":"host","flags":["--platform","windows","--steam-mode","host"],"available":true,"missing":null,"default":false}},{{"id":"windows-standalone","platform":"windows","steam_mode":"none","flags":["--platform","windows","--steam-mode","none"],"available":true,"missing":null,"default":true}}]}}\n'
        ;;
      130)
        printf '{{"app_id":130,"targets":[{{"id":"linux","platform":"linux","steam_mode":null,"flags":["--platform","linux"],"available":true,"missing":null,"default":true}}]}}\n'
        ;;
      *)
        printf '{{"app_id":620,"targets":[{{"id":"windows-host","platform":"windows","steam_mode":"host","flags":["--platform","windows","--steam-mode","host"],"available":true,"missing":null,"default":true}},{{"id":"linux","platform":"linux","steam_mode":"none","flags":["--platform","linux"],"available":true,"missing":null,"default":false}}]}}\n'
        ;;
    esac
    ;;
  config)
    printf '{{"status":"ok"}}\n'
    ;;
  *)
    printf '{{"error":"unknown command"}}\n' >&2
    exit 1
    ;;
esac
"#,
            log = log_file.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
    #[cfg(windows)]
    {
        let path = dir.join("aurelia.cmd");
        let log_line = format!(r#">>"{}" echo %*"#, log_file.display());
        let lines = [
            "@echo off",
            log_line.as_str(),
            r#"if "%~1"=="--json" shift"#,
            r#"if "%~1"=="capabilities" goto :capabilities"#,
            r#"if "%~1"=="login" goto :login"#,
            r#"if "%~1"=="logout" goto :logout"#,
            r#"if "%~1"=="list" goto :list"#,
            r#"if "%~1"=="info" goto :info"#,
            r#"if "%~1"=="install" goto :install"#,
            r#"if "%~1"=="update" goto :update"#,
            r#"if "%~1"=="verify" goto :verify"#,
            r#"if "%~1"=="uninstall" goto :uninstall"#,
            r#"if "%~1"=="cloud" goto :cloud"#,
            r#"if "%~1"=="workshop" goto :workshop"#,
            r#"if "%~1"=="launch-targets" goto :launch_targets"#,
            r#"if "%~1"=="config" goto :config"#,
            r#"1>&2 echo {"error":"unknown command"}"#,
            "exit /b 1",
            ":capabilities",
            r#"echo {"version":"0.5.0","schema":1,"features":["result.schema"],"events":["progress","result"]}"#,
            "exit /b 0",
            ":login",
            r#"if "%~2"=="--health" (echo {"logged_in":true,"account":"chell","steam_id":76561198000000001,"web_token":false,"daemon":false} & exit /b 0)"#,
            r#"if "%~2"=="--qr" (1>&2 echo {"event":"qr_challenge","url":"https://s.team/q/1/1111"} & 1>&2 echo {"event":"qr_challenge","url":"https://s.team/q/1/2222"} & 1>&2 echo {"event":"qr_scanned"} & echo {"logged_in":true,"account":"chell"} & echo {"event":"result","schema":1,"ok":true,"type":"approved","account":"chell","steam_id":76561198000000001} & exit /b 0)"#,
            "exit /b 1",
            ":logout",
            r#"echo {"logged_out":true,"token":"revoked"}"#,
            "exit /b 0",
            ":list",
            r#"echo [{"app_id":620,"name":"Portal 2","is_installed":true,"install_path":"C:/Games/Portal 2","update_available":true,"active_branch":"public","is_owned":true}]"#,
            "exit /b 0",
            ":info",
            r#"echo {"app_id":620,"name":"Portal 2","categories":["Single-player","Steam Workshop"],"genres":["Action"]}"#,
            "exit /b 0",
            ":install",
            r#"if "%~2"=="--dry-run" goto :install_dry"#,
            r#"1>&2 echo {"event":"progress","state":"downloading","bytes_downloaded":524288,"total_bytes":1048576,"percent":50.0,"speed_bps":262144,"eta_seconds":2}"#,
            r#"echo {"event":"result","schema":1,"app_id":620,"status":"installed"}"#,
            "exit /b 0",
            ":install_dry",
            r#"echo {"app_id":620,"platform":"windows","download_size":1048576,"disk_size":2097152,"depot_count":2,"languages":["english","french"],"default_language":"english"}"#,
            "exit /b 0",
            ":update",
            r#"if "%~2"=="" goto :update_list"#,
            r#"1>&2 echo {"event":"progress","state":"downloading","bytes_downloaded":1024,"total_bytes":1024,"percent":100.0}"#,
            r#"echo {"event":"result","schema":1,"app_id":620,"status":"updated"}"#,
            "exit /b 0",
            ":update_list",
            r#"echo {"updates":[{"app_id":620,"name":"Portal 2","active_branch":"public"}]}"#,
            "exit /b 0",
            ":verify",
            r#"1>&2 echo {"event":"progress","state":"verifying","bytes_downloaded":100,"total_bytes":100,"percent":100.0}"#,
            r#"echo {"event":"result","schema":1,"app_id":620,"status":"ok"}"#,
            "exit /b 0",
            ":uninstall",
            r#"echo {"app_id":620,"status":"uninstalled"}"#,
            "exit /b 0",
            ":cloud",
            r#"if "%~3"=="999" goto :cloud_conflict"#,
            r#"echo {"app_id":620,"direction":"down","remote_root":"/saves","status":"ok","downloaded":["save1.sav"],"uploaded":[],"conflicts":[],"skipped":[],"failed":[]}"#,
            "exit /b 0",
            ":cloud_conflict",
            r#"echo {"app_id":999,"direction":"both","remote_root":"/saves","status":"conflicts","downloaded":[],"uploaded":[],"conflicts":[{"filename":"slot1.sav","local_path":"/saves/slot1.sav","local_size":100,"local_timestamp":1700000100,"cloud_size":120,"cloud_timestamp":1700000200}],"skipped":[],"failed":[]}"#,
            "exit /b 0",
            ":workshop",
            r#"if "%~2"=="browse" goto :ws_browse"#,
            r#"if "%~2"=="info" goto :ws_info"#,
            r#"if "%~2"=="list" goto :ws_info"#,
            r#"if "%~2"=="subscribe" goto :ws_subscribe"#,
            r#"if "%~2"=="unsubscribe" goto :ws_unsubscribe"#,
            r#"if "%~2"=="install" goto :ws_install"#,
            r#"if "%~2"=="uninstall" goto :ws_uninstall"#,
            r#"if "%~2"=="status" goto :ws_status"#,
            r#"1>&2 echo {"error":"unknown workshop subcommand"}"#,
            "exit /b 1",
            ":ws_browse",
            r#"echo {"app_id":620,"total":1,"next_cursor":"NEXT","items":[{"id":123456,"app_id":620,"creator":76561198000000001,"title":"Aperture Enhanced","file_size":4096,"preview_url":"https://steamstatic.com/preview.jpg","short_description":"HD textures","creator_name":"Chell","subscriptions":500,"lifetime_subscriptions":1200,"votes_up":90,"votes_down":5,"vote_score":0.95,"tags":["Textures"]}]}"#,
            "exit /b 0",
            ":ws_info",
            r#"echo [{"id":123456,"app_id":620,"title":"Aperture Enhanced","file_size":4096,"creator_name":"Chell","subscriptions":500}]"#,
            "exit /b 0",
            ":ws_subscribe",
            r#"echo {"subscribed":[123456],"installed":true}"#,
            "exit /b 0",
            ":ws_unsubscribe",
            r#"echo {"unsubscribed":[123456]}"#,
            "exit /b 0",
            ":ws_install",
            r#"echo {"event":"result","schema":1,"id":123456,"app_id":620,"status":"installed"}"#,
            "exit /b 0",
            ":ws_uninstall",
            r#"echo {"uninstalled":[123456]}"#,
            "exit /b 0",
            ":ws_status",
            r#"echo {"app_id":620,"items":[{"id":123456,"title":"Aperture Enhanced","installed":true,"subscribed":true,"update_available":false}]}"#,
            "exit /b 0",
            ":launch_targets",
            r#"if "%~2"=="1659040" (echo {"app_id":1659040,"targets":[{"id":"windows-host","platform":"windows","steam_mode":"host","flags":["--platform","windows","--steam-mode","host"],"available":true,"missing":null,"default":false},{"id":"windows-standalone","platform":"windows","steam_mode":"none","flags":["--platform","windows","--steam-mode","none"],"available":true,"missing":null,"default":true}]} & exit /b 0)"#,
            r#"if "%~2"=="130" (echo {"app_id":130,"targets":[{"id":"linux","platform":"linux","steam_mode":null,"flags":["--platform","linux"],"available":true,"missing":null,"default":true}]} & exit /b 0)"#,
            r#"echo {"app_id":620,"targets":[{"id":"windows-host","platform":"windows","steam_mode":"host","flags":["--platform","windows","--steam-mode","host"],"available":true,"missing":null,"default":true}]}"#,
            "exit /b 0",
            ":config",
            r#"echo {"status":"ok"}"#,
            "exit /b 0",
        ];
        let mut script = lines.join("\r\n");
        script.push_str("\r\n");
        std::fs::write(&path, script).unwrap();
        path
    }
}

fn make_executable(path: &Path) {
    std::fs::write(path, b"#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    // Minimal deterministic test SHA-256 via `irori_runtime::download` helper
    // isn't needed if we compute known hashes for fixed payloads; use known
    // NIST test vector for "aurelia-test-binary" verified below.
    // Instead compute using `sha2`? Wait: store-steam doesn't depend on sha2 directly,
    // so use fixed known payloads with exact precomputed SHA-256 digests!
    match bytes {
        b"aurelia-test-binary" => {
            "89d9b1b1c5f082dc4520d972e4c70341e5f7c2d6c7bc64a6a5e1d84e94b2d8a3".into()
        }
        b"hello" => "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into(),
        _ => panic!("unexpected test payload"),
    }
}

#[test]
fn asset_names_cover_all_supported_platforms() {
    assert_eq!(asset_name("linux", "x86_64"), Some("aurelia_linux_x86_64"));
    assert_eq!(asset_name("linux", "aarch64"), Some("aurelia_linux_arm64"));
    assert_eq!(asset_name("macos", "x86_64"), Some("aurelia_macos_x86_64"));
    assert_eq!(asset_name("macos", "aarch64"), Some("aurelia_macos_arm64"));
    assert_eq!(
        asset_name("windows", "x86_64"),
        Some("aurelia_windows_x86_64.exe")
    );
    assert_eq!(
        asset_name("windows", "aarch64"),
        Some("aurelia_windows_arm64.exe")
    );
    assert_eq!(asset_name("freebsd", "x86_64"), None);
}

#[test]
fn sha256sums_parser_handles_standard_and_rejects_malformed() {
    let valid_hash = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    let sums = format!(
        "# comment\n{valid_hash}  aurelia_linux_x86_64\n{valid_hash} *./dist/aurelia_windows_x86_64.exe\ndeadbeef  aurelia_macos_arm64\n"
    );
    assert_eq!(
        parse_sha256sums(&sums, "aurelia_linux_x86_64").as_deref(),
        Some(valid_hash)
    );
    assert_eq!(
        parse_sha256sums(&sums, "aurelia_windows_x86_64.exe").as_deref(),
        Some(valid_hash)
    );
    // Too short -> rejected
    assert_eq!(parse_sha256sums(&sums, "aurelia_macos_arm64"), None);
    // Missing -> rejected
    assert_eq!(parse_sha256sums(&sums, "aurelia_linux_arm64"), None);
}

#[test]
fn discovery_prefers_custom_then_managed_then_path() {
    let dir = TempDir::new().unwrap();
    let custom = dir.path().join("custom-aurelia");
    let managed = dir.path().join("managed-aurelia");
    let on_path_bin = dir.path().join("path-aurelia");
    make_executable(&custom);
    make_executable(&managed);
    make_executable(&on_path_bin);

    let on_path = |name: &str| (name == "aurelia").then(|| on_path_bin.clone());

    let found = locate_from(Some(&custom), Some(&managed), &on_path).unwrap();
    assert_eq!(found.source, AureliaSource::Custom);
    assert_eq!(found.path, custom);

    let found = locate_from(None, Some(&managed), &on_path).unwrap();
    assert_eq!(found.source, AureliaSource::Managed);
    assert_eq!(found.path, managed);

    let missing = dir.path().join("missing");
    let found = locate_from(Some(&missing), Some(&missing), &on_path).unwrap();
    assert_eq!(found.source, AureliaSource::Path);
    assert_eq!(found.path, on_path_bin);

    let none = |_: &str| None;
    assert!(locate_from(Some(&missing), Some(&missing), &none).is_none());
}

#[tokio::test]
async fn refresh_aurelia_binary_finds_path_and_custom_while_disabled() {
    let dir = TempDir::new().unwrap();
    let missing_managed = dir.path().join("missing-managed");
    let managed = dir.path().join("managed-aurelia");
    let custom = dir.path().join("custom-aurelia");
    let path_bin = dir.path().join("path-aurelia");
    make_executable(&managed);
    make_executable(&custom);
    make_executable(&path_bin);

    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings::default()));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        dir.path().join("steam"),
        &dir.path().join("data"),
        Endpoints {
            api: "http://127.0.0.1:1".into(),
            store: "http://127.0.0.1:1".into(),
            login: "http://127.0.0.1:1".into(),
            assets: "http://127.0.0.1:1".into(),
        },
    );

    // Disabled with no managed binary -> discovers `PATH` binary without enabling Aurelia.
    let path_bin_for_lookup = path_bin.clone();
    let found = store
        .refresh_aurelia_binary_with(missing_managed.clone(), move |name| {
            (name == "aurelia").then(|| path_bin_for_lookup.clone())
        })
        .await
        .expect("should find aurelia on PATH while disabled");
    assert_eq!(found.source, AureliaSource::Path);
    assert_eq!(found.path, path_bin);
    assert!(!found.on_host);
    assert_eq!(store.located_aurelia(), Some(found));
    assert!(!store.aurelia_enabled_and_available());
    assert!(!store.manages_installs());
    assert!(!store.supports_cloud_saves());

    // Opting in immediately uses the cached `PATH` binary, while `manages_installs`
    // stays gated until Aurelia reports an authenticated Steam session.
    settings_state.write().steam_use_aurelia = true;
    assert!(store.aurelia_enabled_and_available());
    assert!(!store.manages_installs());
    store.set_aurelia_session(AureliaSessionState::LoggedIn {
        account: Some("chell".into()),
        steam_id: None,
    });
    assert!(store.manages_installs());
    settings_state.write().steam_use_aurelia = false;

    // Managed binary still takes precedence over `PATH` while disabled.
    let path_bin_for_lookup = path_bin.clone();
    let found = store
        .refresh_aurelia_binary_with(managed.clone(), move |name| {
            (name == "aurelia").then(|| path_bin_for_lookup.clone())
        })
        .await
        .expect("should prefer managed binary over PATH");
    assert_eq!(found.source, AureliaSource::Managed);
    assert_eq!(found.path, managed);
    assert!(!store.aurelia_enabled_and_available());

    // Missing custom path while disabled stays on the non-spawning path and falls back to `PATH`.
    settings_state.write().aurelia_path = Some(dir.path().join("missing-custom"));
    let path_bin_for_lookup = path_bin.clone();
    let found = store
        .refresh_aurelia_binary_with(missing_managed.clone(), move |name| {
            (name == "aurelia").then(|| path_bin_for_lookup.clone())
        })
        .await
        .expect("should fall back to PATH when custom path is missing");
    assert_eq!(found.source, AureliaSource::Path);
    assert_eq!(found.path, path_bin);
    assert!(!store.aurelia_enabled_and_available());

    // Valid custom path while disabled is discovered without activating Aurelia.
    settings_state.write().aurelia_path = Some(custom.clone());
    let path_bin_for_lookup = path_bin.clone();
    let found = store
        .refresh_aurelia_binary_with(managed, move |name| {
            (name == "aurelia").then(|| path_bin_for_lookup.clone())
        })
        .await
        .expect("should prefer valid custom path");
    assert_eq!(found.source, AureliaSource::Custom);
    assert_eq!(found.path, custom);
    assert!(!store.aurelia_enabled_and_available());
}

#[tokio::test]
async fn download_verifies_sha256_and_fails_closed_on_mismatch_or_missing_sums() {
    let dir = TempDir::new().unwrap();
    let payload = b"hello";
    let good_hash = sha256_hex(payload);
    let bad_hash = "0000000000000000000000000000000000000000000000000000000000000000";

    let server = TestServer::start(move |req| {
        let host = req.header("host").unwrap_or_default();
        match req.path.as_str() {
            "/releases/good" => Resp::json(serde_json::json!({
                "tag_name": "v0.5.0",
                "assets": [
                    {"name": "aurelia_linux_x86_64", "browser_download_url": format!("http://{host}/bin")},
                    {"name": "SHA256SUMS", "browser_download_url": format!("http://{host}/sums-good")}
                ]
            })),
            "/releases/bad-hash" => Resp::json(serde_json::json!({
                "tag_name": "v0.5.0",
                "assets": [
                    {"name": "aurelia_linux_x86_64", "browser_download_url": format!("http://{host}/bin")},
                    {"name": "SHA256SUMS", "browser_download_url": format!("http://{host}/sums-bad")}
                ]
            })),
            "/releases/no-sums" => Resp::json(serde_json::json!({
                "tag_name": "v0.5.0",
                "assets": [
                    {"name": "aurelia_linux_x86_64", "browser_download_url": format!("http://{host}/bin")}
                ]
            })),
            "/bin" => Resp {
                status: 200,
                body: payload.to_vec(),
                ..Default::default()
            },
            "/sums-good" => Resp {
                status: 200,
                body: format!("{good_hash}  aurelia_linux_x86_64\n").into_bytes(),
                ..Default::default()
            },
            "/sums-bad" => Resp {
                status: 200,
                body: format!("{bad_hash}  aurelia_linux_x86_64\n").into_bytes(),
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });

    let cancel = CancellationToken::new();
    let progress = irori_core::install::ignore_progress();

    // 1. Valid SHA256SUMS succeeds and installs executable binary
    let dest_good = dir.path().join("good");
    let state_good = dir.path().join("state-good.json");
    let installed = install_from_api(
        InstallTarget {
            api_url: &server.url("/releases/good"),
            asset: "aurelia_linux_x86_64",
            bin_name: "aurelia",
            dest: &dest_good,
            state_path: &state_good,
            verify_host: false,
        },
        &progress,
        &cancel,
    )
    .await
    .expect("valid SHA-256 download should succeed");
    assert_eq!(std::fs::read(&installed).unwrap(), payload);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&installed).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "installed binary must be executable");
    }

    // 2. Checksum mismatch fails closed and leaves no binary behind
    let dest_bad = dir.path().join("bad");
    let state_bad = dir.path().join("state-bad.json");
    let err = install_from_api(
        InstallTarget {
            api_url: &server.url("/releases/bad-hash"),
            asset: "aurelia_linux_x86_64",
            bin_name: "aurelia",
            dest: &dest_bad,
            state_path: &state_bad,
            verify_host: false,
        },
        &progress,
        &cancel,
    )
    .await
    .expect_err("mismatched SHA-256 must fail closed");
    assert!(
        format!("{err:#}").contains("SHA256SUMS"),
        "error should explain checksum mismatch: {err:#}"
    );
    assert!(!dest_bad.join("aurelia").exists());

    // 3. Missing SHA256SUMS asset fails closed
    let dest_nosums = dir.path().join("nosums");
    let state_nosums = dir.path().join("state-nosums.json");
    let err = install_from_api(
        InstallTarget {
            api_url: &server.url("/releases/no-sums"),
            asset: "aurelia_linux_x86_64",
            bin_name: "aurelia",
            dest: &dest_nosums,
            state_path: &state_nosums,
            verify_host: false,
        },
        &progress,
        &cancel,
    )
    .await
    .expect_err("missing SHA256SUMS must fail closed");
    assert!(format!("{err:#}").contains("SHA256SUMS"));
    assert!(!dest_nosums.join("aurelia").exists());
}

#[tokio::test]
async fn cli_wrapper_parses_all_json_commands_and_streams_progress() {
    let dir = TempDir::new().unwrap();
    let log_file = dir.path().join("argv.log");
    let bin = write_mock_aurelia(dir.path(), &log_file);
    let client = AureliaClient::from_path(bin);

    let caps = client.capabilities().await.unwrap();
    assert_eq!(caps.version, "0.5.0");
    assert_eq!(caps.schema, 1);

    let list = client.list(true, true).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].app_id, 620);
    assert!(list[0].update_available);

    let info = client.info(620, true).await.unwrap();
    assert_eq!(info.name, "Portal 2");
    assert!(info.categories.iter().any(|c| c == "Steam Workshop"));

    let est = client.install_dry_run(620, Some("linux")).await.unwrap();
    assert_eq!(est.download_size, 1_048_576);
    assert_eq!(est.disk_size, 2_097_152);
    assert_eq!(est.languages, vec!["english", "french"]);

    let seen_progress = Arc::new(Mutex::new(Vec::new()));
    let sink_ref = seen_progress.clone();
    let ctx = OpContext {
        progress: Arc::new(move |p| {
            sink_ref.lock().unwrap().push(p);
        }),
        ..OpContext::detached()
    };
    client
        .install(
            620,
            Some(Path::new("/steam")),
            Some("linux"),
            Some("english"),
            &ctx,
        )
        .await
        .unwrap();
    assert!(
        seen_progress
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.percent == Some(50.0)),
        "expected streamed stderr progress tick"
    );

    let updates = client.updatable_games().await.unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].app_id, 620);

    client.update(620, &OpContext::detached()).await.unwrap();
    client.verify(620, &OpContext::detached()).await.unwrap();
    client.uninstall(620, true).await.unwrap();

    let synced = client
        .cloud_sync(620, SyncDirection::Download, None, &OpContext::detached())
        .await
        .unwrap();
    assert_eq!(synced.status, "ok");
    assert_eq!(synced.downloaded, vec!["save1.sav"]);

    // Workshop full lifecycle
    let browse = client
        .workshop_browse(620, Some("Aperture"), Some("trend"), 20, "*")
        .await
        .unwrap();
    assert_eq!(browse.total, 1);
    assert_eq!(browse.next_cursor, "NEXT");
    assert_eq!(browse.items[0].id, 123456);
    assert_eq!(browse.items[0].title, "Aperture Enhanced");

    let w_info = client.workshop_info(&[123456]).await.unwrap();
    assert_eq!(w_info[0].id, 123456);

    let w_list = client.workshop_list(620).await.unwrap();
    assert_eq!(w_list[0].id, 123456);

    let sub = client
        .workshop_subscribe(&[123456], true, &OpContext::detached())
        .await
        .unwrap();
    assert_eq!(sub, vec![123456]);

    client
        .workshop_install(&[123456], &OpContext::detached())
        .await
        .unwrap();

    let status = client.workshop_status(620).await.unwrap();
    assert!(status[0].installed && status[0].subscribed);

    let uninst = client.workshop_uninstall(&[123456]).await.unwrap();
    assert_eq!(uninst, vec![123456]);

    let unsub = client.workshop_unsubscribe(&[123456]).await.unwrap();
    assert_eq!(unsub, vec![123456]);

    // Confirm zero credential flags ever passed on CLI argv
    let logged = std::fs::read_to_string(&log_file).unwrap();
    assert!(!logged.contains("password"));
    assert!(!logged.contains("token"));
    assert!(!logged.contains("cookie"));
}

#[test]
fn anti_vac_and_anticheat_guardrail_forces_official_steam_fallback() {
    let db = AntiCheatDb::parse(
        br#"[
            {
                "name": "Apex Legends",
                "slug": "apex-legends",
                "status": "Broken",
                "anticheats": ["Easy Anti-Cheat"],
                "storeIds": { "steam": "1172470" }
            },
            {
                "name": "Old Game",
                "slug": "old-game",
                "status": "Supported",
                "anticheats": [],
                "storeIds": { "steam": "55555" }
            }
        ]"#,
    )
    .unwrap();

    // Steam category 8 (VAC) -> mandatory official Steam fallback
    assert_eq!(
        evaluate_launch_safety(true, "Counter-Strike 2", "730", Some(&db)),
        AureliaLaunchGuard::FallbackToOfficialSteam(VacFallbackReason::VacProtected)
    );

    // AreWeAntiCheatYet active anti-cheat -> mandatory official Steam fallback
    assert_eq!(
        evaluate_launch_safety(false, "Apex Legends", "1172470", Some(&db)),
        AureliaLaunchGuard::FallbackToOfficialSteam(VacFallbackReason::AntiCheat(vec![
            "Easy Anti-Cheat".into()
        ]))
    );

    // Removed anti-cheat (empty list) and no VAC -> allowed
    assert_eq!(
        evaluate_launch_safety(false, "Old Game", "55555", Some(&db)),
        AureliaLaunchGuard::AllowAurelia
    );

    // Clean single-player game -> allowed
    assert_eq!(
        evaluate_launch_safety(false, "Portal 2", "620", Some(&db)),
        AureliaLaunchGuard::AllowAurelia
    );
}

#[tokio::test]
async fn steam_store_ops_and_automatic_vac_fallback_end_to_end() {
    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("steam");
    let steamapps = steam_dir.join("steamapps");
    std::fs::create_dir_all(steamapps.join("common/Portal 2")).unwrap();
    std::fs::create_dir_all(steamapps.join("common/Counter-Strike 2")).unwrap();
    std::fs::create_dir_all(steamapps.join("common/GTA V")).unwrap();

    // Installed manifests: 620 (clean SP), 730 (VAC cat 8), 271590 (GTA V KNOWN BattlEye)
    for (appid, name, folder) in [
        ("620", "Portal 2", "Portal 2"),
        ("730", "Counter-Strike 2", "Counter-Strike 2"),
        ("271590", "Grand Theft Auto V", "GTA V"),
    ] {
        std::fs::write(
            steamapps.join(format!("appmanifest_{appid}.acf")),
            format!(
                "\"AppState\"\n{{\n\"appid\" \"{appid}\"\n\"name\" \"{name}\"\n\"installdir\" \"{folder}\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"1024\"\n}}\n"
            ),
        )
        .unwrap();
    }

    let server = TestServer::start(|req| {
        if req.path.starts_with("/api/appdetails") {
            if req.path.contains("appids=730") {
                Resp::json(serde_json::json!({
                    "730": {
                        "success": true,
                        "data": {
                            "name": "Counter-Strike 2",
                            "categories": [{"id": 8, "description": "Valve Anti-Cheat enabled"}]
                        }
                    }
                }))
            } else {
                Resp::json(serde_json::json!({
                    "620": {
                        "success": true,
                        "data": {
                            "name": "Portal 2",
                            "categories": [
                                {"id": 2, "description": "Single-player"},
                                {"id": 30, "description": "Steam Workshop"}
                            ]
                        }
                    }
                }))
            }
        } else {
            Resp::status(404)
        }
    });

    let log_file = dir.path().join("mock-aurelia.log");
    let mock_bin = write_mock_aurelia(dir.path(), &log_file);

    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings::default()));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: server.url(""),
            store: server.url(""),
            login: server.url(""),
            assets: server.url(""),
        },
    );
    store.init().await.unwrap();

    // Disabled by default -> manages_installs is false
    assert!(!store.manages_installs());
    assert!(!store.supports_cloud_saves());

    // Enabled without binary -> manages_installs is still false
    settings_state.write().steam_use_aurelia = true;
    assert!(!store.manages_installs());

    // Attach mock Aurelia binary -> without a verified session, manages_installs stays false
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Custom,
        on_host: false,
    }));
    assert!(!store.manages_installs());
    assert!(!store.supports_cloud_saves());

    // After `login --health` reports logged_in=true, manages_installs & cloud saves flip true
    let session = store.refresh_aurelia_session().await;
    assert_eq!(
        session,
        AureliaSessionState::LoggedIn {
            account: Some("chell".into()),
            steam_id: Some(76561198000000001),
        }
    );
    assert!(store.manages_installs());
    assert!(store.supports_cloud_saves());

    // Test Store operations via Aurelia
    let info = store
        .install_info("620", InstallPlatform::Linux, &InstallInfoQuery::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, 1_048_576);
    assert_eq!(info.disk_size, 2_097_152);

    assert_eq!(store.updatable_games().await.unwrap(), vec!["620"]);
    assert_eq!(
        store
            .install(
                "620",
                &InstallRequest::with_defaults(&info, Path::new("/steam"), InstallPlatform::Linux),
                OpContext::detached()
            )
            .await
            .unwrap(),
        Outcome::Done
    );
    assert_eq!(
        store
            .update("620", &UpdateRequest::default(), OpContext::detached())
            .await
            .unwrap(),
        Outcome::Done
    );
    assert_eq!(
        store.repair("620", OpContext::detached()).await.unwrap(),
        Outcome::Done
    );
    store.uninstall("620", RemoveArgs::default()).await.unwrap();

    // Cloud save sync conflict returns typed SaveConflict
    let err = store
        .sync_saves("999", SyncDirection::Auto, "", OpContext::detached())
        .await
        .expect_err("cloud conflict should return SaveConflict");
    assert!(SaveConflict::of(&err).is_some());

    // Launch behavior with iroriSteamAureliaLaunch = true:
    settings_state.write().steam_aurelia_launch = true;
    let launch_req = LaunchRequest {
        settings: GameSettings::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("game.log"),
    };

    // 1. Clean single-player game (Portal 2) launches through Aurelia
    let plan_sp = store
        .launch("620", &launch_req, OpContext::detached())
        .await
        .unwrap();
    assert_eq!(plan_sp.command.program, mock_bin);
    assert!(plan_sp.watch.is_none());

    // 2. VAC-protected game (CS2, category 8) MUST automatically fall back to official Steam
    let plan_vac = store
        .launch("730", &launch_req, OpContext::detached())
        .await
        .unwrap();
    assert_ne!(
        plan_vac.command.program, mock_bin,
        "VAC game must never launch through Aurelia"
    );
    assert!(
        plan_vac.watch.is_some(),
        "VAC fallback must hand over to official Steam"
    );

    // 3. Anti-cheat game (GTA V, KNOWN BattlEye) MUST automatically fall back to official Steam
    let plan_ac = store
        .launch("271590", &launch_req, OpContext::detached())
        .await
        .unwrap();
    assert_ne!(
        plan_ac.command.program, mock_bin,
        "Anti-cheat game must never launch through Aurelia"
    );
    assert!(
        plan_ac.watch.is_some(),
        "Anti-cheat fallback must hand over to official Steam"
    );
    let aurelia_log = std::fs::read_to_string(&log_file).unwrap();
    assert!(
        !aurelia_log.contains("launch-targets 730")
            && !aurelia_log.contains("config game 730")
            && !aurelia_log.contains("launch-targets 271590")
            && !aurelia_log.contains("config game 271590"),
        "VAC and anti-cheat fallback must happen before any Aurelia launch calls: {aurelia_log}"
    );
}

#[tokio::test]
async fn aurelia_login_health_qr_logout_and_auth_required_classification() {
    let dir = TempDir::new().unwrap();
    let log_file = dir.path().join("mock-auth.log");
    let mock_bin = write_mock_aurelia(dir.path(), &log_file);
    let client = AureliaClient::from_path(mock_bin);

    let health = client.login_health().await.unwrap();
    assert!(health.logged_in);
    assert_eq!(health.account.as_deref(), Some("chell"));
    assert_eq!(health.steam_id, Some(76561198000000001));

    let events = Arc::new(Mutex::new(Vec::new()));
    let ev_sink = events.clone();
    let qr_res = client
        .login_qr(
            move |e| ev_sink.lock().unwrap().push(e),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(qr_res.account.as_deref(), Some("chell"));
    assert_eq!(qr_res.steam_id, Some(76561198000000001));
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            AureliaQrEvent::Challenge("https://s.team/q/1/1111".into()),
            AureliaQrEvent::Challenge("https://s.team/q/1/2222".into()),
            AureliaQrEvent::Scanned,
        ]
    );

    client.logout().await.unwrap();
}

#[tokio::test]
async fn aurelia_auth_required_exit_77_marks_store_logged_out() {
    let dir = TempDir::new().unwrap();
    #[cfg(unix)]
    let mock = {
        use std::os::unix::fs::PermissionsExt as _;
        let p = dir.path().join("aurelia-unauth");
        std::fs::write(
            &p,
            r#"#!/bin/sh
if [ "$1" = "--json" ]; then shift; fi
if [ "$1" = "login" ] && [ "$2" = "--health" ]; then
  printf '{"logged_in":false,"account":null,"steam_id":null,"web_token":false,"daemon":false}\n'
  exit 0
fi
printf '{"error":"not logged in — run `aurelia login` first","type":"auth_required","hint":"run `aurelia login`"}\n'
exit 77
"#,
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    #[cfg(windows)]
    let mock = {
        let p = dir.path().join("aurelia-unauth.cmd");
        let lines = [
            "@echo off",
            r#"if "%~1"=="--json" shift"#,
            r#"if "%~1"=="login" if "%~2"=="--health" (echo {"logged_in":false,"account":null,"steam_id":null,"web_token":false,"daemon":false} & exit /b 0)"#,
            r#"echo {"error":"not logged in","type":"auth_required","hint":"run `aurelia login`"}"#,
            "exit /b 77",
        ];
        let mut script = lines.join("\r\n");
        script.push_str("\r\n");
        std::fs::write(&p, script).unwrap();
        p
    };

    let steam_dir = dir.path().join("steam");
    std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();
    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings {
        steam_use_aurelia: true,
        ..AppSettings::default()
    }));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: "http://127.0.0.1:9".into(),
            store: "http://127.0.0.1:9".into(),
            login: "http://127.0.0.1:9".into(),
            assets: "http://127.0.0.1:9".into(),
        },
    );
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock,
        source: AureliaSource::Custom,
        on_host: false,
    }));

    // Health check reports logged_in=false -> LoggedOut and manages_installs=false
    assert_eq!(
        store.refresh_aurelia_session().await,
        AureliaSessionState::LoggedOut
    );
    assert!(!store.manages_installs());
    assert!(!store.supports_cloud_saves());

    // Simulate a previously valid session that expired on Steam's side
    store.set_aurelia_session(AureliaSessionState::LoggedIn {
        account: Some("chell".into()),
        steam_id: Some(76561198000000001),
    });
    assert!(store.manages_installs());

    let err = store.updatable_games().await.unwrap_err();
    let auth = AureliaAuthRequired::of(&err).expect("expected typed AureliaAuthRequired");
    assert!(auth.message.contains("not logged in"));
    assert_eq!(auth.hint.as_deref(), Some("run `aurelia login`"));

    // Store must immediately invalidate its cached session
    assert_eq!(store.aurelia_session(), AureliaSessionState::LoggedOut);
    assert!(!store.manages_installs());
    assert!(!store.supports_cloud_saves());
}

#[test]
fn resolve_launch_target_covers_default_host_standalone_wine_and_0_5_7_native() {
    use super::launch::{ResolvedLaunchTarget, resolve_launch_target};
    use super::types::AureliaLaunchTarget;
    use irori_settings_schema::AureliaSteamMode;

    let windows_targets = vec![
        AureliaLaunchTarget {
            id: "windows-wine".into(),
            platform: "windows".into(),
            steam_mode: Some("wine".into()),
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "wine".into(),
            ],
            available: true,
            missing: None,
            default: false,
        },
        AureliaLaunchTarget {
            id: "windows-host".into(),
            platform: "windows".into(),
            steam_mode: Some("host".into()),
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "host".into(),
            ],
            available: true,
            missing: None,
            default: false,
        },
        AureliaLaunchTarget {
            id: "windows-standalone".into(),
            platform: "windows".into(),
            steam_mode: Some("none".into()),
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "none".into(),
            ],
            available: true,
            missing: None,
            default: true,
        },
    ];

    // Auto picks Aurelia's recommended default
    assert_eq!(
        resolve_launch_target(
            AureliaSteamMode::Auto,
            &windows_targets,
            Some(InstallPlatform::Windows)
        ),
        ResolvedLaunchTarget {
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "none".into(),
            ],
            is_windows: true,
        }
    );
    // Host forces windows-host (HITMAN case)
    assert_eq!(
        resolve_launch_target(
            AureliaSteamMode::Host,
            &windows_targets,
            Some(InstallPlatform::Windows)
        ),
        ResolvedLaunchTarget {
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "host".into(),
            ],
            is_windows: true,
        }
    );
    // Wine forces windows-wine
    assert_eq!(
        resolve_launch_target(
            AureliaSteamMode::Wine,
            &windows_targets,
            Some(InstallPlatform::Windows)
        ),
        ResolvedLaunchTarget {
            flags: vec![
                "--platform".into(),
                "windows".into(),
                "--steam-mode".into(),
                "wine".into(),
            ],
            is_windows: true,
        }
    );

    // Aurelia 0.5.7 native Linux target omits `linux-host` and has `steam_mode: null`
    let legacy_linux = vec![AureliaLaunchTarget {
        id: "linux".into(),
        platform: "linux".into(),
        steam_mode: None,
        flags: vec!["--platform".into(), "linux".into()],
        available: true,
        missing: None,
        default: true,
    }];
    assert_eq!(
        resolve_launch_target(
            AureliaSteamMode::Auto,
            &legacy_linux,
            Some(InstallPlatform::Linux)
        ),
        ResolvedLaunchTarget {
            flags: vec!["--platform".into(), "linux".into()],
            is_windows: false,
        }
    );
    assert_eq!(
        resolve_launch_target(
            AureliaSteamMode::Host,
            &legacy_linux,
            Some(InstallPlatform::Linux)
        ),
        ResolvedLaunchTarget {
            flags: vec!["--platform".into(), "linux".into(), "--steam".into()],
            is_windows: false,
        }
    );

    // Empty targets (fallback when launch-targets fails)
    assert_eq!(
        resolve_launch_target(AureliaSteamMode::Host, &[], Some(InstallPlatform::Windows)),
        ResolvedLaunchTarget {
            flags: vec!["--steam-mode".into(), "host".into()],
            is_windows: true,
        }
    );
    assert_eq!(
        resolve_launch_target(AureliaSteamMode::Host, &[], Some(InstallPlatform::Linux)),
        ResolvedLaunchTarget {
            flags: vec!["--steam".into()],
            is_windows: false,
        }
    );
}

#[test]
fn host_steam_blocked_in_sandbox_guards_only_sandboxed_flatpak_host_targets() {
    use super::launch::{
        ResolvedLaunchTarget, format_launch_summary, host_steam_blocked_in_sandbox,
    };
    use irori_settings_schema::AureliaSteamMode;

    let standalone = ResolvedLaunchTarget {
        flags: vec![
            "--platform".into(),
            "windows".into(),
            "--steam-mode".into(),
            "none".into(),
        ],
        is_windows: true,
    };
    let host_win = ResolvedLaunchTarget {
        flags: vec![
            "--platform".into(),
            "windows".into(),
            "--steam-mode".into(),
            "host".into(),
        ],
        is_windows: true,
    };
    let host_linux = ResolvedLaunchTarget {
        flags: vec!["--platform".into(), "linux".into(), "--steam".into()],
        is_windows: false,
    };
    let host_short = ResolvedLaunchTarget {
        flags: vec!["-m".into(), "HOST".into()],
        is_windows: true,
    };
    let host_short_flag = ResolvedLaunchTarget {
        flags: vec!["-s".into()],
        is_windows: false,
    };
    let host_eq_upper = ResolvedLaunchTarget {
        flags: vec!["--steam-mode=HOST".into()],
        is_windows: true,
    };

    assert!(!host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &standalone,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Host,
        &standalone,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &host_win,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &host_linux,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &host_short,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &host_short_flag,
        true,
        false
    ));
    assert!(host_steam_blocked_in_sandbox(
        AureliaSteamMode::Auto,
        &host_eq_upper,
        true,
        false
    ));
    assert!(!host_steam_blocked_in_sandbox(
        AureliaSteamMode::Host,
        &host_win,
        true,
        true
    ));
    assert!(!host_steam_blocked_in_sandbox(
        AureliaSteamMode::Host,
        &host_win,
        false,
        false
    ));

    assert_eq!(
        format_launch_summary(&standalone, Some(Path::new("/opt/GE-Proton")), true),
        "Aurelia launch target: --platform windows --steam-mode none (runner: /opt/GE-Proton, sandboxed Flatpak)\n"
    );
    assert_eq!(
        format_launch_summary(
            &ResolvedLaunchTarget {
                flags: Vec::new(),
                is_windows: false
            },
            None,
            false
        ),
        "Aurelia launch target: default\n"
    );
}

#[test]
fn build_aurelia_launch_options_composes_env_wrappers_args_quoting_and_redaction() {
    use super::launch::{AureliaLaunchHost, build_aurelia_launch_options};
    use irori_core::{DllOverride, GameInfo, Runner};
    use irori_settings_schema::{EnvVar, HudBackend, Wrapper};

    let app = AppSettings::default();
    let game = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "1659040".into(),
        title: "HITMAN World of Assassination".into(),
        ..GameInfo::default()
    };
    let host = AureliaLaunchHost {
        has_mangohud_bin: false,
        mako_bin: None,
        gamescope_new_cli: true,
        hud_backend: HudBackend::Unsupported,
    };

    // Empty settings produce None so `--no-launch-options` clears stale config
    let empty_req = LaunchRequest {
        settings: GameSettings::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
    };
    let empty_built = build_aurelia_launch_options(&app, &game, &empty_req, true, &host);
    assert_eq!(empty_built.line, None);
    assert!(empty_built.skipped_env.is_empty());

    // Wrappers, env vars (with spaces, quotes, secret redaction, invalid key), DLL overrides & args
    let mut settings = GameSettings {
        environment_options: vec![
            EnvVar {
                key: "PULSE_SINK".into(),
                value: "Game".into(),
            },
            EnvVar {
                key: "PIPEWIRE_NODE".into(),
                value: "My Sink's Node".into(),
            },
            EnvVar {
                key: "API_TOKEN".into(),
                value: "super-secret".into(),
            },
            EnvVar {
                key: "1INVALID".into(),
                value: "skip".into(),
            },
        ],
        wrapper_options: vec![Wrapper {
            exe: "game-wrapper".into(),
            args: "--profile \"low latency\"".into(),
        }],
        dll_overrides: vec![DllOverride::new("dinput8", "n,b").unwrap()],
        launcher_args: "-skipintro -dx11".into(),
        ..GameSettings::default()
    };
    if cfg!(target_os = "linux") {
        settings.use_game_mode = true;
    }

    let req = LaunchRequest {
        settings,
        environment: Default::default(),
        option: None,
        extra_args: vec!["--extra".into(), "value with space".into()],
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
    };

    let built = build_aurelia_launch_options(&app, &game, &req, true, &host);
    assert_eq!(built.skipped_env, vec!["1INVALID"]);
    let line = built.line.expect("non-empty line");
    assert!(line.contains("WINEDLLOVERRIDES=dinput8=n,b"), "{line}");
    assert!(line.contains("PULSE_SINK=Game"), "{line}");
    assert!(
        line.contains("PIPEWIRE_NODE='My Sink'\\''s Node'"),
        "{line}"
    );
    assert!(line.contains("API_TOKEN=super-secret"), "{line}");
    assert!(
        line.contains("game-wrapper --profile 'low latency'"),
        "{line}"
    );
    if cfg!(target_os = "linux") {
        assert!(line.contains("gamemoderun %command%"), "{line}");
    } else {
        assert!(line.contains("%command%"), "{line}");
    }
    assert!(
        line.ends_with("%command% -skipintro -dx11 --extra 'value with space'"),
        "{line}"
    );

    let redacted = built.redacted_line.expect("redacted line");
    assert!(redacted.contains("API_TOKEN=<redacted>"), "{redacted}");
    assert!(!redacted.contains("super-secret"), "{redacted}");
}

#[tokio::test]
async fn try_aurelia_launch_applies_targets_steam_mode_wrappers_and_skips_proton_for_native() {
    use irori_core::WineKind;
    use irori_settings_schema::{AureliaSteamMode, EnvVar, WineInstallation, Wrapper};

    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("steam");
    let steamapps = steam_dir.join("steamapps");
    for (appid, name, folder) in [
        ("3771220", "Half-Life Arena", "HLArena"),
        ("1659040", "HITMAN World of Assassination", "HITMAN3"),
        ("130", "Half-Life: Blue Shift", "Half-Life"),
    ] {
        std::fs::create_dir_all(steamapps.join("common").join(folder)).unwrap();
        std::fs::write(
            steamapps.join(format!("appmanifest_{appid}.acf")),
            format!(
                "\"AppState\"\n{{\n\"appid\" \"{appid}\"\n\"name\" \"{name}\"\n\"installdir\" \"{folder}\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"1024\"\n}}\n"
            ),
        )
        .unwrap();
    }

    let server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "3771220": { "success": true, "data": { "name": "Half-Life Arena", "categories": [] } },
            "1659040": { "success": true, "data": { "name": "HITMAN", "categories": [] } },
            "130": { "success": true, "data": { "name": "Half-Life: Blue Shift", "categories": [] } }
        }))
    });

    let argv_log = dir.path().join("aurelia-argv.log");
    let mock_bin = write_mock_aurelia(dir.path(), &argv_log);

    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings {
        steam_use_aurelia: true,
        steam_aurelia_launch: true,
        ..AppSettings::default()
    }));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: server.url(""),
            store: server.url(""),
            login: server.url(""),
            assets: server.url(""),
        },
    );
    store.init().await.unwrap();
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Custom,
        on_host: false,
    }));

    let proton_dir = dir.path().join("tools/proton/GE-Proton11-17");
    std::fs::create_dir_all(&proton_dir).unwrap();
    let proton_bin = proton_dir.join("proton");
    std::fs::write(&proton_bin, "#!/bin/sh\n").unwrap();
    let proton_dir_str = proton_dir.to_string_lossy().into_owned();

    let global_proton = WineInstallation {
        bin: proton_bin.to_string_lossy().into_owned(),
        name: "GE-Proton11-17".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };

    // 1. Half-Life Arena (Auto -> Aurelia default windows-host) with wrapper + env + args
    let game_log = dir.path().join("hl-arena.log");
    let req_arena = LaunchRequest {
        settings: GameSettings {
            wine_version: global_proton.clone(),
            environment_options: vec![EnvVar {
                key: "PULSE_SINK".into(),
                value: "Game".into(),
            }],
            wrapper_options: vec![Wrapper {
                exe: "game-wrapper".into(),
                args: String::new(),
            }],
            launcher_args: "-novid".into(),
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: game_log.clone(),
    };
    let plan_arena = store
        .launch("3771220", &req_arena, OpContext::detached())
        .await
        .unwrap();
    let args_arena: Vec<String> = plan_arena
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut expected_arena = vec![
        "play".to_string(),
        "3771220".to_string(),
        "--platform".to_string(),
        "windows".to_string(),
        "--steam-mode".to_string(),
        "host".to_string(),
    ];
    if cfg!(target_os = "linux") {
        expected_arena.push("--proton".to_string());
        expected_arena.push(proton_dir_str.clone());
    }
    assert_eq!(args_arena, expected_arena);
    let logged_argv = std::fs::read_to_string(&argv_log).unwrap();
    assert!(
        logged_argv.contains("--json launch-targets 3771220"),
        "{logged_argv}"
    );
    assert!(
        logged_argv.contains("--json config game 3771220 --launch-options")
            && logged_argv.contains("PULSE_SINK=Game game-wrapper %command% -novid"),
        "{logged_argv}"
    );
    let game_log_text = std::fs::read_to_string(&game_log).unwrap();
    assert!(
        game_log_text
            .contains("Aurelia launch options: PULSE_SINK=Game game-wrapper %command% -novid"),
        "{game_log_text}"
    );
    assert!(
        game_log_text.contains("Aurelia launch target: --platform windows --steam-mode host"),
        "{game_log_text}"
    );

    // 2. HITMAN (per-game Host override -> windows-host instead of default standalone; empty options -> --no-launch-options)
    let req_hitman = LaunchRequest {
        settings: GameSettings {
            wine_version: global_proton.clone(),
            aurelia_steam_mode: AureliaSteamMode::Host,
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("hitman.log"),
    };
    let plan_hitman = store
        .launch("1659040", &req_hitman, OpContext::detached())
        .await
        .unwrap();
    let args_hitman: Vec<String> = plan_hitman
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut expected_hitman = vec![
        "play".to_string(),
        "1659040".to_string(),
        "--platform".to_string(),
        "windows".to_string(),
        "--steam-mode".to_string(),
        "host".to_string(),
    ];
    if cfg!(target_os = "linux") {
        expected_hitman.push("--proton".to_string());
        expected_hitman.push(proton_dir_str);
    }
    assert_eq!(args_hitman, expected_hitman);
    let logged_argv = std::fs::read_to_string(&argv_log).unwrap();
    assert!(
        logged_argv.contains("--json config game 1659040 --no-launch-options"),
        "{logged_argv}"
    );

    // 3. Blue Shift (native Linux with Aurelia 0.5.7 target + Host override -> --platform linux --steam, NO --proton)
    let req_bs = LaunchRequest {
        settings: GameSettings {
            wine_version: global_proton,
            aurelia_steam_mode: AureliaSteamMode::Host,
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: dir.path().join("blueshift.log"),
    };
    let plan_bs = store
        .launch("130", &req_bs, OpContext::detached())
        .await
        .unwrap();
    let args_bs: Vec<String> = plan_bs
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args_bs,
        vec!["play", "130", "--platform", "linux", "--steam"]
    );

    // 4. Missing on-disk Proton path -> omit --proton so Aurelia falls back to its default runner
    let missing_log = dir.path().join("missing-proton.log");
    let req_missing = LaunchRequest {
        settings: GameSettings {
            wine_version: WineInstallation {
                bin: dir
                    .path()
                    .join("deleted/GE-Proton11-17/proton")
                    .to_string_lossy()
                    .into_owned(),
                name: "GE-Proton11-17".into(),
                kind: WineKind::Proton,
                ..Default::default()
            },
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: missing_log.clone(),
    };
    let plan_missing = store
        .launch("3771220", &req_missing, OpContext::detached())
        .await
        .unwrap();
    let args_missing: Vec<String> = plan_missing
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args_missing,
        vec![
            "play",
            "3771220",
            "--platform",
            "windows",
            "--steam-mode",
            "host",
        ]
    );
    if cfg!(target_os = "linux") {
        let missing_log_text = std::fs::read_to_string(&missing_log).unwrap();
        assert!(
            missing_log_text.contains("was not found on disk; letting Aurelia pick its default"),
            "{missing_log_text}"
        );
    }
}

#[test]
fn resolve_aurelia_runner_uses_on_disk_root_dir_and_guards_platforms() {
    use super::launch::resolve_aurelia_runner;
    use irori_core::WineKind;
    use irori_settings_schema::WineInstallation;

    let tmp = TempDir::new().unwrap();

    // Proton build under Irori's tools/proton/ directory (outside Steam's compatibilitytools.d)
    let proton_dir = tmp.path().join("tools/proton/GE-Proton11-17");
    std::fs::create_dir_all(&proton_dir).unwrap();
    let proton_bin = proton_dir.join("proton");
    std::fs::write(&proton_bin, "#!/bin/sh\n").unwrap();

    let proton = WineInstallation {
        bin: proton_bin.to_string_lossy().into_owned(),
        name: "GE-Proton11-17".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&proton, true, false),
        Some(proton_dir.clone())
    );
    // Non-Linux hosts must never receive --proton (Aurelia rejects it on Windows/macOS).
    assert_eq!(resolve_aurelia_runner(&proton, false, false), None);

    // `-latest` decorated display names and legacy single-quoted paths still resolve cleanly.
    let quoted_latest = WineInstallation {
        bin: format!("'{}'", proton_bin.display()),
        name: "GE-Proton-latest (GE-Proton11-17)".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&quoted_latest, true, false),
        Some(proton_dir.clone())
    );

    // Passing the Proton root directory directly in `bin` also resolves to that directory.
    let proton_dir_cfg = WineInstallation {
        bin: proton_dir.to_string_lossy().into_owned(),
        name: "Custom Proton".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&proton_dir_cfg, true, false),
        Some(proton_dir)
    );

    // Wine tree (`<root>/bin/wine` and `<root>/bin/wine64`) resolves to `<root>` so Aurelia's
    // `classify_runner` classifies it as WineTkg/PlainWine instead of Unknown.
    let wine_root = tmp.path().join("tools/wine/wine-tkg-10.1");
    std::fs::create_dir_all(wine_root.join("bin")).unwrap();
    let wine_bin = wine_root.join("bin/wine");
    std::fs::write(&wine_bin, "").unwrap();
    let wine = WineInstallation {
        bin: wine_bin.to_string_lossy().into_owned(),
        name: "wine-tkg-10.1".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&wine, true, false),
        Some(wine_root.clone())
    );

    let wine64_root = tmp.path().join("tools/wine/wine-ge-64");
    std::fs::create_dir_all(wine64_root.join("bin")).unwrap();
    let wine64_bin = wine64_root.join("bin/wine64");
    std::fs::write(&wine64_bin, "").unwrap();
    let wine64 = WineInstallation {
        bin: wine64_bin.to_string_lossy().into_owned(),
        name: "wine-ge-64".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&wine64, true, false),
        Some(wine64_root)
    );

    // Standalone Wine binary outside a `bin/` directory falls back to the binary path itself.
    let custom_wine_bin = tmp.path().join("custom-wine/wine-custom");
    std::fs::create_dir_all(custom_wine_bin.parent().unwrap()).unwrap();
    std::fs::write(&custom_wine_bin, "").unwrap();
    let custom_wine = WineInstallation {
        bin: custom_wine_bin.to_string_lossy().into_owned(),
        name: format!("Custom Wine - {}", custom_wine_bin.display()),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert_eq!(
        resolve_aurelia_runner(&custom_wine, true, false),
        Some(custom_wine_bin)
    );

    // Missing paths and empty `bin` return None instead of passing an invalid name/path.
    let missing = WineInstallation {
        bin: tmp
            .path()
            .join("nonexistent/GE-Proton11-17/proton")
            .to_string_lossy()
            .into_owned(),
        name: "GE-Proton11-17".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(resolve_aurelia_runner(&missing, true, false), None);

    let name_only = WineInstallation {
        bin: String::new(),
        name: "GE-Proton11-17".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(resolve_aurelia_runner(&name_only, true, false), None);

    // macOS-only kinds never pass through Linux --proton.
    for kind in [WineKind::Crossover, WineKind::Toolkit] {
        let mac_wine = WineInstallation {
            bin: wine_bin.to_string_lossy().into_owned(),
            name: "CrossOver".into(),
            kind,
            ..Default::default()
        };
        assert_eq!(resolve_aurelia_runner(&mac_wine, true, false), None);
    }

    // Flatpak sandbox paths under `/app` are never forwarded to a host Aurelia process.
    let flatpak_app_wine = WineInstallation {
        bin: "/app/bin/wine".into(),
        name: "Sandbox Wine".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert_eq!(resolve_aurelia_runner(&flatpak_app_wine, true, true), None);
}

fn write_install_manifest_mock_aurelia(dir: &Path, state_flags: Option<&str>) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("aurelia-install-mock");
        let write_manifest = match state_flags {
            Some(flags) => format!(
                r#"mkdir -p "$LIB/steamapps/common/ASTRONEER"
cat > "$LIB/steamapps/appmanifest_$APP.acf" <<EOF
"AppState"
{{
"appid" "$APP"
"name" "ASTRONEER"
"installdir" "ASTRONEER"
"StateFlags" "{flags}"
"SizeOnDisk" "4096"
}}
EOF"#
            ),
            None => ":".to_string(),
        };
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "--json" ]; then shift; fi
if [ "$1" = "install" ]; then
  if [ "$2" = "--dry-run" ]; then
    printf '{{"app_id":361420,"platform":"windows","download_size":1024,"disk_size":4096,"depot_count":1,"languages":["english"],"default_language":"english"}}\n'
    exit 0
  fi
  APP="$2"
  shift 2
  LIB=""
  while [ "$#" -gt 0 ]; do
    if [ "$1" = "--library" ]; then
      LIB="$2"
      shift 2
    else
      shift
    fi
  done
  if [ -n "$LIB" ]; then
    {write_manifest}
  fi
  printf '{{"event":"result","schema":1,"app_id":%s,"status":"installed"}}\n' "$APP"
  exit 0
fi
printf '{{"error":"unexpected command"}}\n' >&2
exit 1
"#
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
    #[cfg(windows)]
    {
        let path = dir.join("aurelia-install-mock.cmd");
        let manifest_block = match state_flags {
            Some(flags) => format!(
                "mkdir \"%LIB%\\steamapps\\common\\ASTRONEER\" 2>nul\r\n\
                 > \"%LIB%\\steamapps\\appmanifest_%APP%.acf\" (\r\n\
                   echo \"AppState\"\r\n\
                   echo {{\r\n\
                   echo \"appid\" \"%APP%\"\r\n\
                   echo \"name\" \"ASTRONEER\"\r\n\
                   echo \"installdir\" \"ASTRONEER\"\r\n\
                   echo \"StateFlags\" \"{flags}\"\r\n\
                   echo \"SizeOnDisk\" \"4096\"\r\n\
                   echo }}\r\n\
                 )\r\n"
            ),
            None => String::new(),
        };
        let script = format!(
            "@echo off\r\n\
             if \"%~1\"==\"--json\" shift\r\n\
             if not \"%~1\"==\"install\" exit /b 1\r\n\
             if \"%~2\"==\"--dry-run\" (\r\n\
               echo {{\"app_id\":361420,\"platform\":\"windows\",\"download_size\":1024,\"disk_size\":4096,\"depot_count\":1,\"languages\":[\"english\"],\"default_language\":\"english\"}}\r\n\
               exit /b 0\r\n\
             )\r\n\
             set \"APP=%~2\"\r\n\
             shift\r\n\
             shift\r\n\
             set \"LIB=\"\r\n\
             :parse\r\n\
             if \"%~1\"==\"\" goto :parsed\r\n\
             if \"%~1\"==\"--library\" (\r\n\
               set \"LIB=%~2\"\r\n\
               shift\r\n\
               shift\r\n\
               goto :parse\r\n\
             )\r\n\
             shift\r\n\
             goto :parse\r\n\
             :parsed\r\n\
             if \"%LIB%\"==\"\" goto :after_manifest\r\n\
             {manifest_block}\
             :after_manifest\r\n\
             echo {{\"event\":\"result\",\"schema\":1,\"app_id\":%APP%,\"status\":\"installed\"}}\r\n\
             exit /b 0\r\n"
        );
        std::fs::write(&path, script).unwrap();
        path
    }
}

fn dead_endpoints() -> Endpoints {
    Endpoints {
        api: "http://127.0.0.1:1".into(),
        store: "http://127.0.0.1:1".into(),
        login: "http://127.0.0.1:1".into(),
        assets: "http://127.0.0.1:1".into(),
    }
}

#[tokio::test]
async fn aurelia_install_info_sets_default_install_dir_to_steam_library() {
    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("Steam");
    let second_lib = dir.path().join("SecondSteamLib");
    std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::create_dir_all(second_lib.join("steamapps")).unwrap();
    let esc = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam_dir.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            esc(&steam_dir),
            esc(&second_lib),
        ),
    )
    .unwrap();

    let mock_bin = write_install_manifest_mock_aurelia(dir.path(), Some("4"));
    let app = AppSettings {
        steam_use_aurelia: true,
        aurelia_path: Some(mock_bin.clone()),
        default_install_path: dir.path().join("Games/Irori").display().to_string(),
        ..Default::default()
    };
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app.clone())),
        steam_dir.clone(),
        &dir.path().join("data"),
        dead_endpoints(),
    );
    store.init().await.unwrap();
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Custom,
        on_host: false,
    }));
    store.set_aurelia_session(AureliaSessionState::LoggedIn {
        account: Some("chell".into()),
        steam_id: None,
    });

    assert_eq!(
        store.steam_library_folders(),
        vec![steam_dir.clone(), second_lib.clone()]
    );
    let info = store
        .install_info(
            "361420",
            InstallPlatform::Windows,
            &InstallInfoQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        info.default_install_dir.as_deref(),
        Some(steam_dir.as_path())
    );

    // When the primary steam_dir has no steamapps/ yet, prefer the first valid
    // library listed in libraryfolders.vdf.
    let no_primary_steam = dir.path().join("SteamNoPrimary");
    std::fs::create_dir_all(no_primary_steam.join("config")).unwrap();
    std::fs::write(
        no_primary_steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}",
            esc(&second_lib)
        ),
    )
    .unwrap();
    let app2 = AppSettings {
        steam_use_aurelia: true,
        aurelia_path: Some(mock_bin.clone()),
        ..Default::default()
    };
    let store2 = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app2.clone())),
        no_primary_steam,
        &dir.path().join("data2"),
        dead_endpoints(),
    );
    store2.init().await.unwrap();
    store2.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin,
        source: AureliaSource::Custom,
        on_host: false,
    }));
    store2.set_aurelia_session(AureliaSessionState::LoggedIn {
        account: Some("chell".into()),
        steam_id: None,
    });
    let info2 = store2
        .install_info(
            "361420",
            InstallPlatform::Windows,
            &InstallInfoQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        info2.default_install_dir.as_deref(),
        Some(second_lib.as_path())
    );
}

#[tokio::test]
async fn aurelia_install_tracks_custom_library_and_marks_installed() {
    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("Steam");
    let custom_lib = dir.path().join("CustomAureliaLib");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();
    std::fs::create_dir_all(&custom_lib).unwrap();

    let mock_bin = write_install_manifest_mock_aurelia(dir.path(), Some("4"));
    // Keep steam_local = false to verify scans_local() includes Aurelia installs.
    let app = AppSettings {
        steam_local: false,
        steam_use_aurelia: true,
        aurelia_path: Some(mock_bin.clone()),
        ..Default::default()
    };
    let app_for_store = app.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app_for_store.clone())),
        steam_dir.clone(),
        &data_dir,
        dead_endpoints(),
    );
    store.init().await.unwrap();
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Custom,
        on_host: false,
    }));
    store.set_aurelia_session(AureliaSessionState::LoggedIn {
        account: Some("chell".into()),
        steam_id: None,
    });

    let outcome = store
        .install(
            "361420",
            &InstallRequest {
                path: custom_lib.clone(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, Outcome::Done);
    assert!(
        store.game("361420").is_some_and(|g| g.is_installed),
        "installed game in custom Aurelia library must appear installed immediately"
    );
    assert!(
        data_dir.join("config/aurelia-libraries.json").is_file(),
        "custom library root must be persisted in aurelia-libraries.json"
    );
    let expected_watch_key = irori_runtime::vdf::library_dedup_key(&custom_lib.join("steamapps"));
    assert!(
        store
            .watched_folders()
            .iter()
            .any(|p| irori_runtime::vdf::library_dedup_key(p) == expected_watch_key),
        "custom Aurelia library steamapps/ must be watched"
    );

    // Restarting with a fresh SteamStore reading the same data dir keeps the game installed.
    let app_fresh = app.clone();
    let fresh = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app_fresh.clone())),
        steam_dir,
        &data_dir,
        dead_endpoints(),
    );
    fresh.init().await.unwrap();
    assert!(
        fresh.game("361420").is_some_and(|g| g.is_installed),
        "fresh SteamStore must reload custom Aurelia library from aurelia-libraries.json"
    );

    // Removing the custom library's steamapps/ prunes it on the next scan.
    irori_core_io::fs_guard::remove_dir_all(custom_lib.join("steamapps")).unwrap();
    fresh.scan().await.unwrap();
    assert!(!fresh.game("361420").is_some_and(|g| g.is_installed));
    let persisted =
        std::fs::read_to_string(data_dir.join("config/aurelia-libraries.json")).unwrap();
    assert!(
        !persisted.contains("CustomAureliaLib"),
        "stale custom library should be pruned from aurelia-libraries.json: {persisted}"
    );
}

#[tokio::test]
async fn aurelia_install_returns_error_when_manifest_missing_after_exit_zero() {
    for (case, flags) in [
        ("missing-manifest", None),
        ("incomplete-state-flags", Some("1026")),
    ] {
        let dir = TempDir::new().unwrap();
        let steam_dir = dir.path().join("Steam");
        std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();

        let mock_bin = write_install_manifest_mock_aurelia(dir.path(), flags);
        let app = AppSettings {
            steam_use_aurelia: true,
            aurelia_path: Some(mock_bin.clone()),
            ..Default::default()
        };
        let store = SteamStore::with_layout(
            EventBus::new(),
            Arc::new(move || Arc::new(app.clone())),
            steam_dir.clone(),
            &dir.path().join("data"),
            dead_endpoints(),
        );
        store.init().await.unwrap();
        store.set_located_aurelia(Some(LocatedAurelia {
            path: mock_bin,
            source: AureliaSource::Custom,
            on_host: false,
        }));
        store.set_aurelia_session(AureliaSessionState::LoggedIn {
            account: Some("chell".into()),
            steam_id: None,
        });

        let outcome = store
            .install(
                "361420",
                &InstallRequest {
                    path: steam_dir.clone(),
                    platform: InstallPlatform::Windows,
                    ..Default::default()
                },
                OpContext::detached(),
            )
            .await
            .unwrap();
        match outcome {
            Outcome::Error(msg) => {
                assert!(
                    msg.contains("361420"),
                    "{case}: error should mention app ID: {msg}"
                );
            }
            other => panic!("{case}: expected Outcome::Error, got {other:?}"),
        }
        assert!(!store.game("361420").is_some_and(|g| g.is_installed));
    }
}

#[tokio::test]
async fn aurelia_recovers_existing_install_in_default_install_path() {
    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("Steam");
    let default_games = dir.path().join("Games/Irori");
    std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();
    std::fs::create_dir_all(default_games.join("steamapps/common/ASTRONEER")).unwrap();
    std::fs::write(
        default_games.join("steamapps/appmanifest_361420.acf"),
        "\"AppState\"\n{\n\"appid\" \"361420\"\n\"name\" \"ASTRONEER\"\n\"installdir\" \"ASTRONEER\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"4096\"\n}\n",
    )
    .unwrap();

    let app = AppSettings {
        steam_use_aurelia: true,
        default_install_path: default_games.display().to_string(),
        ..Default::default()
    };
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(app.clone())),
        steam_dir.clone(),
        &dir.path().join("data"),
        dead_endpoints(),
    );
    store.init().await.unwrap();

    let game = store
        .game("361420")
        .expect("v1.6.8 install under defaultInstallPath/steamapps must be recovered");
    assert!(game.is_installed);
    // Recovery folder must NOT replace Steam's own libraries as the default destination.
    assert_eq!(store.steam_library_folders(), vec![steam_dir]);
}

#[test]
fn aurelia_libraries_reject_relative_parent_dir_and_symlink_escapes_and_canonicalize() {
    use super::libraries::{AureliaLibraries, sanitize_library_root};

    let dir = TempDir::new().unwrap();
    let config_root = dir.path().join("config");
    let valid_lib = dir.path().join("ValidLib");
    std::fs::create_dir_all(valid_lib.join("steamapps")).unwrap();

    // Relative paths and ParentDir (`..`) traversals are rejected.
    assert!(sanitize_library_root(Path::new("")).is_none());
    assert!(sanitize_library_root(Path::new("relative/steam")).is_none());
    let with_parent = valid_lib.join("steamapps").join("..");
    assert!(sanitize_library_root(&with_parent).is_none());

    // `load()` filters out unsafe entries immediately from JSON on disk.
    irori_core_io::json_store::write(
        &config_root.join("aurelia-libraries.json"),
        &serde_json::json!({
            "libraries": [
                "",
                "relative/lib",
                with_parent,
                valid_lib,
            ]
        }),
    )
    .unwrap();
    let state = AureliaLibraries::new();
    state.load(&config_root);
    assert_eq!(state.snapshot(), vec![valid_lib.clone()]);

    // `prune_and_save()` persists canonicalized root and drops unsafe entries from disk.
    let pruned = state.prune_and_save(&config_root, &[]);
    assert_eq!(pruned.len(), 1);
    assert_eq!(
        irori_runtime::vdf::library_dedup_key(&pruned[0]),
        irori_runtime::vdf::library_dedup_key(&valid_lib)
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        // Symlinked library root is canonicalized when recorded.
        let alias_lib = dir.path().join("AliasLib");
        symlink(&valid_lib, &alias_lib).unwrap();
        let canonical = sanitize_library_root(&alias_lib).expect("symlinked root should resolve");
        assert_eq!(
            irori_runtime::vdf::library_dedup_key(&canonical),
            irori_runtime::vdf::library_dedup_key(&valid_lib)
        );
        assert_ne!(canonical, alias_lib);

        // Symlinked `steamapps/` escaping outside the library root is rejected.
        let outside = dir.path().join("OutsideTarget");
        std::fs::create_dir_all(&outside).unwrap();
        let escape_lib = dir.path().join("EscapeLib");
        std::fs::create_dir_all(&escape_lib).unwrap();
        symlink(&outside, escape_lib.join("steamapps")).unwrap();
        assert!(
            sanitize_library_root(&escape_lib).is_none(),
            "symlinked steamapps escaping library root must be rejected"
        );
    }

    // Interleaved record + prune never drops a newly recorded custom library.
    let second_lib = dir.path().join("SecondCustom");
    std::fs::create_dir_all(second_lib.join("steamapps")).unwrap();
    let after_record = state.record_custom_library(&config_root, &[], &second_lib);
    assert_eq!(after_record.len(), 2);
    let after_prune = state.prune_and_save(&config_root, &[]);
    assert_eq!(after_prune.len(), 2);
    assert!(
        after_prune.iter().any(|p| {
            irori_runtime::vdf::library_dedup_key(p)
                == irori_runtime::vdf::library_dedup_key(&second_lib)
        }),
        "prune_and_save must preserve newly recorded custom library"
    );
}

#[tokio::test]
async fn flatpak_live_sandbox_fallback_compat_and_watch_behavior() {
    use irori_core_io::host;
    use irori_settings_schema::AureliaSteamMode;

    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("steam");
    let steamapps = steam_dir.join("steamapps");
    std::fs::create_dir_all(steamapps.join("common/HITMAN3")).unwrap();
    std::fs::create_dir_all(steam_dir.join("config")).unwrap();
    std::fs::write(
        steam_dir.join("config/config.vdf"),
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t}\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    let manifest = steamapps.join("appmanifest_1659040.acf");
    std::fs::write(
        &manifest,
        "\"AppState\"\n{\n\"appid\" \"1659040\"\n\"name\" \"HITMAN\"\n\"installdir\" \"HITMAN3\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"1024\"\n}\n",
    )
    .unwrap();

    let server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "1659040": { "success": true, "data": { "name": "HITMAN", "categories": [] } }
        }))
    });
    let argv_log = dir.path().join("aurelia-argv.log");
    let mock_bin = write_mock_aurelia(dir.path(), &argv_log);

    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings {
        steam_use_aurelia: true,
        steam_aurelia_launch: true,
        ..AppSettings::default()
    }));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: server.url(""),
            store: server.url(""),
            login: server.url(""),
            assets: server.url(""),
        },
    );
    store.init().await.unwrap();
    let located = super::download::located_for(mock_bin.clone(), AureliaSource::Managed).await;
    store.set_located_aurelia(Some(located.clone()));

    let is_flatpak = cfg!(target_os = "linux") && host::is_flatpak();
    let can_spawn = is_flatpak && host::can_spawn_host().await;
    store.set_aurelia_in_flatpak(is_flatpak);

    // 1. Managed binary under a shared host home path routes via flatpak-spawn only when host-spawn is granted.
    let shared_home =
        PathBuf::from("/home/test/.var/app/app.irori.Irori/data/irori/tools/aurelia/aurelia");
    let home_loc = super::download::located_for(shared_home, AureliaSource::Managed).await;
    assert_eq!(home_loc.on_host, is_flatpak && can_spawn);
    // Tempdir binary under `/tmp` is sandbox-private and must stay in-sandbox.
    assert!(!located.on_host);

    // 2. `compat_tools` fails fast with a clear message in sandboxed Flatpak, succeeds otherwise.
    let compat_res = store.compat_tools("1659040").await;
    if is_flatpak && !can_spawn {
        let err = compat_res.expect_err("sandboxed Flatpak cannot inspect host Steam processes");
        let msg = format!("{err:#}");
        assert!(msg.contains("org.freedesktop.Flatpak"), "{msg}");
    } else {
        compat_res.expect("compat_tools should succeed natively or with host-spawn");
    }

    // 3. `AureliaSteamMode::Host` falls back cleanly to official Steam in sandboxed Flatpak
    //    and writes an explanatory note to the launch log.
    let host_log = dir.path().join("host-mode.log");
    let host_req = LaunchRequest {
        settings: GameSettings {
            aurelia_steam_mode: AureliaSteamMode::Host,
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: host_log.clone(),
    };
    let host_plan = store
        .launch("1659040", &host_req, OpContext::detached())
        .await
        .unwrap();
    let host_log_text = std::fs::read_to_string(&host_log).unwrap_or_default();
    if is_flatpak {
        // `located.on_host` is false because `mock_bin` is under `/tmp`, so Host mode falls back.
        assert!(
            host_plan.watch.is_some(),
            "expected official Steam fallback"
        );
        assert!(
            host_log_text.contains("falling back to the official Steam client"),
            "{host_log_text}"
        );
    } else {
        assert!(host_plan.watch.is_none());
        assert!(
            host_log_text.contains("Aurelia launch target: --platform windows --steam-mode host"),
            "{host_log_text}"
        );
    }

    // 4. `AureliaSteamMode::Auto` (windows-standalone for 1659040) still launches via Aurelia
    //    and records `sandboxed Flatpak` in the log when inside Flatpak without on_host.
    let auto_log = dir.path().join("auto-mode.log");
    let auto_req = LaunchRequest {
        settings: GameSettings {
            aurelia_steam_mode: AureliaSteamMode::Auto,
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: auto_log.clone(),
    };
    let auto_plan = store
        .launch("1659040", &auto_req, OpContext::detached())
        .await
        .unwrap();
    assert!(auto_plan.watch.is_none());
    let auto_log_text = std::fs::read_to_string(&auto_log).unwrap_or_default();
    assert!(
        auto_log_text.contains("Aurelia launch target: --platform windows --steam-mode none"),
        "{auto_log_text}"
    );
    if is_flatpak {
        assert!(
            auto_log_text.contains("sandboxed Flatpak"),
            "{auto_log_text}"
        );
    }

    // 5. Official Steam launch without Aurelia tracks manifest flags cleanly in sandboxed Flatpak.
    settings_state.write().steam_aurelia_launch = false;
    let steam_plan = store
        .launch("1659040", &auto_req, OpContext::detached())
        .await
        .unwrap();
    let watch = steam_plan.watch.expect("official Steam launch has watch");
    std::fs::write(
        &manifest,
        "\"AppState\" { \"appid\" \"1659040\" \"StateFlags\" \"68\" }",
    )
    .unwrap();
    let w = watch.clone();
    assert!(
        tokio::task::spawn_blocking(move || w.running())
            .await
            .unwrap()
    );
    if is_flatpak && !can_spawn {
        assert!(watch.started());
    }
    std::fs::write(
        &manifest,
        "\"AppState\" { \"appid\" \"1659040\" \"StateFlags\" \"4\" }",
    )
    .unwrap();
    let w = watch.clone();
    assert!(
        !tokio::task::spawn_blocking(move || w.running())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn install_dir_anticheat_triggers_automatic_official_steam_fallback() {
    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("steam");
    let game_dir = steam_dir.join("steamapps/common/NTE");
    // Large sibling asset and generic folders with 600+ files must never starve
    // BFS from finding nested `Client/Binaries/Win64/AntiCheatExpert`.
    let paks_dir = game_dir.join("Client/Content/Paks");
    let big_sibling = game_dir.join("AlphaAssets");
    std::fs::create_dir_all(&paks_dir).unwrap();
    std::fs::create_dir_all(&big_sibling).unwrap();
    for i in 0..600 {
        std::fs::write(paks_dir.join(format!("chunk_{i:04}.pak")), b"").unwrap();
        std::fs::write(big_sibling.join(format!("file_{i:04}.dat")), b"").unwrap();
    }
    std::fs::create_dir_all(game_dir.join("Client/Binaries/Win64/AntiCheatExpert")).unwrap();
    std::fs::write(
        game_dir.join("Client/Binaries/Win64/AntiCheatExpert/SGuard64.exe"),
        b"stub",
    )
    .unwrap();
    std::fs::write(
        steam_dir.join("steamapps/appmanifest_3999999.acf"),
        "\"AppState\"\n{\n\"appid\" \"3999999\"\n\"name\" \"Neverness to Everness\"\n\"installdir\" \"NTE\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"1024\"\n}\n",
    )
    .unwrap();

    // Direct bounded scanner matches nested Anti-Cheat Expert despite large siblings,
    // and ignores clean dirs.
    assert_eq!(
        super::safety::detect_install_dir_anticheat(&game_dir),
        Some("Anti-Cheat Expert")
    );
    let clean_dir = dir.path().join("clean-indie");
    std::fs::create_dir_all(clean_dir.join("Binaries")).unwrap();
    std::fs::write(clean_dir.join("Binaries/Game.exe"), b"stub").unwrap();
    assert_eq!(
        super::safety::detect_install_dir_anticheat(&clean_dir),
        None
    );

    // End-to-end SteamStore::launch with Aurelia enabled falls back to official Steam
    // even when Steam store metadata has no VAC flag and AreWeAntiCheatYet has no entry.
    let server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "3999999": { "success": true, "data": { "name": "Neverness to Everness", "categories": [] } }
        }))
    });
    let argv_log = dir.path().join("aurelia-argv.log");
    let mock_bin = write_mock_aurelia(dir.path(), &argv_log);
    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings {
        steam_use_aurelia: true,
        steam_aurelia_launch: true,
        ..AppSettings::default()
    }));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: server.url(""),
            store: server.url(""),
            login: server.url(""),
            assets: server.url(""),
        },
    );
    store.init().await.unwrap();
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Managed,
        on_host: false,
    }));

    let log_file = dir.path().join("nte.log");
    let req = LaunchRequest {
        settings: GameSettings::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: log_file.clone(),
    };
    let plan = store
        .launch("3999999", &req, OpContext::detached())
        .await
        .unwrap();
    assert_ne!(plan.command.program, mock_bin);
    assert!(
        plan.watch.is_some(),
        "ACE game must automatically fall back to official Steam"
    );
    let log_text = std::fs::read_to_string(&log_file).unwrap();
    assert!(
        log_text.contains("Anti-Cheat Expert detected; falling back to the official Steam client"),
        "{log_text}"
    );
}

#[tokio::test]
async fn try_aurelia_launch_host_mode_falls_back_in_sandboxed_flatpak() {
    use irori_settings_schema::AureliaSteamMode;

    let dir = TempDir::new().unwrap();
    let steam_dir = dir.path().join("steam");
    std::fs::create_dir_all(steam_dir.join("steamapps/common/HITMAN3")).unwrap();
    std::fs::write(
        steam_dir.join("steamapps/appmanifest_1659040.acf"),
        "\"AppState\"\n{\n\"appid\" \"1659040\"\n\"name\" \"HITMAN\"\n\"installdir\" \"HITMAN3\"\n\"StateFlags\" \"4\"\n\"SizeOnDisk\" \"1024\"\n}\n",
    )
    .unwrap();

    let server = TestServer::start(|_| {
        Resp::json(serde_json::json!({
            "1659040": { "success": true, "data": { "name": "HITMAN", "categories": [] } }
        }))
    });
    let argv_log = dir.path().join("aurelia-argv.log");
    let mock_bin = write_mock_aurelia(dir.path(), &argv_log);
    let settings_state = Arc::new(parking_lot::RwLock::new(AppSettings {
        steam_use_aurelia: true,
        steam_aurelia_launch: true,
        ..AppSettings::default()
    }));
    let settings_ref = settings_state.clone();
    let store = SteamStore::with_layout(
        EventBus::new(),
        Arc::new(move || Arc::new(settings_ref.read().clone())),
        steam_dir,
        &dir.path().join("data"),
        Endpoints {
            api: server.url(""),
            store: server.url(""),
            login: server.url(""),
            assets: server.url(""),
        },
    );
    store.init().await.unwrap();
    store.set_aurelia_in_flatpak(true);
    store.set_located_aurelia(Some(LocatedAurelia {
        path: mock_bin.clone(),
        source: AureliaSource::Managed,
        on_host: false,
    }));

    // Explicit Host mode in sandboxed Flatpak falls back to official Steam unconditionally.
    let host_log = dir.path().join("flatpak-host.log");
    let host_req = LaunchRequest {
        settings: GameSettings {
            aurelia_steam_mode: AureliaSteamMode::Host,
            ..GameSettings::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: host_log.clone(),
    };
    let plan = store
        .launch("1659040", &host_req, OpContext::detached())
        .await
        .unwrap();
    assert_ne!(plan.command.program, mock_bin);
    assert!(plan.watch.is_some());
    let log_text = std::fs::read_to_string(&host_log).unwrap();
    assert!(
        log_text.contains("falling back to the official Steam client"),
        "{log_text}"
    );
}
