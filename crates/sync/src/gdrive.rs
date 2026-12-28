//! Native Google Drive sync transport (OAuth 2.0 PKCE loopback sign-in and
//! Drive API v3 file operations under the `drive.file` scope).

mod api;
mod auth;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use parking_lot::RwLock;
use reqwest::StatusCode;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::target::DIR;

pub use auth::{
    DRIVE_FILE_SCOPE, GDriveCredentials, GDriveEndpoints, GDriveOAuthApp, GDriveSignInPending,
    revoke_token,
};

/// Cap on cached path -> Drive ID entries to keep memory bounded.
const MAX_CACHE_ENTRIES: usize = 4096;

/// Callback invoked whenever [`GoogleDrive`] refreshes OAuth credentials so the
/// caller can persist them to `irori-secrets`.
pub type PersistCredentialsFn = Arc<dyn Fn(&GDriveCredentials) -> Result<()> + Send + Sync>;

/// Native Google Drive transport handle. Cheaply cloneable (`Arc`-backed) so
/// clones share cached Drive IDs, credentials, and single-flight locks.
#[derive(Clone)]
pub struct GoogleDrive {
    pub(crate) inner: Arc<GDriveInner>,
}

pub(crate) struct GDriveInner {
    pub(crate) endpoints: GDriveEndpoints,
    pub(crate) app: GDriveOAuthApp,
    pub(crate) creds: RwLock<GDriveCredentials>,
    pub(crate) refresh_lock: tokio::sync::Mutex<()>,
    pub(crate) path_cache: RwLock<HashMap<String, String>>,
    pub(crate) dir_lock: tokio::sync::Mutex<()>,
    pub(crate) root_segments: Vec<String>,
    pub(crate) root_folder: String,
    pub(crate) on_persist: Option<PersistCredentialsFn>,
}

impl fmt::Debug for GoogleDrive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let email = self.account_email();
        f.debug_struct("GoogleDrive")
            .field("account_email", &email)
            .field("root_folder", &self.inner.root_folder)
            .field("app", &self.inner.app)
            .field("endpoints", &self.inner.endpoints)
            .finish()
    }
}

impl GoogleDrive {
    /// Construct a Google Drive transport using Google's production endpoints.
    pub fn new(
        app: GDriveOAuthApp,
        creds: GDriveCredentials,
        subfolder: String,
        on_persist: Option<PersistCredentialsFn>,
    ) -> Self {
        Self::with_endpoints(
            GDriveEndpoints::default(),
            app,
            creds,
            subfolder,
            on_persist,
        )
    }

    /// Construct a Google Drive transport against custom endpoints (for offline
    /// tests or proxies).
    pub fn with_endpoints(
        endpoints: GDriveEndpoints,
        app: GDriveOAuthApp,
        creds: GDriveCredentials,
        subfolder: String,
        on_persist: Option<PersistCredentialsFn>,
    ) -> Self {
        let root_segments = normalize_root_segments(&subfolder);
        let root_folder = root_segments.join("/");
        Self {
            inner: Arc::new(GDriveInner {
                endpoints,
                app,
                creds: RwLock::new(creds),
                refresh_lock: tokio::sync::Mutex::new(()),
                path_cache: RwLock::new(HashMap::new()),
                dir_lock: tokio::sync::Mutex::new(()),
                root_segments,
                root_folder,
                on_persist,
            }),
        }
    }

    /// Email address associated with the signed-in Google account.
    pub fn account_email(&self) -> String {
        self.inner.creds.read().account_email.clone()
    }

    /// Canonical sync root folder path inside My Drive (e.g. `"Irori sync"` or
    /// `"Irori sync/Deck"`).
    pub fn root_folder(&self) -> &str {
        &self.inner.root_folder
    }

    /// Snapshot of the current in-memory OAuth credentials.
    pub fn credentials(&self) -> GDriveCredentials {
        self.inner.creds.read().clone()
    }

    pub(crate) fn api_base(&self) -> &str {
        self.inner.endpoints.api_base.trim_end_matches('/')
    }

    pub(crate) fn upload_base(&self) -> &str {
        self.inner.endpoints.upload_base.trim_end_matches('/')
    }

    pub(crate) fn join_rel_segments(&self, rel: &str) -> Result<Vec<String>> {
        let mut segments = self.inner.root_segments.clone();
        for part in rel.split('/') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == "." || trimmed == ".." || trimmed.contains('\\') {
                bail!("Invalid Google Drive relative path '{rel}'");
            }
            segments.push(trimmed.to_string());
        }
        Ok(segments)
    }

    pub(crate) fn cache_get(&self, key: &str) -> Option<String> {
        self.inner.path_cache.read().get(key).cloned()
    }

    pub(crate) fn cache_insert(&self, key: String, id: String) {
        let mut cache = self.inner.path_cache.write();
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, id);
    }

    pub(crate) fn invalidate_all(&self) {
        self.inner.path_cache.write().clear();
    }

    pub(crate) fn cache_entries(&self, parent_segments: &[String], entries: &[(&str, &str, bool)]) {
        if entries.is_empty() {
            return;
        }
        let prefix = parent_segments.join("/");
        let mut cache = self.inner.path_cache.write();
        if cache.len() + entries.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        for &(name, id, is_dir) in entries {
            if !name.is_empty() && !id.is_empty() {
                let kind = if is_dir { "d" } else { "f" };
                let key = if prefix.is_empty() {
                    format!("{kind}:{name}")
                } else {
                    format!("{kind}:{prefix}/{name}")
                };
                cache.insert(key, id.to_string());
            }
        }
    }
}

/// Escape a string literal for inclusion inside single quotes in a Google Drive
/// `q` query expression (`\` -> `\\`, `'` -> `\'`).
pub fn escape_q(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            _ => out.push(ch),
        }
    }
    out
}

/// Build the normalized path segments from My Drive root for `subfolder`.
/// Empty `subfolder` resolves to `["Irori sync"]`; non-empty paths live under
/// `"Irori sync"` without double-nesting if the caller already prefixed it.
pub(crate) fn normalize_root_segments(subfolder: &str) -> Vec<String> {
    let mut parts: Vec<String> = subfolder
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(ToOwned::to_owned)
        .collect();
    if parts.first().map(String::as_str) != Some(DIR) {
        parts.insert(0, DIR.to_string());
    }
    parts
}

/// Strip URLs from `reqwest::Error` so access tokens, upload session URIs, and
/// remote layouts never leak into logs or error reports.
pub(crate) fn without_url(err: reqwest::Error, what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what}: {}", err.without_url())
}

pub(crate) fn dir_cache_key(segments: &[String]) -> String {
    format!("d:{}", segments.join("/"))
}

pub(crate) fn file_cache_key(segments: &[String]) -> String {
    format!("f:{}", segments.join("/"))
}

pub(crate) fn is_stale_status(status: StatusCode) -> bool {
    status == StatusCode::NOT_FOUND || status == StatusCode::GONE
}

pub(crate) fn validate_leaf_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        bail!("Invalid Google Drive file name '{name}'");
    }
    Ok(())
}

pub(crate) fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for b in segment.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub(crate) fn resolve_location(request_url: &str, location: &str) -> Result<String> {
    let base = url::Url::parse(request_url).context("Invalid Google Drive upload URL")?;
    let joined = base
        .join(location)
        .context("Invalid Google Drive resumable Location header")?;
    if joined.scheme() != base.scheme()
        || joined.host_str() != base.host_str()
        || joined.port_or_known_default() != base.port_or_known_default()
    {
        bail!("Google Drive resumable Location header points to a different origin or scheme");
    }
    Ok(joined.into())
}

/// Parse a Drive `308 Resume Incomplete` `Range: bytes=0-<last>` header and
/// return the next byte offset (`last + 1`).
pub(crate) fn parse_range_next_offset(header: &str) -> Option<u64> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start_str, end_str) = spec.split_once('-')?;
    let start: u64 = start_str.trim().parse().ok()?;
    if start != 0 {
        return None;
    }
    let end: u64 = end_str.trim().parse().ok()?;
    end.checked_add(1)
}

pub(crate) async fn read_full_chunk(file: &mut tokio::fs::File, buf: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let Some(slice) = buf.get_mut(filled..) else {
            break;
        };
        let n = file
            .read(slice)
            .await
            .context("Cannot read local file during Google Drive upload")?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

pub(crate) async fn read_bounded_body(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        bail!("Google Drive file exceeds maximum size ({max_bytes} bytes)");
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| without_url(e, "Google Drive download interrupted"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            bail!("Google Drive file exceeds maximum size ({max_bytes} bytes)");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub(crate) async fn stream_to_part_and_rename(
    mut resp: reqwest::Response,
    to: &Path,
) -> Result<()> {
    let mut part_os = to.as_os_str().to_os_string();
    part_os.push(".irori-part");
    let part = PathBuf::from(part_os);

    let write_res: Result<()> = async {
        let mut file = tokio::fs::File::create(&part)
            .await
            .with_context(|| format!("Cannot write {}", part.display()))?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| without_url(e, "Google Drive download interrupted"))?
        {
            file.write_all(&chunk)
                .await
                .with_context(|| format!("Cannot write {}", part.display()))?;
        }
        file.flush()
            .await
            .with_context(|| format!("Cannot flush {}", part.display()))?;
        Ok(())
    }
    .await;

    if let Err(err) = write_res {
        if let Err(rm_err) = tokio::fs::remove_file(&part).await
            && rm_err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(
                "Failed removing partial download {}: {rm_err}",
                part.display()
            );
        }
        return Err(err);
    }

    tokio::fs::rename(&part, to)
        .await
        .with_context(|| format!("Cannot move download to {}", to.display()))?;
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
pub(crate) struct FileIdResponse {
    pub(crate) id: String,
}

/// Distinguishes a stale cached Drive ID (404/410) from a hard failure so
/// callers can invalidate the cache and retry once cleanly.
pub(crate) enum DriveOutcome<T> {
    Ok(T),
    NotFound,
}

impl GoogleDrive {
    /// Execute an authenticated Drive request, retrying once after a forced
    /// single-flight token refresh if Drive answers HTTP 401.
    pub(crate) async fn send_authed<F>(&self, build: F) -> Result<reqwest::Response>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let token = self.access_token(None).await?;
        let resp = build(&token)
            .send()
            .await
            .map_err(|e| without_url(e, "Could not reach Google Drive"))?;
        if resp.status() != StatusCode::UNAUTHORIZED {
            return Ok(resp);
        }
        let refreshed = self.access_token(Some(&token)).await?;
        build(&refreshed)
            .send()
            .await
            .map_err(|e| without_url(e, "Could not reach Google Drive"))
    }

    pub(crate) async fn patch_media(
        &self,
        file_id: &str,
        bytes: &[u8],
    ) -> Result<DriveOutcome<String>> {
        let url = format!(
            "{}/files/{}?uploadType=media&fields=id",
            self.upload_base(),
            encode_segment(file_id)
        );
        let resp = self
            .send_authed(|token| {
                irori_core_io::http::client()
                    .patch(&url)
                    .bearer_auth(token)
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(bytes.to_vec())
            })
            .await?;
        let status = resp.status();
        if is_stale_status(status) {
            return Ok(DriveOutcome::NotFound);
        }
        if !status.is_success() {
            bail!("Google Drive file update failed with HTTP {status}");
        }
        let parsed: FileIdResponse = resp
            .json()
            .await
            .map_err(|e| without_url(e, "Invalid Google Drive update response"))?;
        Ok(DriveOutcome::Ok(parsed.id))
    }

    pub(crate) async fn create_multipart(
        &self,
        parent_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<DriveOutcome<String>> {
        let boundary = format!("irori_{}", uuid::Uuid::new_v4().simple());
        let meta_bytes = serde_json::to_vec(&serde_json::json!({
            "name": name,
            "parents": [parent_id],
        }))
        .context("Cannot encode file metadata")?;
        let mut body = Vec::with_capacity(meta_bytes.len() + bytes.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
        body.extend_from_slice(&meta_bytes);
        body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/json\r\n\r\n");
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let url = format!(
            "{}/files?uploadType=multipart&fields=id",
            self.upload_base()
        );
        let content_type = format!("multipart/related; boundary={boundary}");
        let resp = self
            .send_authed(|token| {
                irori_core_io::http::client()
                    .post(&url)
                    .bearer_auth(token)
                    .header(reqwest::header::CONTENT_TYPE, &content_type)
                    .body(body.clone())
            })
            .await?;
        let status = resp.status();
        if is_stale_status(status) {
            return Ok(DriveOutcome::NotFound);
        }
        if !status.is_success() {
            bail!("Google Drive multipart upload failed for '{name}' with HTTP {status}");
        }
        let parsed: FileIdResponse = resp
            .json()
            .await
            .map_err(|e| without_url(e, "Invalid Google Drive upload response"))?;
        Ok(DriveOutcome::Ok(parsed.id))
    }
}

pub(crate) async fn parse_optional_id(resp: reqwest::Response) -> Option<String> {
    let bytes = match resp.bytes().await {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::debug!(
                "Could not read upload completion response: {}",
                err.without_url()
            );
            return None;
        }
    };
    serde_json::from_slice::<FileIdResponse>(&bytes)
        .ok()
        .map(|r| r.id)
        .filter(|id| !id.is_empty())
}
