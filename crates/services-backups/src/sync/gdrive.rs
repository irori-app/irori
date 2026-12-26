//! Native Google Drive sync authentication, sealed credential storage, and
//! target construction.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{Event, Paths, SessionExpired};
use irori_sync::{
    GDriveCredentials, GDriveEndpoints, GDriveOAuthApp, GDriveSignInPending, GoogleDrive,
    PersistCredentialsFn,
};

use crate::Svc;

use super::target::{DIR, Target};

/// Timeout for the user to finish Google OAuth sign-in in their browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// Short timeout for best-effort token revocation on sign-out.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(10);

const OAUTH_UNCONFIGURED_MSG: &str = "Google Drive sign-in is not configured in this build. Enter your own Google OAuth client ID in Settings > Sync.";

pub(super) fn gdrive_creds_file() -> PathBuf {
    Paths::get().config.join("sync").join("gdrive.json")
}

pub(super) fn gdrive_oauth_file() -> PathBuf {
    Paths::get().config.join("sync").join("gdrive_oauth.json")
}

fn load_custom_gdrive_oauth_app() -> Option<GDriveOAuthApp> {
    irori_secrets::load::<GDriveOAuthApp>(&gdrive_oauth_file())
        .filter(GDriveOAuthApp::is_configured)
}

/// Prefer a user-configured BYOK OAuth app when set; otherwise fall back to
/// the compile-time built-in OAuth app (if present).
pub(super) fn resolve_gdrive_oauth_app() -> Option<GDriveOAuthApp> {
    load_custom_gdrive_oauth_app().or_else(GDriveOAuthApp::builtin)
}

/// Normalize a user-provided Google Drive subfolder the same way
/// [`GoogleDrive::root_folder`] does, so cached target keys match identically.
pub(super) fn gdrive_root_folder(subfolder: &str) -> String {
    let mut parts: Vec<&str> = subfolder
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if parts.first().copied() != Some(DIR) {
        parts.insert(0, DIR);
    }
    parts.join("/")
}

/// Build an atomic persistence callback that seals refreshed credentials into
/// `path` via `irori-secrets`.
pub(super) fn make_persist_cb(path: PathBuf) -> PersistCredentialsFn {
    Arc::new(move |updated: &GDriveCredentials| {
        irori_secrets::write_json(&path, updated)
            .context("The refreshed Google Drive sign-in couldn’t be saved")
    })
}

/// Translate a Google Drive [`SessionExpired`] error into a clear message
/// pointing to Settings > Sync while keeping [`SessionExpired`] in the chain.
pub(super) fn map_sync_error(err: anyhow::Error) -> anyhow::Error {
    if SessionExpired::of(&err).is_some() {
        err.context("Google Drive session expired. Sign in again in Settings > Sync.")
    } else {
        err
    }
}

fn remove_secret_file(path: &PathBuf) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

impl Svc {
    /// Email address of the signed-in Google Drive account, if any. Reads a
    /// secret file: call off the UI thread.
    pub fn gdrive_account(&self) -> Option<String> {
        irori_secrets::load::<GDriveCredentials>(&gdrive_creds_file())
            .map(|c| c.account_email.trim().to_string())
            .filter(|e| !e.is_empty())
    }

    /// Whether this build includes compile-time Google Drive OAuth credentials.
    pub fn gdrive_has_builtin_oauth(&self) -> bool {
        GDriveOAuthApp::builtin().is_some()
    }

    /// Whether the user has saved custom (BYOK) Google Drive OAuth credentials.
    /// Reads a secret file: call off the UI thread.
    pub fn gdrive_has_custom_oauth(&self) -> bool {
        load_custom_gdrive_oauth_app().is_some()
    }

    /// Whether either a custom BYOK or built-in Google Drive OAuth app is
    /// available for 1-click sign-in. Reads a secret file: call off the UI thread.
    pub fn gdrive_oauth_configured(&self) -> bool {
        resolve_gdrive_oauth_app().is_some()
    }

    /// The non-secret `client_id` from a saved custom BYOK OAuth app, if any.
    /// Never exposes `client_secret`. Reads a secret file: call off the UI thread.
    pub fn gdrive_custom_client_id(&self) -> Option<String> {
        load_custom_gdrive_oauth_app().map(|app| app.client_id)
    }

    /// Save or clear a custom BYOK Google Drive OAuth app in `gdrive_oauth.json`.
    pub fn set_gdrive_oauth_app(&self, app: Option<GDriveOAuthApp>) -> Result<()> {
        match app {
            Some(mut app) => {
                app.client_id = app.client_id.trim().to_string();
                app.client_secret = app.client_secret.trim().to_string();
                if !app.is_configured() {
                    bail!("Enter a Google Drive OAuth client ID");
                }
                irori_secrets::write_json(&gdrive_oauth_file(), &app)
                    .context("The Google Drive OAuth settings couldn’t be saved")?;
            }
            None => remove_secret_file(&gdrive_oauth_file())?,
        }
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Run an interactive RFC 8252 loopback OAuth 2.0 sign-in in the system
    /// browser, seal the resulting credentials, and return the account email.
    pub async fn sign_in_gdrive(&self, cancel: CancellationToken) -> Result<String> {
        self.ensure_online()?;
        let app = self
            .spawn_blocking(resolve_gdrive_oauth_app)
            .await
            .context("Failed reading Google Drive OAuth configuration")?
            .context(OAUTH_UNCONFIGURED_MSG)?;
        if cancel.is_cancelled() {
            bail!("Google Drive sign-in was cancelled");
        }
        let pending = GDriveSignInPending::start(app).await?;
        let auth_url = pending.auth_url().to_string();
        self.spawn_blocking(move || open::that_detached(&auth_url))
            .await
            .context("Failed starting system browser task")?
            .context("Could not open your browser for Google Drive sign-in")?;
        let creds = pending.finish(cancel, SIGN_IN_TIMEOUT).await?;
        let email = creds.account_email.clone();
        self.spawn_blocking(move || {
            irori_secrets::write_json(&gdrive_creds_file(), &creds)
                .context("The Google Drive sign-in couldn’t be saved")
        })
        .await??;
        self.bus.emit(Event::SettingsChanged);
        Ok(email)
    }

    /// Remove stored Google Drive credentials and spawn a best-effort detached
    /// token revocation when online.
    pub fn sign_out_gdrive(&self) -> Result<()> {
        let should_revoke = !self.working_offline() && !self.is_isolated();
        self.sign_out_gdrive_inner(should_revoke.then(GDriveEndpoints::default))
    }

    pub(super) fn sign_out_gdrive_inner(&self, revoke_to: Option<GDriveEndpoints>) -> Result<()> {
        let existing = irori_secrets::load::<GDriveCredentials>(&gdrive_creds_file());
        remove_secret_file(&gdrive_creds_file())?;
        self.bus.emit(Event::SettingsChanged);
        if let (Some(endpoints), Some(creds)) = (revoke_to, existing) {
            let token = if !creds.refresh_token.trim().is_empty() {
                creds.refresh_token
            } else {
                creds.access_token
            };
            if !token.trim().is_empty() {
                self.spawn_erased(Box::pin(async move {
                    match tokio::time::timeout(
                        REVOKE_TIMEOUT,
                        irori_sync::revoke_token(&endpoints, &token),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            tracing::debug!("Google Drive token revocation skipped: {e:#}");
                        }
                        Err(_) => {
                            tracing::debug!("Google Drive token revocation timed out");
                        }
                    }
                }));
            }
        }
        Ok(())
    }

    /// Construct a [`Target::GoogleDrive`] from the resolved OAuth app, sealed
    /// credentials, and configured subfolder. Must be called off the UI thread.
    pub(super) fn build_gdrive_target(&self) -> Result<Target> {
        let app = resolve_gdrive_oauth_app().context(OAUTH_UNCONFIGURED_MSG)?;
        let creds = irori_secrets::read_json::<GDriveCredentials>(&gdrive_creds_file())
            .context("The Google Drive sign-in couldn’t be opened")?
            .filter(|c| !c.refresh_token.trim().is_empty() || !c.access_token.trim().is_empty())
            .context("Sign in to Google Drive in Settings > Sync first")?;
        let subfolder = self.settings.app().sync.gdrive_folder.clone();
        let persist_cb = make_persist_cb(gdrive_creds_file());
        Ok(Target::GoogleDrive(GoogleDrive::new(
            app,
            creds,
            subfolder,
            Some(persist_cb),
        )))
    }

    /// Compute the target cache key for Google Drive matching [`Target::key`].
    pub(super) fn gdrive_target_key(&self, subfolder: &str) -> String {
        let email = self.gdrive_account().unwrap_or_default();
        format!("gdrive:{email}:{}", gdrive_root_folder(subfolder))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use irori_core::net::WorkingOffline;
    use irori_core::{Runner, SessionExpired, SyncMode};
    use irori_depot::test_server::{Req, Resp, TestServer};
    use irori_services::{Backend, sessions};
    use parking_lot::Mutex;

    use super::*;
    use crate::BackupsServiceExt as _;
    use crate::sync::merge::Reg;
    use crate::sync::{
        DeviceFile, FORMAT, SYNC_TEST_LOCK, Shared, SyncDevice, VERSION, state_file,
    };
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
            Some(make_persist_cb(gdrive_creds_file())),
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
}
