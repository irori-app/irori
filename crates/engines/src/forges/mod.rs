//! Release fetchers and parsers for upstream software forges and download
//! indices: GitHub, GitLab, Forgejo/Gitea, the libretro buildbot, and HTML
//! download pages.
//!
//! GitHub routes through [`irori_core_io::github_releases`] for Atom feed
//! pre-checks and shared API rate-limit budgets. GitLab, Forgejo, Buildbot,
//! and Page use persisted `ETag` / `If-Modified-Since` conditional HTTP
//! validators (`<cache>/engines/http-validators.json`) so unchanged sources
//! return `304 Not Modified` without re-downloading payloads.

pub mod buildbot;
pub mod forgejo;
pub mod github;
pub mod gitlab;
pub mod page;
pub mod probe;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::{Deserialize, Serialize};

use crate::manifest::ReleaseChannel;

/// Safety cap on a single forge API or HTML index response.
pub(crate) const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

static VALIDATORS_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ValidatorEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_modified: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ValidatorStore {
    entries: BTreeMap<String, ValidatorEntry>,
}

/// Outcome of a conditional HTTP GET with persisted `ETag` / `Last-Modified`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConditionalText {
    NotModified,
    NotFound,
    Updated(String),
}

fn validators_file() -> PathBuf {
    crate::dirs::cache().join("http-validators.json")
}

/// Fetch `url` as UTF-8 text, sending saved `If-None-Match` and
/// `If-Modified-Since` headers when `has_cached` is true.
pub(crate) async fn fetch_conditional_text(
    url: &str,
    cache_key: &str,
    has_cached: bool,
) -> Result<ConditionalText> {
    fetch_conditional_text_at(url, cache_key, has_cached, &validators_file()).await
}

/// Offline-testable variant of [`fetch_conditional_text`] with an explicit
/// validator state file path.
pub(crate) async fn fetch_conditional_text_at(
    url: &str,
    cache_key: &str,
    has_cached: bool,
    state_path: &Path,
) -> Result<ConditionalText> {
    let parsed = url::Url::parse(url).context("invalid release source URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("release source URL must use http or https");
    }
    let host = parsed.host_str().unwrap_or("server").to_string();

    let saved = if has_cached {
        let _guard = VALIDATORS_LOCK.lock();
        let store: ValidatorStore = json_store::read_or_default(state_path);
        store.entries.get(cache_key).cloned()
    } else {
        None
    };

    let mut req = irori_core_io::http::client()
        .get(parsed)
        .timeout(REQUEST_TIMEOUT);
    if let Some(entry) = &saved {
        if let Some(etag) = entry.etag.as_deref().filter(|s| !s.is_empty()) {
            req = req.header(IF_NONE_MATCH, etag);
        }
        if let Some(lm) = entry.last_modified.as_deref().filter(|s| !s.is_empty()) {
            req = req.header(IF_MODIFIED_SINCE, lm);
        }
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("could not reach {host}"))?;

    let status = resp.status();
    let new_etag = header_str(resp.headers(), ETAG);
    let new_lm = header_str(resp.headers(), LAST_MODIFIED);

    if status == StatusCode::NOT_MODIFIED && has_cached {
        save_validators(state_path, cache_key, new_etag, new_lm);
        return Ok(ConditionalText::NotModified);
    }
    if status == StatusCode::NOT_FOUND {
        return Ok(ConditionalText::NotFound);
    }
    if !status.is_success() {
        bail!("{host} answered HTTP {}", status.as_u16());
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_RESPONSE_BYTES
    {
        bail!("{host} response exceeded safety size limit");
    }

    let mut raw = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .with_context(|| format!("reading response from {host}"))?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            bail!("{host} response exceeded safety size limit");
        }
        raw.extend_from_slice(&chunk);
    }

    let text = String::from_utf8(raw)
        .with_context(|| format!("unexpected non-UTF-8 answer from {host}"))?;
    save_validators(state_path, cache_key, new_etag, new_lm);
    Ok(ConditionalText::Updated(text))
}

fn header_str(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() < 300)
        .map(str::to_owned)
}

fn save_validators(
    state_path: &Path,
    cache_key: &str,
    etag: Option<String>,
    last_modified: Option<String>,
) {
    if etag.is_none() && last_modified.is_none() {
        return;
    }
    let _guard = VALIDATORS_LOCK.lock();
    let mut store: ValidatorStore = json_store::read_or_default(state_path);
    let entry = store.entries.entry(cache_key.to_string()).or_default();
    if let Some(etag) = etag {
        entry.etag = Some(etag);
    }
    if let Some(lm) = last_modified {
        entry.last_modified = Some(lm);
    }
    if let Err(e) = json_store::write(state_path, &store) {
        tracing::warn!("saving forge HTTP validators: {e:#}");
    }
}

/// Extract the `YYYY-MM-DD` prefix from an ISO-8601 timestamp.
pub(crate) fn date_of(stamp: Option<&str>) -> Option<String> {
    stamp.and_then(|s| s.get(..10)).map(str::to_string)
}

/// Normalize a SHA-256 digest field such as GitHub's `"sha256:<64 hex>"` into
/// a lowercase 64-character hex string.
pub(crate) fn normalize_sha256_digest(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    let hex_part = raw
        .strip_prefix("sha256:")
        .or_else(|| raw.strip_prefix("SHA256:"))
        .unwrap_or(raw);
    (hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex_part.to_ascii_lowercase())
}

/// Check whether a release with `prerelease` flag passes `channel`.
pub(crate) fn channel_accepts(channel: ReleaseChannel, prerelease: bool) -> bool {
    match channel {
        ReleaseChannel::Stable => !prerelease,
        ReleaseChannel::Prerelease | ReleaseChannel::Rolling => true,
    }
}

/// Check whether `tag` matches an optional compiled `tag_pattern`.
pub(crate) fn tag_matches(tag: &str, tag_re: Option<&Regex>) -> bool {
    tag_re.is_none_or(|re| re.is_match(tag))
}

/// Derive a comparable version string from `tag` and build timestamps.
/// Rolling releases or non-numeric tags (`latest`, `continuous`) use the
/// asset/release date (`YYYY-MM-DD`).
pub(crate) fn version_from_tag(
    tag: &str,
    asset_updated: Option<&str>,
    published_at: Option<&str>,
    channel: ReleaseChannel,
) -> String {
    if channel != ReleaseChannel::Rolling && tag.chars().any(|c| c.is_ascii_digit()) {
        tag.trim_start_matches(['v', 'V', '.']).to_string()
    } else {
        date_of(asset_updated)
            .or_else(|| date_of(published_at))
            .unwrap_or_else(|| tag.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};

    #[test]
    fn normalizes_sha256_digests() {
        let hex64 = "A".repeat(64);
        assert_eq!(
            normalize_sha256_digest(Some(&format!("sha256:{hex64}"))),
            Some("a".repeat(64))
        );
        assert_eq!(normalize_sha256_digest(Some("sha1:1234")), None);
        assert_eq!(normalize_sha256_digest(None), None);
    }

    #[tokio::test]
    async fn conditional_fetch_persists_etag_and_last_modified_and_handles_304() {
        let server = TestServer::start(|req| {
            let matches_etag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"v42\"");
            let matches_lm = req.headers.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("if-modified-since") && v == "Wed, 21 Oct 2026 07:28:00 GMT"
            });
            if matches_etag && matches_lm {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("ETag".into(), "\"v42\"".into()),
                        (
                            "Last-Modified".into(),
                            "Wed, 21 Oct 2026 07:28:00 GMT".into(),
                        ),
                    ],
                    body: b"fresh-body".to_vec(),
                    ..Default::default()
                }
            }
        });
        let tmp = tempfile::tempdir().unwrap();
        let state_path = tmp.path().join("validators.json");
        let url = server.url("/releases");

        let first = fetch_conditional_text_at(&url, "forge:test", false, &state_path)
            .await
            .unwrap();
        assert_eq!(first, ConditionalText::Updated("fresh-body".into()));

        let second = fetch_conditional_text_at(&url, "forge:test", true, &state_path)
            .await
            .unwrap();
        assert_eq!(second, ConditionalText::NotModified);
    }
}
