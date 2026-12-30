//! Optional cloud debrid adapters (`Real-Debrid`, `TorBox`, `AllDebrid`) for
//! resolving `.torrent` files and `magnet:` URIs into direct HTTPS downloads.
//!
//! All requests stay strictly opt-in (zero startup traffic), cap API response
//! bodies, strip URLs from `reqwest` errors via [`reqwest::Error::without_url`]
//! so API keys never appear in logs or UI messages, and support injectable base
//! URLs for deterministic offline tests.

mod alldebrid;
mod real_debrid;
mod torbox;

#[cfg(test)]
mod tests;

use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use futures::StreamExt as _;
use irori_core::cmd_spec::CancellationToken;
use irori_settings_schema::DebridProvider;
use serde::de::DeserializeOwned;

/// Maximum accepted JSON payload from a debrid API endpoint (8 MiB).
const MAX_API_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum number of individual files extracted from one debrid torrent response.
pub(crate) const MAX_RESOLVED_FILES: usize = 4_096;

/// Verified account summary returned by a debrid provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebridAccountInfo {
    pub provider: DebridProvider,
    pub username: Option<String>,
    pub is_premium: bool,
    /// Remaining premium days when reported by the provider.
    pub days_remaining: Option<u32>,
    /// Optional human-readable plan tier (e.g. `"Pro"`, `"Essential"`).
    pub plan_label: Option<String>,
}

/// One resolved direct HTTPS file ready to hand to `irori-depot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebridResolvedFile {
    /// Sanitized `/`-separated relative path inside the torrent (or bare filename).
    pub relative_path: String,
    /// Direct HTTPS download URL returned by the provider.
    pub download_url: String,
    /// File size in bytes (`0` when unknown).
    pub size_bytes: u64,
}

/// Live status of a torrent submitted to a cloud debrid provider.
#[derive(Debug, Clone, PartialEq)]
pub enum DebridRemoteStatus {
    /// Provider is converting a magnet or preparing metadata / links.
    Resolving { title: Option<String> },
    /// Provider is downloading/caching the torrent on its cloud servers.
    Caching {
        title: Option<String>,
        progress_pct: f32,
        speed_bytes_per_sec: Option<u64>,
    },
    /// Torrent is cached and direct HTTPS links have been unrestricted.
    Ready {
        title: String,
        files: Vec<DebridResolvedFile>,
    },
    /// Provider reported a terminal torrent error.
    Failed(String),
}

/// Progress update emitted while [`DebridClient::resolve_until_ready`] runs.
#[derive(Debug, Clone)]
pub struct DebridProgressUpdate {
    pub remote_id: String,
    pub caching: bool,
    pub progress_pct: Option<f32>,
    pub speed_bytes_per_sec: Option<u64>,
    pub title: Option<String>,
}

/// Final cloud resolution result ready for local HTTPS download via `irori-depot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebridResolution {
    pub remote_id: String,
    pub title: String,
    pub files: Vec<DebridResolvedFile>,
}

/// Input submitted to a cloud debrid provider.
#[derive(Debug, Clone, Copy)]
pub enum DebridSource<'a> {
    Magnet(&'a str),
    TorrentBytes { filename: &'a str, bytes: &'a [u8] },
}

/// Official browser page where the user can obtain an API key for `provider`.
pub const fn api_key_page_url(provider: DebridProvider) -> Option<&'static str> {
    match provider {
        DebridProvider::Off => None,
        DebridProvider::RealDebrid => Some("https://real-debrid.com/apitoken"),
        DebridProvider::TorBox => Some("https://torbox.app/settings"),
        DebridProvider::AllDebrid => Some("https://alldebrid.com/apikeys"),
    }
}

/// Outbound API host for `provider` (for security notices and UI tooltips).
pub const fn api_host(provider: DebridProvider) -> Option<&'static str> {
    match provider {
        DebridProvider::Off => None,
        DebridProvider::RealDebrid => Some("api.real-debrid.com"),
        DebridProvider::TorBox => Some("api.torbox.app"),
        DebridProvider::AllDebrid => Some("api.alldebrid.com"),
    }
}

/// Validate a user-supplied debrid API key before storing or sending it.
pub fn validate_api_key(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("API key cannot be empty");
    }
    if trimmed.len() > 512 {
        bail!("API key is unexpectedly long");
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || !c.is_ascii())
    {
        bail!("API key contains invalid characters");
    }
    Ok(trimmed.to_string())
}

/// Provider-dispatched async HTTP client for cloud debrid operations.
#[derive(Clone)]
pub struct DebridClient {
    provider: DebridProvider,
    api_key: String,
    base_url: String,
    poll_interval_override: Option<Duration>,
}

impl DebridClient {
    /// Construct a client targeting the provider's official HTTPS API endpoint.
    pub fn new(provider: DebridProvider, api_key: String) -> Result<Self> {
        let base_url = match provider {
            DebridProvider::Off => bail!("Cloud debrid is turned off"),
            DebridProvider::RealDebrid => real_debrid::DEFAULT_BASE_URL,
            DebridProvider::TorBox => torbox::DEFAULT_BASE_URL,
            DebridProvider::AllDebrid => alldebrid::DEFAULT_BASE_URL,
        };
        Self::with_base_url(provider, api_key, base_url)
    }

    /// Construct a client targeting a custom base URL (used by offline tests).
    pub fn with_base_url(
        provider: DebridProvider,
        api_key: String,
        base_url: impl Into<String>,
    ) -> Result<Self> {
        if !provider.is_active() {
            bail!("Cloud debrid is turned off");
        }
        let api_key = validate_api_key(&api_key)?;
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Ok(Self {
            provider,
            api_key,
            base_url,
            poll_interval_override: None,
        })
    }

    /// Override poll interval between status checks (used by offline tests).
    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval_override = Some(interval);
        self
    }

    pub fn provider(&self) -> DebridProvider {
        self.provider
    }

    /// Verify credentials and return account tier / remaining premium days.
    pub async fn verify_account(&self, cancel: &CancellationToken) -> Result<DebridAccountInfo> {
        match self.provider {
            DebridProvider::Off => bail!("Cloud debrid is turned off"),
            DebridProvider::RealDebrid => {
                real_debrid::verify_account(&self.base_url, &self.api_key, cancel).await
            }
            DebridProvider::TorBox => {
                torbox::verify_account(&self.base_url, &self.api_key, cancel).await
            }
            DebridProvider::AllDebrid => {
                alldebrid::verify_account(&self.base_url, &self.api_key, cancel).await
            }
        }
    }

    /// Submit a magnet URI or `.torrent` payload and return the provider's remote ID.
    pub async fn submit_source(
        &self,
        source: DebridSource<'_>,
        cancel: &CancellationToken,
    ) -> Result<String> {
        match self.provider {
            DebridProvider::Off => bail!("Cloud debrid is turned off"),
            DebridProvider::RealDebrid => {
                real_debrid::submit_source(&self.base_url, &self.api_key, source, cancel).await
            }
            DebridProvider::TorBox => {
                torbox::submit_source(&self.base_url, &self.api_key, source, cancel).await
            }
            DebridProvider::AllDebrid => {
                alldebrid::submit_source(&self.base_url, &self.api_key, source, cancel).await
            }
        }
    }

    /// Poll a remote torrent ID once, selecting files and unrestricting links when ready.
    pub async fn poll_status(
        &self,
        remote_id: &str,
        selected_files: &[usize],
        cancel: &CancellationToken,
    ) -> Result<DebridRemoteStatus> {
        match self.provider {
            DebridProvider::Off => bail!("Cloud debrid is turned off"),
            DebridProvider::RealDebrid => {
                real_debrid::poll_status(
                    &self.base_url,
                    &self.api_key,
                    remote_id,
                    selected_files,
                    cancel,
                )
                .await
            }
            DebridProvider::TorBox => {
                torbox::poll_status(
                    &self.base_url,
                    &self.api_key,
                    remote_id,
                    selected_files,
                    cancel,
                )
                .await
            }
            DebridProvider::AllDebrid => {
                alldebrid::poll_status(
                    &self.base_url,
                    &self.api_key,
                    remote_id,
                    selected_files,
                    cancel,
                )
                .await
            }
        }
    }

    /// Best-effort deletion of a remote torrent slot on the provider.
    pub async fn delete_remote(&self, remote_id: &str) -> Result<()> {
        let cancel = CancellationToken::new();
        match self.provider {
            DebridProvider::Off => Ok(()),
            DebridProvider::RealDebrid => {
                real_debrid::delete_remote(&self.base_url, &self.api_key, remote_id, &cancel).await
            }
            DebridProvider::TorBox => {
                torbox::delete_remote(&self.base_url, &self.api_key, remote_id, &cancel).await
            }
            DebridProvider::AllDebrid => {
                alldebrid::delete_remote(&self.base_url, &self.api_key, remote_id, &cancel).await
            }
        }
    }

    /// Submit (or resume an existing `remote_id`) and wait until direct HTTPS
    /// download links are ready, using stepped polling (`2s -> 3s -> 5s`) with
    /// immediate cancellation support and zero idle CPU when no download runs.
    pub async fn resolve_until_ready(
        &self,
        existing_remote_id: Option<&str>,
        source: DebridSource<'_>,
        selected_files: &[usize],
        cancel: &CancellationToken,
        mut on_update: impl FnMut(DebridProgressUpdate),
    ) -> Result<DebridResolution> {
        let mut remote_id = match existing_remote_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(existing) => existing.to_string(),
            None => {
                let id = self.submit_source(source, cancel).await?;
                on_update(DebridProgressUpdate {
                    remote_id: id.clone(),
                    caching: false,
                    progress_pct: None,
                    speed_bytes_per_sec: None,
                    title: None,
                });
                id
            }
        };

        let mut re_submitted = existing_remote_id.is_none();
        let mut poll_count: u32 = 0;

        loop {
            if cancel.is_cancelled() {
                bail!("cancelled");
            }
            let status = match self.poll_status(&remote_id, selected_files, cancel).await {
                Ok(status) => status,
                Err(err) if !re_submitted && is_not_found_error(&err) => {
                    re_submitted = true;
                    remote_id = self.submit_source(source, cancel).await?;
                    on_update(DebridProgressUpdate {
                        remote_id: remote_id.clone(),
                        caching: false,
                        progress_pct: None,
                        speed_bytes_per_sec: None,
                        title: None,
                    });
                    continue;
                }
                Err(err) => return Err(err),
            };

            match status {
                DebridRemoteStatus::Ready { title, files } => {
                    if files.is_empty() {
                        bail!(
                            "{} returned no downloadable files for this torrent",
                            self.provider.display_name()
                        );
                    }
                    return Ok(DebridResolution {
                        remote_id,
                        title,
                        files,
                    });
                }
                DebridRemoteStatus::Failed(reason) => bail!("{reason}"),
                DebridRemoteStatus::Resolving { title } => {
                    on_update(DebridProgressUpdate {
                        remote_id: remote_id.clone(),
                        caching: false,
                        progress_pct: None,
                        speed_bytes_per_sec: None,
                        title,
                    });
                }
                DebridRemoteStatus::Caching {
                    title,
                    progress_pct,
                    speed_bytes_per_sec,
                } => {
                    on_update(DebridProgressUpdate {
                        remote_id: remote_id.clone(),
                        caching: true,
                        progress_pct: Some(progress_pct.clamp(0.0, 100.0)),
                        speed_bytes_per_sec,
                        title,
                    });
                }
            }

            poll_count = poll_count.saturating_add(1);
            let delay = self.poll_interval_override.unwrap_or_else(|| {
                if poll_count <= 5 {
                    Duration::from_secs(2)
                } else if poll_count <= 15 {
                    Duration::from_secs(3)
                } else {
                    Duration::from_secs(5)
                }
            });

            tokio::select! {
                biased;
                () = cancel.cancelled() => bail!("cancelled"),
                () = tokio::time::sleep(delay) => {}
            }
        }
    }
}

/// Marker error indicating a previously persisted `remote_id` no longer exists
/// on the provider (so resume can cleanly re-submit the source).
#[derive(Debug)]
pub(crate) struct RemoteNotFound;

impl std::fmt::Display for RemoteNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("remote torrent not found")
    }
}

impl std::error::Error for RemoteNotFound {}

fn is_not_found_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| cause.is::<RemoteNotFound>())
}

/// Send an HTTP request while honoring `cancel` and stripping the request URL
/// from any transport error so query tokens never leak into logs or UI strings.
pub(crate) async fn send_cancellable(
    req: reqwest::RequestBuilder,
    cancel: &CancellationToken,
    label: &str,
) -> Result<reqwest::Response> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => bail!("cancelled"),
        res = req.send() => res.map_err(|err| anyhow::Error::new(err.without_url()))
            .with_context(|| format!("{label} request failed")),
    }
}

/// Read an HTTP response body with a strict upper bound and decode JSON.
pub(crate) async fn read_capped_json<T: DeserializeOwned>(
    resp: reqwest::Response,
    cancel: &CancellationToken,
    label: &str,
) -> Result<T> {
    let bytes = read_capped_bytes(resp, cancel, label).await?;
    serde_json::from_slice(&bytes).with_context(|| format!("Invalid JSON response from {label}"))
}

/// Read an HTTP response body into memory up to [`MAX_API_RESPONSE_BYTES`].
pub(crate) async fn read_capped_bytes(
    resp: reqwest::Response,
    cancel: &CancellationToken,
    label: &str,
) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length()
        && len as usize > MAX_API_RESPONSE_BYTES
    {
        bail!("{label} response exceeded maximum allowed size");
    }
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            () = cancel.cancelled() => bail!("cancelled"),
            chunk = stream.next() => chunk,
        };
        let Some(chunk) = next else {
            break;
        };
        let chunk = chunk
            .map_err(|err| anyhow::Error::new(err.without_url()))
            .with_context(|| format!("Reading {label} response failed"))?;
        if out.len().saturating_add(chunk.len()) > MAX_API_RESPONSE_BYTES {
            bail!("{label} response exceeded maximum allowed size");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Sanitize a provider-supplied relative file path into safe `/`-separated
/// segments without traversal (`..`), drive prefixes, or leading slashes.
pub(crate) fn sanitize_relative_path(raw: &str) -> Option<String> {
    let mut parts = Vec::new();
    for segment in raw.split(['/', '\\']) {
        let trimmed = segment.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            continue;
        }
        let clean = irori_core_io::fs_part::sanitize_download_name(trimmed);
        if clean.is_empty() || clean == "." || clean == ".." {
            continue;
        }
        parts.push(clean);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Minimal pure-Rust RFC 7578 `multipart/form-data` builder so `.torrent`
/// uploads need no extra `reqwest` feature flags.
pub(crate) struct MultipartBuilder {
    boundary: String,
    body: Vec<u8>,
}

impl MultipartBuilder {
    pub(crate) fn new() -> Self {
        Self {
            boundary: format!("irori-boundary-{}", uuid::Uuid::new_v4().simple()),
            body: Vec::new(),
        }
    }

    pub(crate) fn add_text(&mut self, name: &str, value: &str) {
        self.body.extend_from_slice(b"--");
        self.body.extend_from_slice(self.boundary.as_bytes());
        self.body
            .extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        self.body.extend_from_slice(name.as_bytes());
        self.body.extend_from_slice(b"\"\r\n\r\n");
        self.body.extend_from_slice(value.as_bytes());
        self.body.extend_from_slice(b"\r\n");
    }

    pub(crate) fn add_file(
        &mut self,
        name: &str,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
    ) {
        let safe_name = irori_core_io::fs_part::sanitize_download_name(filename).replace('"', "_");
        self.body.extend_from_slice(b"--");
        self.body.extend_from_slice(self.boundary.as_bytes());
        self.body
            .extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        self.body.extend_from_slice(name.as_bytes());
        self.body.extend_from_slice(b"\"; filename=\"");
        self.body.extend_from_slice(safe_name.as_bytes());
        self.body.extend_from_slice(b"\"\r\nContent-Type: ");
        self.body.extend_from_slice(content_type.as_bytes());
        self.body.extend_from_slice(b"\r\n\r\n");
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
    }

    pub(crate) fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(b"--");
        self.body.extend_from_slice(self.boundary.as_bytes());
        self.body.extend_from_slice(b"--\r\n");
        let content_type = format!("multipart/form-data; boundary={}", self.boundary);
        (content_type, self.body)
    }
}

/// Compute whole remaining days from a Unix timestamp in the future.
pub(crate) fn days_until_unix(until_unix: i64) -> Option<u32> {
    let now = irori_core::util::unix_now() as i64;
    let remaining_secs = until_unix.saturating_sub(now);
    (remaining_secs > 0).then_some((remaining_secs / 86_400) as u32)
}

/// Compute whole remaining days from an RFC 3339 / ISO 8601 timestamp string
/// (reads the leading `YYYY-MM-DD` date prefix without external crate deps).
pub(crate) fn days_until_rfc3339(raw: &str) -> Option<u32> {
    let prefix = raw.trim().get(..10)?;
    let mut parts = prefix.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's days-from-civil algorithm (days since 1970-01-01).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe as i64 - 719_468;
    days_until_unix(days_since_epoch.saturating_mul(86_400))
}
