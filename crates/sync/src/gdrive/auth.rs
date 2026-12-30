//! Google Drive OAuth 2.0 (RFC 8252 loopback + PKCE S256), single-flight
//! token refresh, and best-effort token revocation.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use irori_core::cmd_spec::CancellationToken;
use irori_core::{Runner, SessionExpired};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::{GoogleDrive, without_url};

/// OAuth scope granting access only to files and folders Irori creates inside
/// the user's Google Drive.
pub const DRIVE_FILE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

/// Refresh access tokens proactively once within this many seconds of expiry.
const REFRESH_MARGIN_SECS: i64 = 60;

/// Maximum bytes read from a single loopback OAuth callback request.
const MAX_CALLBACK_HEAD_BYTES: usize = 16 * 1024;

/// Google OAuth and Drive API endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GDriveEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub api_base: String,
    pub upload_base: String,
    pub revoke_url: String,
}

impl Default for GDriveEndpoints {
    fn default() -> Self {
        Self {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            api_base: "https://www.googleapis.com/drive/v3".into(),
            upload_base: "https://www.googleapis.com/upload/drive/v3".into(),
            revoke_url: "https://oauth2.googleapis.com/revoke".into(),
        }
    }
}

/// Google OAuth desktop client configuration. Compile-time keys are never
/// committed to git; callers may supply a runtime BYOK override.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GDriveOAuthApp {
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for GDriveOAuthApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GDriveOAuthApp")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .finish()
    }
}

impl GDriveOAuthApp {
    /// Whether this OAuth app has a non-empty `client_id`.
    pub fn is_configured(&self) -> bool {
        !self.client_id.trim().is_empty()
    }

    /// Optional compile-time OAuth client configured via
    /// `IRORI_GDRIVE_CLIENT_ID` and `IRORI_GDRIVE_CLIENT_SECRET`.
    pub fn builtin() -> Option<Self> {
        let client_id = option_env!("IRORI_GDRIVE_CLIENT_ID")?.trim();
        if client_id.is_empty() {
            return None;
        }
        let client_secret = option_env!("IRORI_GDRIVE_CLIENT_SECRET")
            .unwrap_or_default()
            .trim();
        Some(Self {
            client_id: client_id.to_string(),
            client_secret: client_secret.to_string(),
        })
    }

    /// Parse a Google Cloud Console OAuth desktop client JSON (`installed`
    /// wrapper, or `web`/flat object fallback) into a validated [`GDriveOAuthApp`].
    pub fn from_google_json(raw: &str) -> Result<Self> {
        let value: serde_json::Value =
            serde_json::from_str(raw).context("Could not parse Google OAuth JSON file")?;
        let obj = value
            .as_object()
            .context("Google OAuth JSON must be a JSON object")?;
        let block = obj
            .get("installed")
            .and_then(serde_json::Value::as_object)
            .or_else(|| obj.get("web").and_then(serde_json::Value::as_object))
            .unwrap_or(obj);
        let client_id = block
            .get("client_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("Google OAuth JSON is missing a non-empty \"client_id\"")?
            .to_string();
        let client_secret = block
            .get("client_secret")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        Ok(Self {
            client_id,
            client_secret,
        })
    }
}

/// Stored Google Drive OAuth credentials, persisted via `irori-secrets`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GDriveCredentials {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_unix: i64,
    pub account_email: String,
}

impl fmt::Debug for GDriveCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GDriveCredentials")
            .field("account_email", &self.account_email)
            .field("expires_at_unix", &self.expires_at_unix)
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .finish()
    }
}

impl GDriveCredentials {
    /// Whether the access token is empty or expires within 60 seconds of `now_unix`.
    pub fn needs_refresh(&self, now_unix: i64) -> bool {
        self.access_token.is_empty()
            || now_unix.saturating_add(REFRESH_MARGIN_SECS) >= self.expires_at_unix
    }
}

/// A pending RFC 8252 loopback OAuth 2.0 sign-in with an already-bound
/// ephemeral `127.0.0.1` listener, PKCE S256 verifier, and CSRF `state`.
pub struct GDriveSignInPending {
    listener: TcpListener,
    endpoints: GDriveEndpoints,
    app: GDriveOAuthApp,
    redirect_uri: String,
    auth_url: String,
    code_verifier: String,
    state: String,
}

impl fmt::Debug for GDriveSignInPending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GDriveSignInPending")
            .field("redirect_uri", &self.redirect_uri)
            .finish_non_exhaustive()
    }
}

impl GDriveSignInPending {
    /// Bind an ephemeral loopback listener and prepare an authorization URL
    /// against Google's production endpoints.
    pub async fn start(app: GDriveOAuthApp) -> Result<Self> {
        Self::start_with_endpoints(GDriveEndpoints::default(), app).await
    }

    /// Bind an ephemeral loopback listener and prepare an authorization URL
    /// against custom endpoints (for offline tests).
    pub async fn start_with_endpoints(
        endpoints: GDriveEndpoints,
        app: GDriveOAuthApp,
    ) -> Result<Self> {
        if !app.is_configured() {
            bail!("Google Drive OAuth client ID is not configured");
        }
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("Cannot bind Google Drive OAuth loopback listener")?;
        let port = listener
            .local_addr()
            .context("Cannot read loopback listener address")?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let (code_verifier, code_challenge) = generate_pkce_s256();
        let state = URL_SAFE_NO_PAD.encode(uuid::Uuid::new_v4().as_bytes());
        let auth_url = build_auth_url(
            &endpoints.auth_url,
            app.client_id.trim(),
            &redirect_uri,
            &code_challenge,
            &state,
        )?;
        Ok(Self {
            listener,
            endpoints,
            app,
            redirect_uri,
            auth_url,
            code_verifier,
            state,
        })
    }

    /// Authorization URL to open in the user's system browser.
    pub fn auth_url(&self) -> &str {
        &self.auth_url
    }

    /// Ephemeral loopback redirect URI (`http://127.0.0.1:<port>/callback`).
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Wait for the loopback OAuth callback, validate `state`, exchange the
    /// authorization code with PKCE S256, and fetch the user's email address.
    ///
    /// Drops and closes the loopback listener immediately on callback, error,
    /// timeout, or cancellation.
    pub async fn finish(
        self,
        cancel: CancellationToken,
        timeout: Duration,
    ) -> Result<GDriveCredentials> {
        let GDriveSignInPending {
            listener,
            endpoints,
            app,
            redirect_uri,
            code_verifier,
            state,
            ..
        } = self;

        let code = await_callback(listener, &state, &cancel, timeout).await?;

        let token_future = async {
            let mut creds =
                exchange_code(&endpoints, &app, &code, &code_verifier, &redirect_uri).await?;
            creds.account_email = fetch_account_email(&endpoints, &creds.access_token).await?;
            Ok(creds)
        };

        tokio::select! {
            biased;
            () = cancel.cancelled() => bail!("Google Drive sign-in was cancelled"),
            res = token_future => res,
        }
    }
}

/// Generate a `(code_verifier, code_challenge)` pair for PKCE S256 using two
/// random UUIDv4 values (32 random bytes -> 43-char URL-safe verifier).
pub(crate) fn generate_pkce_s256() -> (String, String) {
    let mut secret = Vec::with_capacity(32);
    secret.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    secret.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    pkce_from_bytes(&secret)
}

pub(crate) fn pkce_from_bytes(secret: &[u8]) -> (String, String) {
    let verifier = URL_SAFE_NO_PAD.encode(secret);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn build_auth_url(
    base: &str,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
) -> Result<String> {
    let url = url::Url::parse_with_params(
        base,
        [
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("response_type", "code"),
            ("scope", DRIVE_FILE_SCOPE),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
        ],
    )
    .context("Invalid Google OAuth authorization URL")?;
    Ok(url.into())
}

async fn await_callback(
    listener: TcpListener,
    expected_state: &str,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let accepted = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                drop(listener);
                bail!("Google Drive sign-in was cancelled");
            }
            () = tokio::time::sleep_until(deadline) => {
                drop(listener);
                bail!("Google Drive sign-in timed out");
            }
            res = listener.accept() => res,
        };
        let (mut stream, _) = accepted.context("Loopback OAuth accept failed")?;
        let head = match read_http_head(&mut stream, cancel, deadline).await {
            Ok(head) => head,
            Err(err) if cancel.is_cancelled() => {
                drop(listener);
                return Err(err);
            }
            Err(err) => {
                tracing::debug!("Ignoring unreadable loopback OAuth connection: {err:#}");
                continue;
            }
        };
        let Some(path) = parse_get_target(&head) else {
            write_http_reply(&mut stream, "405 Method Not Allowed", "Method not allowed").await;
            continue;
        };
        if path != "/callback" && !path.starts_with("/callback?") {
            write_http_reply(&mut stream, "404 Not Found", "Not found").await;
            continue;
        }
        // Drop the listener immediately once the callback request has arrived.
        drop(listener);
        return handle_callback_target(&mut stream, path, expected_state).await;
    }
}

async fn read_http_head(
    stream: &mut tokio::net::TcpStream,
    cancel: &CancellationToken,
    deadline: tokio::time::Instant,
) -> Result<String> {
    let mut buf = vec![0u8; MAX_CALLBACK_HEAD_BYTES];
    let mut len = 0usize;
    while len < buf.len() {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            bail!("Timed out reading loopback OAuth request");
        }
        let Some(slice) = buf.get_mut(len..) else {
            break;
        };
        let timeout_dur = remaining.min(Duration::from_secs(5));
        let n = tokio::select! {
            biased;
            () = cancel.cancelled() => bail!("Google Drive sign-in was cancelled"),
            res = tokio::time::timeout(timeout_dur, stream.read(slice)) => {
                res.context("Timed out reading loopback OAuth request")?
                    .context("Failed reading loopback OAuth request")?
            }
        };
        if n == 0 {
            break;
        }
        len += n;
        let current = buf.get(..len).unwrap_or_default();
        if current.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let slice = buf.get(..len).unwrap_or_default();
    Ok(String::from_utf8_lossy(slice).into_owned())
}

fn parse_get_target(head: &str) -> Option<&str> {
    let first_line = head.lines().next()?.trim();
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    if !method.eq_ignore_ascii_case("GET") {
        return None;
    }
    Some(target)
}

async fn handle_callback_target(
    stream: &mut tokio::net::TcpStream,
    target: &str,
    expected_state: &str,
) -> Result<String> {
    let parsed = url::Url::parse(&format!("http://127.0.0.1{target}"))
        .context("Malformed loopback OAuth callback URL")?;
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    let mut error_description: Option<String> = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "error" => error = Some(v.into_owned()),
            "error_description" => error_description = Some(v.into_owned()),
            _ => {}
        }
    }

    if let Some(err_code) = error {
        write_http_reply(
            stream,
            "200 OK",
            "<!doctype html><html><body style=\"font-family:sans-serif;padding:2rem\"><h2>Sign-in cancelled</h2><p>Google Drive sign-in did not complete. You can close this tab and return to Irori.</p></body></html>",
        )
        .await;
        if let Some(desc) = error_description.filter(|d| !d.is_empty()) {
            bail!("Google Drive sign-in failed ({err_code}): {desc}");
        }
        bail!("Google Drive sign-in failed ({err_code})");
    }

    let valid_state = state
        .as_deref()
        .is_some_and(|got| ct_eq(got.as_bytes(), expected_state.as_bytes()));
    if !valid_state {
        write_http_reply(
            stream,
            "400 Bad Request",
            "<!doctype html><html><body style=\"font-family:sans-serif;padding:2rem\"><h2>Invalid sign-in state</h2><p>Please close this tab and start Google Drive sign-in again from Irori.</p></body></html>",
        )
        .await;
        bail!("Google Drive OAuth state mismatch");
    }

    let Some(code) = code.filter(|c| !c.trim().is_empty()) else {
        write_http_reply(
            stream,
            "400 Bad Request",
            "<!doctype html><html><body style=\"font-family:sans-serif;padding:2rem\"><h2>Missing authorization code</h2><p>Please close this tab and try signing in again from Irori.</p></body></html>",
        )
        .await;
        bail!("Google Drive OAuth callback did not include an authorization code");
    };

    write_http_reply(
        stream,
        "200 OK",
        "<!doctype html><html><body style=\"font-family:sans-serif;padding:2rem\"><h2>Signed in to Google Drive</h2><p>You can close this tab and return to Irori.</p></body></html>",
    )
    .await;
    Ok(code)
}

async fn write_http_reply(stream: &mut tokio::net::TcpStream, status: &str, html: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    if let Err(err) = stream.write_all(response.as_bytes()).await {
        tracing::debug!("Failed writing OAuth loopback response: {err}");
        return;
    }
    if let Err(err) = stream.flush().await {
        tracing::debug!("Failed flushing OAuth loopback response: {err}");
    }
    if let Err(err) = stream.shutdown().await {
        tracing::debug!("Failed shutting down OAuth loopback socket: {err}");
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
}

#[derive(Deserialize)]
struct TokenErrorBody {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct AboutResponse {
    #[serde(default)]
    user: Option<AboutUser>,
}

#[derive(Deserialize)]
struct AboutUser {
    #[serde(default, rename = "emailAddress")]
    email_address: String,
}

async fn exchange_code(
    endpoints: &GDriveEndpoints,
    app: &GDriveOAuthApp,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<GDriveCredentials> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("code_verifier", code_verifier),
        ("redirect_uri", redirect_uri),
        ("client_id", app.client_id.trim()),
    ];
    let secret = app.client_secret.trim();
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }

    let resp = irori_core_io::http::client()
        .post(&endpoints.token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| without_url(e, "Could not reach Google OAuth token endpoint"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| without_url(e, "Could not read Google OAuth token response"))?;
    if !status.is_success() {
        bail!("{}", format_token_error(status, &body));
    }

    let parsed: TokenResponse =
        serde_json::from_str(&body).context("Invalid JSON from Google OAuth token endpoint")?;
    if parsed.access_token.trim().is_empty() {
        bail!("Google OAuth token response did not contain an access token");
    }
    let expires_in = parsed.expires_in.unwrap_or(3600).max(0);
    Ok(GDriveCredentials {
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token.unwrap_or_default(),
        expires_at_unix: now_unix().saturating_add(expires_in),
        account_email: String::new(),
    })
}

async fn fetch_account_email(endpoints: &GDriveEndpoints, access_token: &str) -> Result<String> {
    let url = format!(
        "{}/about?fields=user(emailAddress)",
        endpoints.api_base.trim_end_matches('/')
    );
    let resp = irori_core_io::http::client()
        .get(&url)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| without_url(e, "Could not fetch Google Drive account info"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("Google Drive account lookup failed with HTTP {status}");
    }
    let about: AboutResponse = resp
        .json()
        .await
        .map_err(|e| without_url(e, "Invalid Google Drive account response"))?;
    Ok(about.user.map(|u| u.email_address).unwrap_or_default())
}

async fn refresh_access_token(
    endpoints: &GDriveEndpoints,
    app: &GDriveOAuthApp,
    refresh_token: &str,
    existing_email: &str,
) -> Result<GDriveCredentials> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", app.client_id.trim()),
    ];
    let secret = app.client_secret.trim();
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }

    let resp = irori_core_io::http::client()
        .post(&endpoints.token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| without_url(e, "Could not reach Google OAuth token endpoint"))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| without_url(e, "Could not read Google OAuth refresh response"))?;

    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(session_expired(format_token_error(status, &body)));
    }
    if status == reqwest::StatusCode::BAD_REQUEST {
        if let Ok(err_body) = serde_json::from_str::<TokenErrorBody>(&body)
            && err_body.error.as_deref() == Some("invalid_grant")
        {
            return Err(session_expired(format_token_error(status, &body)));
        }
        bail!("{}", format_token_error(status, &body));
    }
    if !status.is_success() {
        bail!("{}", format_token_error(status, &body));
    }

    let parsed: TokenResponse =
        serde_json::from_str(&body).context("Invalid JSON from Google OAuth refresh endpoint")?;
    if parsed.access_token.trim().is_empty() {
        bail!("Google OAuth refresh response did not contain an access token");
    }
    let expires_in = parsed.expires_in.unwrap_or(3600).max(0);
    let next_refresh = parsed
        .refresh_token
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| refresh_token.to_string());
    Ok(GDriveCredentials {
        access_token: parsed.access_token,
        refresh_token: next_refresh,
        expires_at_unix: now_unix().saturating_add(expires_in),
        account_email: existing_email.to_string(),
    })
}

fn format_token_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<TokenErrorBody>(body) {
        match (parsed.error, parsed.error_description) {
            (Some(err), Some(desc)) if !desc.is_empty() => {
                return format!("Google OAuth returned HTTP {status} ({err}): {desc}");
            }
            (Some(err), _) => {
                return format!("Google OAuth returned HTTP {status} ({err})");
            }
            _ => {}
        }
    }
    format!("Google OAuth returned HTTP {status}")
}

fn session_expired(reason: impl Into<String>) -> anyhow::Error {
    anyhow!(SessionExpired::new(Runner::Sideload, reason))
}

impl GoogleDrive {
    /// Return a valid access token, proactively refreshing in a single-flight
    /// section when within 60 seconds of expiry.
    pub async fn ensure_valid_token(&self) -> Result<String> {
        self.access_token(None).await
    }

    /// Force a single-flight token refresh (for example after an HTTP 401
    /// response from Drive).
    pub async fn force_refresh(&self) -> Result<String> {
        let current = self.inner.creds.read().access_token.clone();
        self.access_token(Some(&current)).await
    }

    pub(crate) async fn access_token(&self, failed_token: Option<&str>) -> Result<String> {
        {
            let guard = self.inner.creds.read();
            let already_rotated = failed_token
                .is_none_or(|ft| !guard.access_token.is_empty() && guard.access_token != ft);
            if already_rotated && !guard.needs_refresh(now_unix()) {
                return Ok(guard.access_token.clone());
            }
        }
        let stale_token = failed_token
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.inner.creds.read().access_token.clone());

        let refresh_guard = self.inner.refresh_lock.lock().await;

        {
            let guard = self.inner.creds.read();
            let rotated = !guard.access_token.is_empty() && guard.access_token != stale_token;
            if (failed_token.is_none() || rotated) && !guard.needs_refresh(now_unix()) {
                return Ok(guard.access_token.clone());
            }
        }

        let (refresh_token, existing_email) = {
            let guard = self.inner.creds.read();
            (guard.refresh_token.clone(), guard.account_email.clone())
        };
        if refresh_token.trim().is_empty() {
            return Err(session_expired(
                "Google Drive refresh token is missing; sign in again",
            ));
        }

        let refreshed = refresh_access_token(
            &self.inner.endpoints,
            &self.inner.app,
            &refresh_token,
            &existing_email,
        )
        .await?;

        let new_access_token = refreshed.access_token.clone();
        {
            let mut guard = self.inner.creds.write();
            *guard = refreshed.clone();
        }
        drop(refresh_guard);

        if let Some(persist) = self.inner.on_persist.clone() {
            match irori_core::task::spawn_blocking(move || persist(&refreshed)).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::warn!("Failed to persist refreshed Google Drive credentials: {err:#}");
                }
                Err(err) => {
                    tracing::warn!("Google Drive credential persistence task failed: {err:#}");
                }
            }
        }
        Ok(new_access_token)
    }
}

/// Best-effort revocation of a Google OAuth access or refresh token.
/// Strips URLs on network errors so tokens never leak into logs.
pub async fn revoke_token(endpoints: &GDriveEndpoints, token: &str) -> Result<()> {
    let token = token.trim();
    if token.is_empty() {
        return Ok(());
    }
    let resp = irori_core_io::http::client()
        .post(&endpoints.revoke_url)
        .form(&[("token", token)])
        .send()
        .await
        .map_err(|e| without_url(e, "Could not reach Google OAuth revoke endpoint"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("Google OAuth revoke returned HTTP {status}");
    }
    Ok(())
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
