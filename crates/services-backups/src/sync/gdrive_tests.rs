//! Offline unit and integration tests for Google Drive sync storage, caching,
//! sign-out generation guards, and `TestServer` round-trips.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_core::{Runner, SessionExpired};
use irori_core_io::net::WorkingOffline;
use irori_depot::test_server::{Req, Resp, TestServer};
use irori_services::{Backend, sessions};
use irori_settings_schema::SyncMode;
use parking_lot::Mutex;

use super::*;
use crate::BackupsServiceExt as _;
use crate::sync::merge::Reg;
use crate::sync::{DeviceFile, FORMAT, SYNC_TEST_LOCK, Shared, SyncDevice, VERSION, state_file};
use crate::tests::isolate_paths;

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

#[derive(Clone)]
struct MockItem {
    id: String,
    name: String,
    parent: String,
    mime_type: String,
    data: Vec<u8>,
}

struct MockDriveState {
    next_id: usize,
    items: HashMap<String, MockItem>,
    expected_token: String,
    refresh_calls: usize,
    revoked_tokens: Vec<String>,
}

impl MockDriveState {
    fn new(token: &str) -> Self {
        Self {
            next_id: 1,
            items: HashMap::new(),
            expected_token: token.into(),
            refresh_calls: 0,
            revoked_tokens: Vec::new(),
        }
    }

    fn add_item(&mut self, parent: &str, name: &str, mime_type: &str, data: Vec<u8>) -> String {
        let id = format!("id_{}", self.next_id);
        self.next_id += 1;
        self.items.insert(
            id.clone(),
            MockItem {
                id: id.clone(),
                name: name.into(),
                parent: parent.into(),
                mime_type: mime_type.into(),
                data,
            },
        );
        id
    }
}

fn decode_query_param(path: &str, key: &str) -> Option<String> {
    let query = path.split_once('?')?.1;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_q_clauses(q: &str) -> (Option<String>, Option<String>, Option<bool>) {
    let parent = q.split("' in parents").next().and_then(|before| {
        let pos = before.rfind('\'')?;
        Some(before.get(pos + 1..)?.to_string())
    });
    let name = q.split("name = '").nth(1).map(|rest| {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '\'' {
                break;
            } else {
                out.push(c);
            }
        }
        out
    });
    let is_dir = if q.contains(&format!("mimeType = '{FOLDER_MIME}'")) {
        Some(true)
    } else if q.contains(&format!("mimeType != '{FOLDER_MIME}'")) {
        Some(false)
    } else {
        None
    };
    (parent, name, is_dir)
}

fn parse_multipart(req: &Req) -> (serde_json::Value, Vec<u8>) {
    let ct = req.header("content-type").unwrap();
    let boundary = ct.split("boundary=").nth(1).unwrap().trim();
    let sep = format!("--{boundary}").into_bytes();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < req.body.len() {
        if req.body[i..].starts_with(&sep) {
            i += sep.len();
            if req.body[i..].starts_with(b"--") {
                break;
            }
            if req.body[i..].starts_with(b"\r\n") {
                i += 2;
            }
            let start = i;
            while i < req.body.len() && !req.body[i..].starts_with(&sep) {
                i += 1;
            }
            let part = req.body[start..i]
                .strip_suffix(b"\r\n")
                .unwrap_or(&req.body[start..i]);
            parts.push(part);
        } else {
            i += 1;
        }
    }
    fn body_of(part: &[u8]) -> &[u8] {
        let pos = part.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        &part[pos + 4..]
    }
    let meta: serde_json::Value = serde_json::from_slice(body_of(parts[0])).unwrap();
    let data = body_of(parts[1]).to_vec();
    (meta, data)
}

fn handle_mock_drive(req: &Req, state: &Arc<Mutex<MockDriveState>>) -> Resp {
    if req.path == "/oauth/token" && req.method == "POST" {
        let mut st = state.lock();
        st.refresh_calls += 1;
        let tok = format!("refreshed-tok-{}", st.refresh_calls);
        st.expected_token = tok.clone();
        return Resp::json(serde_json::json!({
            "access_token": tok,
            "expires_in": 3600,
        }));
    }
    if req.path == "/oauth/revoke" && req.method == "POST" {
        let body = String::from_utf8_lossy(&req.body);
        if let Some(tok) = body.strip_prefix("token=") {
            state.lock().revoked_tokens.push(percent_decode(tok));
        }
        return Resp::status(200);
    }

    let expected = format!("Bearer {}", state.lock().expected_token);
    if req.header("authorization") != Some(expected.as_str()) {
        return Resp::status(401);
    }

    let path_only = req.path.split('?').next().unwrap_or("");
    if req.method == "GET" && path_only == "/drive/v3/files" {
        let q = decode_query_param(&req.path, "q").unwrap_or_default();
        let (parent, name, is_dir) = parse_q_clauses(&q);
        let st = state.lock();
        let files: Vec<serde_json::Value> = st
            .items
            .values()
            .filter(|item| parent.as_deref().is_none_or(|p| item.parent == p))
            .filter(|item| name.as_deref().is_none_or(|n| item.name == n))
            .filter(|item| is_dir.is_none_or(|want| (item.mime_type == FOLDER_MIME) == want))
            .map(|item| {
                serde_json::json!({
                    "id": item.id,
                    "name": item.name,
                    "mimeType": item.mime_type,
                })
            })
            .collect();
        return Resp::json(serde_json::json!({ "files": files }));
    }

    if req.method == "POST" && path_only == "/drive/v3/files" {
        let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let name = meta["name"].as_str().unwrap();
        let mime = meta["mimeType"].as_str().unwrap();
        let parent = meta["parents"][0].as_str().unwrap_or("root");
        let id = state.lock().add_item(parent, name, mime, Vec::new());
        return Resp::json(serde_json::json!({ "id": id, "name": name, "mimeType": mime }));
    }

    if req.method == "GET"
        && let Some(id) = path_only.strip_prefix("/drive/v3/files/")
        && decode_query_param(&req.path, "alt").as_deref() == Some("media")
    {
        return match state.lock().items.get(id) {
            Some(item) => Resp {
                status: 200,
                headers: vec![("Content-Type".into(), "application/json".into())],
                body: item.data.clone(),
                ..Default::default()
            },
            None => Resp::status(404),
        };
    }

    if req.method == "POST" && path_only == "/upload/drive/v3/files" {
        let (meta, data) = parse_multipart(req);
        let name = meta["name"].as_str().unwrap();
        let parent = meta["parents"][0].as_str().unwrap_or("root");
        let id = state
            .lock()
            .add_item(parent, name, "application/json", data);
        return Resp::json(serde_json::json!({ "id": id }));
    }

    if req.method == "PATCH"
        && let Some(id) = path_only.strip_prefix("/upload/drive/v3/files/")
    {
        let mut st = state.lock();
        if let Some(item) = st.items.get_mut(id) {
            item.data = req.body.clone();
            return Resp::json(serde_json::json!({ "id": id }));
        }
        return Resp::status(404);
    }

    Resp::status(404)
}

fn endpoints_for(server: &TestServer) -> GDriveEndpoints {
    let base = server.base();
    GDriveEndpoints {
        auth_url: format!("{base}/oauth/auth"),
        token_url: format!("{base}/oauth/token"),
        api_base: format!("{base}/drive/v3"),
        upload_base: format!("{base}/upload/drive/v3"),
        revoke_url: format!("{base}/oauth/revoke"),
    }
}

#[test]
fn byok_oauth_and_credentials_roundtrip_via_secrets() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    remove_secret_file(&gdrive_creds_file()).unwrap();
    remove_secret_file(&gdrive_oauth_file()).unwrap();

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    assert_eq!(b.gdrive_account(), None);
    assert!(!b.gdrive_has_custom_oauth());
    assert_eq!(b.gdrive_custom_client_id(), None);
    assert_eq!(b.gdrive_oauth_configured(), b.gdrive_has_builtin_oauth());

    assert!(
        b.set_gdrive_oauth_app(Some(GDriveOAuthApp::default()))
            .is_err()
    );

    let app = GDriveOAuthApp {
        client_id: "  byok-client.apps.googleusercontent.com  ".into(),
        client_secret: "  byok-secret  ".into(),
    };
    b.set_gdrive_oauth_app(Some(app)).unwrap();
    assert!(b.gdrive_has_custom_oauth());
    assert!(b.gdrive_oauth_configured());
    assert_eq!(
        b.gdrive_custom_client_id().as_deref(),
        Some("byok-client.apps.googleusercontent.com")
    );
    let resolved = resolve_gdrive_oauth_app().unwrap();
    assert_eq!(resolved.client_id, "byok-client.apps.googleusercontent.com");
    assert_eq!(resolved.client_secret, "byok-secret");

    let creds = GDriveCredentials {
        access_token: "acc-1".into(),
        refresh_token: "ref-1".into(),
        expires_at_unix: 9_999_999_999,
        account_email: "player@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &creds).unwrap();
    assert_eq!(b.gdrive_account().as_deref(), Some("player@example.com"));

    for folder in ["", "Deck", "Irori sync/Deck", " /Deck/Sub/ "] {
        b.settings
            .update_app(|a| a.sync.gdrive_folder = folder.into());
        let target = Svc(b.clone()).build_gdrive_target().unwrap();
        assert_eq!(target.key(), Svc(b.clone()).gdrive_target_key(folder));
    }

    b.sign_out_gdrive().unwrap();
    assert_eq!(b.gdrive_account(), None);
    assert!(!gdrive_creds_file().exists());

    b.set_gdrive_oauth_app(None).unwrap();
    assert!(!b.gdrive_has_custom_oauth());
    assert_eq!(b.gdrive_custom_client_id(), None);
    assert!(!gdrive_oauth_file().exists());
}

#[test]
fn google_drive_respects_offline_mode_and_maps_session_expired() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    assert!(!crate::sync::syncs_now(SyncMode::GoogleDrive, true));
    assert!(crate::sync::syncs_now(SyncMode::GoogleDrive, false));

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    b.settings.update_app(|a| {
        a.sync.mode = SyncMode::GoogleDrive;
    });
    b.set_working_offline(true);

    let sync_err = b.runtime().block_on(b.sync_now()).unwrap_err();
    assert!(sync_err.downcast_ref::<WorkingOffline>().is_some());

    let sign_in_err = b
        .runtime()
        .block_on(b.sign_in_gdrive(CancellationToken::new()))
        .unwrap_err();
    assert!(sign_in_err.downcast_ref::<WorkingOffline>().is_some());

    b.set_working_offline(false);
    b.settings.update_app(|a| a.sync.mode = SyncMode::Off);

    let expired = anyhow::Error::new(SessionExpired::new(Runner::Sideload, "invalid_grant"));
    let mapped = map_sync_error(expired);
    assert!(SessionExpired::of(&mapped).is_some());
    assert!(format!("{mapped:#}").contains("Settings > Sync"));

    let other = map_sync_error(anyhow::anyhow!("temporary network error"));
    assert!(SessionExpired::of(&other).is_none());
    assert_eq!(format!("{other:#}"), "temporary network error");
}

#[test]
fn offline_sync_roundtrip_and_token_refresh_persistence() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    remove_secret_file(&gdrive_creds_file()).unwrap();
    remove_secret_file(&gdrive_oauth_file()).unwrap();
    let _ = std::fs::remove_file(state_file());
    let _ = sessions::replace_all(&[]);

    let state = Arc::new(Mutex::new(MockDriveState::new("initial-stale-tok")));
    {
        let mut st = state.lock();
        let root_id = st.add_item("root", DIR, FOLDER_MIME, Vec::new());
        let sub_id = st.add_item(&root_id, "Deck", FOLDER_MIME, Vec::new());
        let mut shared = Shared::default();
        shared.registers.favourites.insert(
            "gog:gdrive-roundtrip".into(),
            Reg {
                value: true,
                at: 1_790_000_000_000,
                by: "deck".into(),
                over: 0,
            },
        );
        let remote = DeviceFile {
            format: FORMAT.into(),
            version: VERSION,
            device: SyncDevice {
                id: "deck".into(),
                name: "Steam Deck".into(),
                os: "linux".into(),
                irori_version: "1.6.8".into(),
                updated: "2026-12-01T10:00:00Z".into(),
            },
            shared,
            sideloads: Vec::new(),
        };
        st.add_item(
            &sub_id,
            "deck.json",
            "application/json",
            serde_json::to_vec(&remote).unwrap(),
        );
    }

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let _rt_guard = b.runtime().enter();
    let server = TestServer::start({
        let state = Arc::clone(&state);
        move |req| handle_mock_drive(req, &state)
    });
    let endpoints = endpoints_for(&server);

    let app = GDriveOAuthApp {
        client_id: "test-client.apps.googleusercontent.com".into(),
        client_secret: "test-secret".into(),
    };
    let expired_creds = GDriveCredentials {
        access_token: "expired-tok".into(),
        refresh_token: "valid-refresh-tok".into(),
        expires_at_unix: 1,
        account_email: "alice@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &expired_creds).unwrap();

    b.settings.update_app(|a| {
        a.sync.device_name = "Workstation".into();
        a.sync.gdrive_folder = "Deck".into();
    });

    let target = Target::GoogleDrive(GoogleDrive::with_endpoints(
        endpoints.clone(),
        app,
        expired_creds,
        "Deck".into(),
        Some(make_persist_cb(
            gdrive_creds_file(),
            current_auth_generation(),
        )),
    ));

    let report = b
        .runtime()
        .block_on(Svc(b.clone()).sync_with_target(target.clone()))
        .unwrap();
    assert_eq!(report.error, None);
    assert_eq!(report.devices.len(), 1);
    assert_eq!(report.devices[0].name, "Steam Deck");
    assert!(
        b.userdata
            .snapshot()
            .favourites
            .contains("gog:gdrive-roundtrip")
    );

    assert_eq!(state.lock().refresh_calls, 1);
    let persisted: GDriveCredentials = irori_secrets::read_json(&gdrive_creds_file())
        .unwrap()
        .unwrap();
    assert_eq!(persisted.access_token, "refreshed-tok-1");
    assert_eq!(persisted.refresh_token, "valid-refresh-tok");

    let own = format!("{}.json", b.sync_status().device_id);
    let listed = b.runtime().block_on(target.list()).unwrap();
    assert!(listed.contains(&"deck.json".to_string()));
    assert!(listed.contains(&own));

    let own_bytes = b.runtime().block_on(target.read(&own)).unwrap();
    let own_file: DeviceFile = serde_json::from_slice(&own_bytes).unwrap();
    assert_eq!(own_file.device.name, "Workstation");
    assert!(own_file.shared.registers.favourites["gog:gdrive-roundtrip"].value);

    Svc(b.clone())
        .sign_out_gdrive_inner(Some(endpoints))
        .unwrap();
    assert!(!gdrive_creds_file().exists());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && state.lock().revoked_tokens.is_empty() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(state.lock().revoked_tokens, vec!["valid-refresh-tok"]);
}

#[test]
fn gdrive_target_key_uses_memory_cache_without_disk_io() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    set_cached_gdrive_account(None);
    remove_secret_file(&gdrive_creds_file()).unwrap();

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let creds = GDriveCredentials {
        access_token: "acc".into(),
        refresh_token: "ref".into(),
        expires_at_unix: 9_999_999_999,
        account_email: "cached@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &creds).unwrap();
    assert_eq!(b.gdrive_account().as_deref(), Some("cached@example.com"));

    // Remove the file directly without calling sign_out_gdrive: a cached
    // target-key lookup must not touch disk and still returns the cached email.
    remove_secret_file(&gdrive_creds_file()).unwrap();
    assert_eq!(
        Svc(b.clone()).gdrive_target_key("Deck"),
        "gdrive:cached@example.com:Irori sync/Deck"
    );

    // An off-thread reload observes the missing file and clears the cache.
    assert_eq!(b.gdrive_account(), None);
    assert_eq!(
        Svc(b.clone()).gdrive_target_key("Deck"),
        "gdrive::Irori sync/Deck"
    );
}

#[test]
fn stale_persist_cb_does_not_resurrect_or_overwrite_after_sign_out() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    remove_secret_file(&gdrive_creds_file()).unwrap();

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let initial = GDriveCredentials {
        access_token: "old-acc".into(),
        refresh_token: "old-ref".into(),
        expires_at_unix: 100,
        account_email: "first@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &initial).unwrap();
    let stale_cb = make_persist_cb(gdrive_creds_file(), current_auth_generation());

    // Sign out bumps the generation and deletes gdrive.json.
    b.sign_out_gdrive().unwrap();
    assert!(!gdrive_creds_file().exists());

    let refreshed_old = GDriveCredentials {
        access_token: "resurrected-acc".into(),
        ..initial
    };
    stale_cb(&refreshed_old).unwrap();
    assert!(!gdrive_creds_file().exists());
    assert_eq!(b.gdrive_account(), None);

    // Even after a new sign-in recreates gdrive.json, the stale callback
    // from the prior generation must not overwrite the new account.
    let newer = GDriveCredentials {
        access_token: "new-acc".into(),
        refresh_token: "new-ref".into(),
        expires_at_unix: 9_999_999_999,
        account_email: "second@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &newer).unwrap();
    stale_cb(&refreshed_old).unwrap();
    let on_disk: GDriveCredentials = irori_secrets::read_json(&gdrive_creds_file())
        .unwrap()
        .unwrap();
    assert_eq!(on_disk.account_email, "second@example.com");
    assert_eq!(on_disk.access_token, "new-acc");
    b.sign_out_gdrive().unwrap();
}

#[test]
fn ensure_gdrive_account_cached_warms_once_only_in_google_drive_mode() {
    let _guard = SYNC_TEST_LOCK.lock();
    isolate_paths();
    remove_secret_file(&gdrive_creds_file()).unwrap();
    reset_gdrive_account_cache_for_test();

    let b = Backend::start_for_tests(|_, _| vec![]).unwrap();
    let creds = GDriveCredentials {
        access_token: "acc".into(),
        refresh_token: "ref".into(),
        expires_at_unix: 9_999_999_999,
        account_email: "cold@example.com".into(),
    };
    irori_secrets::write_json(&gdrive_creds_file(), &creds).unwrap();

    // SyncMode::Off must not touch gdrive.json or mark the cache initialized.
    b.settings.update_app(|a| a.sync.mode = SyncMode::Off);
    b.runtime()
        .block_on(Svc(b.clone()).ensure_gdrive_account_cached());
    assert_eq!(
        Svc(b.clone()).gdrive_target_key("Deck"),
        "gdrive::Irori sync/Deck"
    );

    // Switching to GoogleDrive warms the cache once off-thread.
    b.settings
        .update_app(|a| a.sync.mode = SyncMode::GoogleDrive);
    b.runtime()
        .block_on(Svc(b.clone()).ensure_gdrive_account_cached());
    assert_eq!(
        Svc(b.clone()).gdrive_target_key("Deck"),
        "gdrive:cold@example.com:Irori sync/Deck"
    );

    // Removing the file on disk does not re-read once the init flag is set.
    remove_secret_file(&gdrive_creds_file()).unwrap();
    b.runtime()
        .block_on(Svc(b.clone()).ensure_gdrive_account_cached());
    assert_eq!(
        Svc(b.clone()).gdrive_target_key("Deck"),
        "gdrive:cold@example.com:Irori sync/Deck"
    );

    b.settings.update_app(|a| a.sync.mode = SyncMode::Off);
    b.sign_out_gdrive().unwrap();
}
