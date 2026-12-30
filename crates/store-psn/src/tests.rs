use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use base64::Engine as _;
use irori_core::{EventBus, Runner, SessionExpired, Store};
use irori_psn_api::{Endpoints, REDIRECT_URI};
use irori_settings_schema::AppSettings;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::{Layout, PsnStore};

const SAMPLE_NPSSO: &str = "0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789AB-_12";

fn make_jwt(payload: &str) -> String {
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.sig",
        enc.encode(r#"{"alg":"RS256"}"#),
        enc.encode(payload)
    )
}

async fn spawn_server<F>(handler: F) -> String
where
    F: Fn(&str, &str) -> (u16, Vec<(String, String)>, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let header_end;
                loop {
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = pos + 4;
                        break;
                    }
                }
                let head_str = String::from_utf8_lossy(&raw[..header_end - 4]).into_owned();
                let first_line = head_str.lines().next().unwrap_or("");
                let path = first_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                let content_len = head_str
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while raw.len() - header_end < content_len {
                    let Ok(n) = stream.read(&mut buf).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let body = String::from_utf8_lossy(
                    &raw[header_end..raw.len().min(header_end + content_len)],
                );
                let (status, headers, resp_body) = handler(&path, &body);
                let mut resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp_body.len()
                );
                for (k, v) in headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.write_all(resp_body.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

fn make_store(tmp: &tempfile::TempDir, base: &str, enabled: Arc<AtomicBool>) -> Arc<PsnStore> {
    let layout = Layout {
        config: tmp.path().join("config"),
        cache: tmp.path().join("cache"),
    };
    let settings = Arc::new(move || {
        Arc::new(AppSettings {
            psn: enabled.load(Ordering::Relaxed),
            ..Default::default()
        })
    });
    PsnStore::with_layout(EventBus::new(), settings, layout, Endpoints::all_at(base))
}

#[tokio::test]
async fn login_refresh_playtime_persistence_and_toggle_work_offline() {
    let jwt = make_jwt(r#"{"account_id":"987654","online_id":"KratosPSN"}"#);
    let jwt_for_server = jwt.clone();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    let base = spawn_server(move |path, _body| {
        hits_clone.fetch_add(1, Ordering::Relaxed);
        if path.starts_with("/api/authz/v3/oauth/authorize") {
            (
                302,
                vec![(
                    "Location".into(),
                    format!("{REDIRECT_URI}?code=code_ok_1"),
                )],
                String::new(),
            )
        } else if path == "/api/authz/v3/oauth/token" {
            (
                200,
                vec![("Content-Type".into(), "application/json".into())],
                format!(
                    r#"{{"access_token":"{jwt_for_server}","refresh_token":"ref_1","expires_in":3600}}"#
                ),
            )
        } else if path.starts_with("/api/gamelist/v2/users/me/titles") {
            (
                200,
                vec![("Content-Type".into(), "application/json".into())],
                r#"{
                    "titles": [
                        {
                            "titleId": "PPSA08329_00",
                            "name": "God of War Ragnarök",
                            "imageUrl": "https://image.api.playstation.com/gowr.png",
                            "category": "ps5_native_game",
                            "playCount": 27,
                            "firstPlayedDateTime": "2023-01-05T10:00:00Z",
                            "lastPlayedDateTime": "2025-03-01T21:15:00Z",
                            "playDuration": "PT42H30M0S"
                        }
                    ],
                    "nextOffset": null,
                    "totalItemCount": 1
                }"#
                .into(),
            )
        } else {
            (404, vec![], "{}".into())
        }
    })
    .await;

    let tmp = tempfile::tempdir().unwrap();
    let enabled = Arc::new(AtomicBool::new(false));
    let store = make_store(&tmp, &base, enabled.clone());

    // Disabled by default: init and refresh make zero network calls.
    store.init().await.unwrap();
    store.refresh(false).await.unwrap();
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert!(store.user().is_none());
    assert!(store.games().is_empty());

    // Enable PSN, sign in with JSON payload, and refresh library.
    enabled.store(true, Ordering::Relaxed);
    let user = store
        .login(&format!(r#"{{"npsso":"{SAMPLE_NPSSO}"}}"#))
        .await
        .unwrap();
    assert_eq!(user.account_id, "987654");
    assert_eq!(user.display_name, "KratosPSN");

    store.refresh(false).await.unwrap();
    let games = store.games();
    assert_eq!(games.len(), 1);
    let game = &games[0];
    assert_eq!(game.runner(), Runner::Psn);
    assert_eq!(game.app_name, "PPSA08329_00");
    assert_eq!(game.title, "God of War Ragnarök");
    assert!(!game.is_installed);
    assert!(!game.installable);
    assert_eq!(game.tags, vec!["PS5"]);

    let playtime = store.remote_playtime().await.unwrap();
    assert_eq!(playtime.get("PPSA08329_00"), Some(&(42 * 60 + 30)));
    let last_played = store.remote_last_played().await.unwrap();
    assert_eq!(
        last_played.get("PPSA08329_00").map(String::as_str),
        Some("2025-03-01T21:15:00Z")
    );
    assert_eq!(store.remote_play_count("PPSA08329_00"), Some(27));

    // Read-only operations refuse cleanly.
    assert!(
        store
            .install(
                "PPSA08329_00",
                &Default::default(),
                irori_settings_schema::OpContext::detached()
            )
            .await
            .is_err()
    );
    let launch_req = irori_settings_schema::LaunchRequest {
        settings: Default::default(),
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: tmp.path().join("launch.log"),
    };
    assert!(
        store
            .launch(
                "PPSA08329_00",
                &launch_req,
                irori_settings_schema::OpContext::detached()
            )
            .await
            .is_err()
    );

    // Reloading from disk restores auth + cached library with zero network calls.
    let before_reload = hits.load(Ordering::Relaxed);
    let reloaded = make_store(&tmp, &base, enabled.clone());
    reloaded.init().await.unwrap();
    assert_eq!(hits.load(Ordering::Relaxed), before_reload);
    assert_eq!(reloaded.user().unwrap().display_name, "KratosPSN");
    assert_eq!(reloaded.games().len(), 1);
    assert_eq!(reloaded.remote_play_count("PPSA08329_00"), Some(27));

    // Disabling hides user and games live without wiping disk state.
    enabled.store(false, Ordering::Relaxed);
    assert!(reloaded.user().is_none());
    assert!(reloaded.games().is_empty());
    assert_eq!(reloaded.remote_play_count("PPSA08329_00"), None);

    // Logout removes persisted files and clears state.
    enabled.store(true, Ordering::Relaxed);
    reloaded.logout().await.unwrap();
    assert!(reloaded.user().is_none());
    assert!(reloaded.games().is_empty());
    assert!(!tmp.path().join("config/auth.json").exists());
    assert!(!tmp.path().join("cache/library.json").exists());
}

#[tokio::test]
async fn expired_refresh_token_maps_to_session_expired() {
    let base = spawn_server(|path, body| {
        if path.starts_with("/api/authz/v3/oauth/authorize") {
            (
                302,
                vec![("Location".into(), format!("{REDIRECT_URI}?code=c1"))],
                String::new(),
            )
        } else if path == "/api/authz/v3/oauth/token" && body.contains("authorization_code") {
            (
                200,
                vec![("Content-Type".into(), "application/json".into())],
                r#"{"access_token":"tok1","refresh_token":"ref1","expires_in":0}"#.into(),
            )
        } else if path == "/api/authz/v3/oauth/token" && body.contains("refresh_token") {
            (
                401,
                vec![("Content-Type".into(), "application/json".into())],
                r#"{"error":"invalid_grant","error_description":"token revoked"}"#.into(),
            )
        } else {
            (401, vec![], "{}".into())
        }
    })
    .await;

    let tmp = tempfile::tempdir().unwrap();
    let enabled = Arc::new(AtomicBool::new(true));
    let store = make_store(&tmp, &base, enabled);
    store.login(SAMPLE_NPSSO).await.unwrap();

    let err = store.refresh(false).await.unwrap_err();
    let expired = SessionExpired::of(&err).expect("should surface SessionExpired");
    assert_eq!(expired.runner, Runner::Psn);
}
