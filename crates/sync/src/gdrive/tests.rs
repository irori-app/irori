use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use irori_core::process::CancellationToken;
use irori_core::{SessionExpired, SyncMode, SyncPrefs};
use irori_depot::test_server::{Req, Resp, TestServer};
use parking_lot::Mutex;
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::auth::{generate_pkce_s256, now_unix, pkce_from_bytes};
use super::*;
use crate::target::{RemoteEntry, Target};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

fn test_app() -> GDriveOAuthApp {
    GDriveOAuthApp {
        client_id: "test-client-id.apps.googleusercontent.com".into(),
        client_secret: "super-secret-client-value".into(),
    }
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

fn valid_creds(token: &str) -> GDriveCredentials {
    GDriveCredentials {
        access_token: token.into(),
        refresh_token: "secret-refresh-tok".into(),
        expires_at_unix: now_unix() + 3600,
        account_email: "alice@example.com".into(),
    }
}

fn parse_form(body: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(body)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn query_map(path: &str) -> HashMap<String, String> {
    let parsed = url::Url::parse(&format!("http://127.0.0.1{path}")).unwrap();
    parsed.query_pairs().into_owned().collect()
}

#[derive(Clone)]
struct MockItem {
    id: String,
    name: String,
    parent: String,
    mime_type: String,
    data: Vec<u8>,
}

struct PendingResumable {
    parent: String,
    name: String,
    existing_id: Option<String>,
    total_len: u64,
    buf: Vec<u8>,
}

struct MockDriveState {
    next_id: usize,
    items: HashMap<String, MockItem>,
    uploads: HashMap<String, PendingResumable>,
    expected_token: String,
    refresh_calls: usize,
    page_size_override: Option<usize>,
}

impl MockDriveState {
    fn new(expected_token: &str) -> Self {
        Self {
            next_id: 1,
            items: HashMap::new(),
            uploads: HashMap::new(),
            expected_token: expected_token.into(),
            refresh_calls: 0,
            page_size_override: None,
        }
    }

    fn alloc_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}_{}", self.next_id);
        self.next_id += 1;
        id
    }

    fn find_by_name(&self, parent: &str, name: &str) -> Option<String> {
        self.items
            .values()
            .find(|i| i.parent == parent && i.name == name)
            .map(|i| i.id.clone())
    }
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
    let mut parts: Vec<&[u8]> = Vec::new();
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
    fn split_part(part: &[u8]) -> &[u8] {
        let pos = part.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        &part[pos + 4..]
    }
    let meta: serde_json::Value = serde_json::from_slice(split_part(parts[0])).unwrap();
    let data = split_part(parts[1]).to_vec();
    (meta, data)
}

fn start_mock_drive(state: Arc<Mutex<MockDriveState>>) -> TestServer {
    TestServer::start(move |req| handle_mock_drive(req, &state))
}

fn handle_mock_drive(req: &Req, state: &Arc<Mutex<MockDriveState>>) -> Resp {
    if req.path == "/oauth/token" && req.method == "POST" {
        let mut st = state.lock();
        st.refresh_calls += 1;
        let tok = format!("refreshed_tok_{}", st.refresh_calls);
        st.expected_token = tok.clone();
        return Resp::json(serde_json::json!({
            "access_token": tok,
            "expires_in": 3600,
        }));
    }

    let expected_auth = format!("Bearer {}", state.lock().expected_token);
    if req.header("authorization") != Some(expected_auth.as_str()) {
        return Resp::status(401);
    }

    let path_only = req.path.split('?').next().unwrap_or("");
    let q = query_map(&req.path);

    if req.method == "GET" && path_only == "/drive/v3/files" {
        let st = state.lock();
        let query = q.get("q").map(String::as_str).unwrap_or("");
        assert!(
            query.contains("trashed = false"),
            "every files.list query must filter trashed = false: {query}"
        );
        let (parent, name_filter, dir_filter) = parse_q_clauses(query);
        let parent_id = parent.unwrap_or_default();
        if parent_id != "root" && !st.items.contains_key(&parent_id) {
            return Resp::status(404);
        }
        let mut matches: Vec<&MockItem> = st
            .items
            .values()
            .filter(|i| i.parent == parent_id)
            .filter(|i| name_filter.as_deref().is_none_or(|n| i.name == n))
            .filter(|i| match dir_filter {
                Some(true) => i.mime_type == FOLDER_MIME,
                Some(false) => i.mime_type != FOLDER_MIME,
                None => true,
            })
            .collect();
        matches.sort_by(|a, b| a.id.cmp(&b.id));

        let offset: usize = q
            .get("pageToken")
            .and_then(|t| t.strip_prefix("p"))
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let page_size = st.page_size_override.unwrap_or(1000);
        let slice_end = (offset + page_size).min(matches.len());
        let files: Vec<serde_json::Value> = matches[offset..slice_end]
            .iter()
            .map(|i| {
                serde_json::json!({
                    "id": i.id,
                    "name": i.name,
                    "mimeType": i.mime_type,
                })
            })
            .collect();
        let next = (slice_end < matches.len()).then(|| format!("p{slice_end}"));
        let mut body = serde_json::json!({ "files": files });
        if let Some(tok) = next {
            body["nextPageToken"] = serde_json::Value::String(tok);
        }
        return Resp::json(body);
    }

    if req.method == "POST" && path_only == "/drive/v3/files" {
        let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let parent = meta["parents"][0].as_str().unwrap().to_string();
        let mut st = state.lock();
        if parent != "root" && !st.items.contains_key(&parent) {
            return Resp::status(404);
        }
        let id = st.alloc_id("dir");
        st.items.insert(
            id.clone(),
            MockItem {
                id: id.clone(),
                name: meta["name"].as_str().unwrap().to_string(),
                parent,
                mime_type: meta["mimeType"].as_str().unwrap_or("").to_string(),
                data: Vec::new(),
            },
        );
        return Resp::json(serde_json::json!({ "id": id }));
    }

    if req.method == "POST"
        && path_only == "/upload/drive/v3/files"
        && q.get("uploadType").map(String::as_str) == Some("multipart")
    {
        let (meta, data) = parse_multipart(req);
        let parent = meta["parents"][0].as_str().unwrap().to_string();
        let mut st = state.lock();
        if parent != "root" && !st.items.contains_key(&parent) {
            return Resp::status(404);
        }
        let id = st.alloc_id("file");
        st.items.insert(
            id.clone(),
            MockItem {
                id: id.clone(),
                name: meta["name"].as_str().unwrap().to_string(),
                parent,
                mime_type: "application/json".into(),
                data,
            },
        );
        return Resp::json(serde_json::json!({ "id": id }));
    }

    if req.method == "PATCH"
        && let Some(file_id) = path_only.strip_prefix("/upload/drive/v3/files/")
        && q.get("uploadType").map(String::as_str) == Some("media")
    {
        let mut st = state.lock();
        let Some(item) = st.items.get_mut(file_id) else {
            return Resp::status(404);
        };
        item.data = req.body.clone();
        return Resp::json(serde_json::json!({ "id": file_id }));
    }

    if (req.method == "POST" || req.method == "PATCH")
        && path_only.starts_with("/upload/drive/v3/files")
        && q.get("uploadType").map(String::as_str) == Some("resumable")
    {
        let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        let total_len: u64 = req
            .header("x-upload-content-length")
            .unwrap()
            .parse()
            .unwrap();
        let mut st = state.lock();
        let (parent, name, existing_id) = if req.method == "PATCH" {
            let file_id = path_only.strip_prefix("/upload/drive/v3/files/").unwrap();
            let Some(existing) = st.items.get(file_id) else {
                return Resp::status(404);
            };
            (
                existing.parent.clone(),
                existing.name.clone(),
                Some(file_id.to_string()),
            )
        } else {
            let parent = meta["parents"][0].as_str().unwrap().to_string();
            if parent != "root" && !st.items.contains_key(&parent) {
                return Resp::status(404);
            }
            (parent, meta["name"].as_str().unwrap().to_string(), None)
        };
        let session_id = st.alloc_id("sess");
        st.uploads.insert(
            session_id.clone(),
            PendingResumable {
                parent,
                name,
                existing_id,
                total_len,
                buf: Vec::new(),
            },
        );
        return Resp {
            status: 200,
            headers: vec![("Location".into(), format!("/resumable/{session_id}"))],
            ..Default::default()
        };
    }

    if req.method == "PUT"
        && let Some(session_id) = path_only.strip_prefix("/resumable/")
    {
        let mut st = state.lock();
        let Some(sess) = st.uploads.get_mut(session_id) else {
            return Resp::status(404);
        };
        sess.buf.extend_from_slice(&req.body);
        if (sess.buf.len() as u64) < sess.total_len {
            return Resp {
                status: 308,
                headers: vec![(
                    "Range".into(),
                    format!("bytes=0-{}", sess.buf.len().saturating_sub(1)),
                )],
                ..Default::default()
            };
        }
        let done = st.uploads.remove(session_id).unwrap();
        let id = if let Some(existing) = done.existing_id {
            if let Some(item) = st.items.get_mut(&existing) {
                item.data = done.buf;
            }
            existing
        } else {
            let id = st.alloc_id("file");
            st.items.insert(
                id.clone(),
                MockItem {
                    id: id.clone(),
                    name: done.name,
                    parent: done.parent,
                    mime_type: "application/octet-stream".into(),
                    data: done.buf,
                },
            );
            id
        };
        return Resp::json(serde_json::json!({ "id": id }));
    }

    if req.method == "GET"
        && let Some(file_id) = path_only.strip_prefix("/drive/v3/files/")
        && q.get("alt").map(String::as_str) == Some("media")
    {
        let st = state.lock();
        let Some(item) = st.items.get(file_id) else {
            return Resp::status(404);
        };
        return Resp {
            status: 200,
            body: item.data.clone(),
            ..Default::default()
        };
    }

    Resp::status(404)
}

#[test]
fn google_drive_sync_mode_and_folder_prefs_round_trip() {
    let mode_json = serde_json::to_string(&SyncMode::GoogleDrive).unwrap();
    assert_eq!(mode_json, r#""google_drive""#);
    let parsed_mode: SyncMode = serde_json::from_str(&mode_json).unwrap();
    assert_eq!(parsed_mode, SyncMode::GoogleDrive);

    let legacy: SyncPrefs = serde_json::from_str(r#"{"mode":"google_drive"}"#).unwrap();
    assert_eq!(legacy.mode, SyncMode::GoogleDrive);
    assert_eq!(legacy.gdrive_folder, "");

    let custom = SyncPrefs {
        mode: SyncMode::GoogleDrive,
        gdrive_folder: "Deck".into(),
        ..SyncPrefs::default()
    };
    let value = serde_json::to_value(&custom).unwrap();
    assert_eq!(value["mode"], "google_drive");
    assert_eq!(value["gdriveFolder"], "Deck");
    let round_trip: SyncPrefs = serde_json::from_value(value).unwrap();
    assert_eq!(round_trip, custom);
}

#[test]
fn pkce_s256_generation_matches_rfc7636() {
    let (v, c) = pkce_from_bytes(&[0x42u8; 32]);
    assert_eq!(v, URL_SAFE_NO_PAD.encode([0x42u8; 32]));
    assert_eq!(v.len(), 43);
    assert_eq!(c, URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())));

    let (v1, c1) = generate_pkce_s256();
    let (v2, c2) = generate_pkce_s256();
    assert_ne!(v1, v2);
    assert_ne!(c1, c2);
    assert_eq!(c1, URL_SAFE_NO_PAD.encode(Sha256::digest(v1.as_bytes())));
}

#[test]
fn escape_q_escapes_backslashes_and_single_quotes() {
    assert_eq!(escape_q("Irori sync"), "Irori sync");
    assert_eq!(escape_q("O'Reilly"), r"O\'Reilly");
    assert_eq!(escape_q(r"a\b'c\d'"), r"a\\b\'c\\d\'");
}

#[test]
fn redacted_debug_never_prints_secrets() {
    let app = test_app();
    let creds = GDriveCredentials {
        access_token: "ya29.super-secret-access".into(),
        refresh_token: "1//super-secret-refresh".into(),
        expires_at_unix: 1_900_000_000,
        account_email: "alice@example.com".into(),
    };
    let gd = GoogleDrive::new(app.clone(), creds.clone(), "Deck".into(), None);

    let app_dbg = format!("{app:?}");
    let creds_dbg = format!("{creds:?}");
    let gd_dbg = format!("{gd:?}");

    for dbg in [&app_dbg, &creds_dbg, &gd_dbg] {
        assert!(!dbg.contains("super-secret-client-value"), "{dbg}");
        assert!(!dbg.contains("ya29.super-secret-access"), "{dbg}");
        assert!(!dbg.contains("1//super-secret-refresh"), "{dbg}");
    }
    assert!(creds_dbg.contains("alice@example.com"));
    assert!(gd_dbg.contains("alice@example.com"));
    assert!(gd_dbg.contains("Irori sync/Deck"));
}

#[tokio::test]
async fn oauth_loopback_full_exchange_and_about_email() {
    let server = TestServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/oauth/token") => {
            let form = parse_form(&req.body);
            assert_eq!(
                form.get("grant_type").map(String::as_str),
                Some("authorization_code")
            );
            assert_eq!(form.get("code").map(String::as_str), Some("auth-code-123"));
            assert_eq!(
                form.get("client_id").map(String::as_str),
                Some("test-client-id.apps.googleusercontent.com")
            );
            assert_eq!(
                form.get("client_secret").map(String::as_str),
                Some("super-secret-client-value")
            );
            assert!(form.get("code_verifier").is_some_and(|v| v.len() == 43));
            Resp::json(serde_json::json!({
                "access_token": "ya29.fresh-access",
                "refresh_token": "1//fresh-refresh",
                "expires_in": 3600,
            }))
        }
        ("GET", "/drive/v3/about?fields=user(emailAddress)") => {
            assert_eq!(
                req.header("authorization"),
                Some("Bearer ya29.fresh-access")
            );
            Resp::json(serde_json::json!({
                "user": { "emailAddress": "player@example.com" }
            }))
        }
        _ => Resp::status(404),
    });

    let pending = GDriveSignInPending::start_with_endpoints(endpoints_for(&server), test_app())
        .await
        .unwrap();
    let parsed_auth = url::Url::parse(pending.auth_url()).unwrap();
    let params: HashMap<String, String> = parsed_auth.query_pairs().into_owned().collect();
    assert_eq!(
        params.get("scope").map(String::as_str),
        Some(DRIVE_FILE_SCOPE)
    );
    assert_eq!(
        params.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    let state = params["state"].clone();
    let redirect = pending.redirect_uri().to_string();

    let dbg = format!("{pending:?}");
    assert!(!dbg.contains(&state));

    let cancel = CancellationToken::new();
    let finish_task = tokio::spawn(pending.finish(cancel, Duration::from_secs(5)));

    // Simulate browser requesting /favicon.ico first, then the real callback.
    let base_loopback = redirect.strip_suffix("/callback").unwrap();
    let fav_resp = irori_core::http::client()
        .get(format!("{base_loopback}/favicon.ico"))
        .send()
        .await
        .unwrap();
    assert_eq!(fav_resp.status(), reqwest::StatusCode::NOT_FOUND);

    let cb_resp = irori_core::http::client()
        .get(format!("{redirect}?code=auth-code-123&state={state}"))
        .send()
        .await
        .unwrap();
    assert_eq!(cb_resp.status(), reqwest::StatusCode::OK);
    let cb_html = cb_resp.text().await.unwrap();
    assert!(cb_html.contains("close this tab"));

    let creds = finish_task.await.unwrap().unwrap();
    assert_eq!(creds.access_token, "ya29.fresh-access");
    assert_eq!(creds.refresh_token, "1//fresh-refresh");
    assert_eq!(creds.account_email, "player@example.com");
    assert!(creds.expires_at_unix > now_unix() + 3000);

    // Verify PKCE code_verifier matches code_challenge from auth_url.
    let token_req = server
        .requests()
        .into_iter()
        .find(|r| r.path == "/oauth/token")
        .unwrap();
    let form = parse_form(&token_req.body);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
    assert_eq!(challenge, params["code_challenge"]);
}

#[tokio::test]
async fn oauth_loopback_rejects_state_mismatch_without_exchanging_code() {
    let server = TestServer::start(|_| Resp::status(500));
    let pending = GDriveSignInPending::start_with_endpoints(endpoints_for(&server), test_app())
        .await
        .unwrap();
    let redirect = pending.redirect_uri().to_string();

    let finish_task =
        tokio::spawn(pending.finish(CancellationToken::new(), Duration::from_secs(5)));

    let resp = irori_core::http::client()
        .get(format!("{redirect}?code=stolen-code&state=wrong-state"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);

    let err = finish_task.await.unwrap().unwrap_err();
    assert!(format!("{err:#}").contains("state mismatch"), "{err:#}");
    assert!(
        server.requests().is_empty(),
        "token endpoint must never be called on state mismatch"
    );
}

#[tokio::test]
async fn oauth_loopback_cancellation_closes_listener() {
    let server = TestServer::start(|_| Resp::status(200));
    let pending = GDriveSignInPending::start_with_endpoints(endpoints_for(&server), test_app())
        .await
        .unwrap();
    let parsed = url::Url::parse(pending.redirect_uri()).unwrap();
    let port = parsed.port().unwrap();

    let cancel = CancellationToken::new();
    let finish_task = tokio::spawn(pending.finish(cancel.clone(), Duration::from_secs(30)));
    cancel.cancel();

    let err = finish_task.await.unwrap().unwrap_err();
    assert!(format!("{err:#}").contains("cancelled"), "{err:#}");

    // Confirm the ephemeral loopback listener was closed on cancel.
    let connect = tokio::net::TcpStream::connect(("127.0.0.1", port)).await;
    assert!(
        connect.is_err(),
        "loopback listener should be closed after cancel"
    );
}

#[tokio::test]
async fn single_flight_refresh_deduplicates_concurrent_requests_and_persists() {
    let refresh_hits = Arc::new(AtomicUsize::new(0));
    let refresh_hits_srv = refresh_hits.clone();
    let server = TestServer::start(move |req| {
        if req.path == "/oauth/token" {
            refresh_hits_srv.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(40));
            return Resp::json(serde_json::json!({
                "access_token": "ya29.single-flight-new",
                "expires_in": 3600,
            }));
        }
        Resp::status(404)
    });

    let persisted = Arc::new(Mutex::new(Vec::<GDriveCredentials>::new()));
    let persisted_cb = persisted.clone();
    let persist_fn: PersistCredentialsFn = Arc::new(move |creds| {
        persisted_cb.lock().push(creds.clone());
        Ok(())
    });

    let expired_creds = GDriveCredentials {
        access_token: "ya29.about-to-expire".into(),
        refresh_token: "1//keep-me".into(),
        expires_at_unix: now_unix() + 10, // within 60s margin
        account_email: "alice@example.com".into(),
    };
    let gd = GoogleDrive::with_endpoints(
        endpoints_for(&server),
        test_app(),
        expired_creds,
        String::new(),
        Some(persist_fn),
    );

    let (t1, t2) = tokio::join!(gd.ensure_valid_token(), gd.ensure_valid_token());
    assert_eq!(t1.unwrap(), "ya29.single-flight-new");
    assert_eq!(t2.unwrap(), "ya29.single-flight-new");
    assert_eq!(refresh_hits.load(Ordering::SeqCst), 1);

    let saved = persisted.lock().clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].access_token, "ya29.single-flight-new");
    assert_eq!(saved[0].refresh_token, "1//keep-me");
    assert_eq!(saved[0].account_email, "alice@example.com");
}

#[tokio::test]
async fn refresh_maps_invalid_grant_to_session_expired_and_503_to_regular_error() {
    let invalid_grant_srv = TestServer::start(|_| Resp {
        status: 400,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body:
            br#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#
                .to_vec(),
        ..Default::default()
    });
    let expired_creds = GDriveCredentials {
        access_token: "old".into(),
        refresh_token: "revoked".into(),
        expires_at_unix: 0,
        account_email: "alice@example.com".into(),
    };
    let gd_revoked = GoogleDrive::with_endpoints(
        endpoints_for(&invalid_grant_srv),
        test_app(),
        expired_creds.clone(),
        String::new(),
        None,
    );
    let err = gd_revoked.ensure_valid_token().await.unwrap_err();
    assert!(
        SessionExpired::of(&err).is_some(),
        "400 invalid_grant must surface SessionExpired, got: {err:#}"
    );

    let outage_srv = TestServer::start(|_| Resp::status(503));
    let gd_outage = GoogleDrive::with_endpoints(
        endpoints_for(&outage_srv),
        test_app(),
        expired_creds,
        String::new(),
        None,
    );
    let err = gd_outage.ensure_valid_token().await.unwrap_err();
    assert!(
        SessionExpired::of(&err).is_none(),
        "503 must NOT surface SessionExpired, got: {err:#}"
    );
}

#[tokio::test]
async fn drive_crud_list_dir_resumable_put_atomic_get_and_key() {
    let state = Arc::new(Mutex::new(MockDriveState::new("tok-1")));
    state.lock().page_size_override = Some(1); // exercise nextPageToken pagination
    let server = start_mock_drive(state.clone());

    let gd = GoogleDrive::with_endpoints(
        endpoints_for(&server),
        test_app(),
        valid_creds("tok-1"),
        "SteamDeck".into(),
        None,
    );
    let target = Target::GoogleDrive(gd.clone());
    assert_eq!(
        target.key(),
        "gdrive:alice@example.com:Irori sync/SteamDeck"
    );

    // Empty remote before any writes.
    assert!(target.list().await.unwrap().is_empty());
    assert!(target.list_dir("devices/ab").await.unwrap().is_empty());

    // Create + read + update device files.
    target
        .write("dev-a.json", b"{\"v\":1}".to_vec())
        .await
        .unwrap();
    target
        .write("dev-b.json", b"{\"v\":2}".to_vec())
        .await
        .unwrap();
    assert_eq!(target.list().await.unwrap(), ["dev-a.json", "dev-b.json"]);
    assert_eq!(target.read("dev-a.json").await.unwrap(), b"{\"v\":1}");

    // Update existing file via PATCH (no duplicate file created).
    target
        .write("dev-a.json", b"{\"v\":3}".to_vec())
        .await
        .unwrap();
    assert_eq!(target.read("dev-a.json").await.unwrap(), b"{\"v\":3}");
    assert_eq!(target.list().await.unwrap(), ["dev-a.json", "dev-b.json"]);

    // Resumable upload spanning > 4 MiB (2 chunks: 308 then 200) and atomic download.
    let tmp = tempfile::tempdir().unwrap();
    let payload: Vec<u8> = (0..(4 * 1024 * 1024 + 137))
        .map(|i| (i % 251) as u8)
        .collect();
    let src = tmp.path().join("save.tar.zst");
    std::fs::write(&src, &payload).unwrap();

    target
        .put_file("devices/ab/saves/game1/save.tar.zst", &src)
        .await
        .unwrap();

    let entries = target.list_dir("devices/ab/saves/game1").await.unwrap();
    assert_eq!(
        entries,
        [RemoteEntry {
            name: "save.tar.zst".into(),
            is_dir: false
        }]
    );
    let parent_entries = target.list_dir("devices/ab/saves").await.unwrap();
    assert_eq!(
        parent_entries,
        [RemoteEntry {
            name: "game1".into(),
            is_dir: true
        }]
    );

    let dst = tmp.path().join("restored/save.tar.zst");
    target
        .get_file("devices/ab/saves/game1/save.tar.zst", &dst)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), payload);
    assert!(
        !tmp.path().join("restored/save.tar.zst.irori-part").exists(),
        ".irori-part sibling must be renamed atomically"
    );

    // Updating the same file via put_file uses PATCH resumable cleanly.
    let updated = b"smaller-v2".to_vec();
    std::fs::write(&src, &updated).unwrap();
    target
        .put_file("devices/ab/saves/game1/save.tar.zst", &src)
        .await
        .unwrap();
    target
        .get_file("devices/ab/saves/game1/save.tar.zst", &dst)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dst).unwrap(), updated);
}

#[tokio::test]
async fn stale_404_folder_cache_invalidates_and_recovers() {
    let state = Arc::new(Mutex::new(MockDriveState::new("tok-ok")));
    let server = start_mock_drive(state.clone());

    let gd = GoogleDrive::with_endpoints(
        endpoints_for(&server),
        test_app(),
        valid_creds("tok-ok"),
        String::new(),
        None,
    );

    gd.write("first.json", b"{\"ok\":1}".to_vec())
        .await
        .unwrap();
    let old_root_id = state.lock().find_by_name("root", "Irori sync").unwrap();

    // Simulate the folder and its file being deleted remotely while still cached.
    {
        let mut st = state.lock();
        st.items
            .retain(|_, item| item.id != old_root_id && item.parent != old_root_id);
    }

    // Subsequent write hits 404 on the stale cached folder ID, invalidates cache,
    // recreates "Irori sync", and succeeds.
    gd.write("second.json", b"{\"ok\":2}".to_vec())
        .await
        .unwrap();
    let new_root_id = state.lock().find_by_name("root", "Irori sync").unwrap();
    assert_ne!(old_root_id, new_root_id);
    assert_eq!(gd.list().await.unwrap(), ["second.json"]);
    assert_eq!(gd.read("second.json").await.unwrap(), b"{\"ok\":2}");
}

#[tokio::test]
async fn drive_retries_once_on_401_after_forced_refresh() {
    let state = Arc::new(Mutex::new(MockDriveState::new("server-rotated-token")));
    let server = start_mock_drive(state.clone());

    // Local credentials still look unexpired, but server rejects "stale-tok" with 401.
    let gd = GoogleDrive::with_endpoints(
        endpoints_for(&server),
        test_app(),
        valid_creds("stale-tok"),
        String::new(),
        None,
    );

    gd.write("retry.json", b"{}".to_vec()).await.unwrap();
    assert_eq!(state.lock().refresh_calls, 1);
    assert_eq!(gd.credentials().access_token, "refreshed_tok_1");
    assert_eq!(gd.list().await.unwrap(), ["retry.json"]);
}

#[tokio::test]
async fn revoke_token_posts_form_body() {
    let server = TestServer::start(|req| {
        if req.method == "POST" && req.path == "/oauth/revoke" {
            let form = parse_form(&req.body);
            assert_eq!(form.get("token").map(String::as_str), Some("tok-to-revoke"));
            return Resp::status(200);
        }
        Resp::status(404)
    });
    revoke_token(&endpoints_for(&server), "tok-to-revoke")
        .await
        .unwrap();
    revoke_token(&endpoints_for(&server), "").await.unwrap();
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn loopback_raw_http_smoke_check() {
    let server = TestServer::start(|_| Resp::status(200));
    let pending = GDriveSignInPending::start_with_endpoints(endpoints_for(&server), test_app())
        .await
        .unwrap();
    let parsed = url::Url::parse(pending.redirect_uri()).unwrap();
    let port = parsed.port().unwrap();

    let finish_task =
        tokio::spawn(pending.finish(CancellationToken::new(), Duration::from_secs(5)));

    let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    sock.write_all(b"GET /callback?error=access_denied HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .await
        .unwrap();
    let mut reply = String::new();
    sock.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 200 OK"));

    let err = finish_task.await.unwrap().unwrap_err();
    assert!(format!("{err:#}").contains("access_denied"), "{err:#}");
}
