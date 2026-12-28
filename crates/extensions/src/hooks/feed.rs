//! `feed.items` extension hook dispatch for Discover gaming news feeds.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use irori_core::cmd_spec::CancellationToken;
use serde::Deserialize;
use serde_json::{Value, json};
use url::{Host, Url};

use crate::ext_host::{CallCancelledError, ExtHostManager, ExtensionManifest, WorkerKey};

use super::FeedItemRecord;

/// Per-extension bounded timeout for `feed.items` hooks (5 seconds).
pub const FEED_HOOK_TIMEOUT_MS: u64 = 5_000;
const FEED_HOOK_TIMEOUT: Duration = Duration::from_millis(FEED_HOOK_TIMEOUT_MS);

/// Maximum sanitized feed items accepted from a single extension.
pub const MAX_FEED_ITEMS_PER_EXTENSION: usize = 50;
/// Maximum raw array elements inspected per extension before stopping.
const MAX_RAW_FEED_ITEMS_SCANNED: usize = 250;
/// Maximum length (in Unicode scalar values) of an item title.
pub const MAX_FEED_TITLE_CHARS: usize = 256;
/// Maximum length (in Unicode scalar values) of an item summary.
pub const MAX_FEED_SUMMARY_CHARS: usize = 1_024;
/// Maximum length (in Unicode scalar values) of an item source name.
pub const MAX_FEED_SOURCE_NAME_CHARS: usize = 128;
const MAX_FEED_ID_CHARS: usize = 256;
const MAX_FEED_PUBLISHED_AT_CHARS: usize = 64;
const MAX_FEED_URL_BYTES: usize = 2_048;

#[derive(Debug, Deserialize)]
struct RawFeedItem {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default, alias = "source_name")]
    source: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    image_url: Option<String>,
    #[serde(default)]
    published_at: Option<Value>,
}

impl ExtHostManager {
    /// Query enabled extensions implementing `feed.items`.
    ///
    /// Returns immediately with zero worker spawns when suppressed, offline,
    /// cancelled, or when no enabled extension holds `permissions.hosts`.
    /// Fans out concurrently with a bounded 5 s per-extension timeout and
    /// fail-open error handling.
    pub async fn fetch_feed_items(
        &self,
        offline_mode: bool,
        cancel: CancellationToken,
    ) -> Vec<FeedItemRecord> {
        self.fetch_feed_items_with_timeout(offline_mode, cancel, FEED_HOOK_TIMEOUT)
            .await
    }

    async fn fetch_feed_items_with_timeout(
        &self,
        offline_mode: bool,
        cancel: CancellationToken,
        timeout: Duration,
    ) -> Vec<FeedItemRecord> {
        if self.is_suppressed()
            || offline_mode
            || irori_core_io::net::working_offline()
            || cancel.is_cancelled()
        {
            return Vec::new();
        }

        let eligible: Vec<ExtensionManifest> = self
            .enabled_manifests()
            .into_iter()
            .filter(|m| !m.permissions.hosts.is_empty())
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }

        let futures: Vec<_> = eligible
            .into_iter()
            .map(|manifest| self.fetch_feed_items_for_extension(manifest, cancel.clone(), timeout))
            .collect();

        let batches = join_all(futures).await;
        batches.into_iter().flatten().collect()
    }

    async fn fetch_feed_items_for_extension(
        &self,
        manifest: ExtensionManifest,
        cancel: CancellationToken,
        timeout: Duration,
    ) -> Vec<FeedItemRecord> {
        let key = WorkerKey::default_slot(&manifest.id);
        let payload = json!({ "max_items": MAX_FEED_ITEMS_PER_EXTENSION });
        let timeout_ms = u64::try_from(timeout.as_millis())
            .unwrap_or(FEED_HOOK_TIMEOUT_MS)
            .clamp(1, FEED_HOOK_TIMEOUT_MS);
        let call =
            self.invoke_hook_for_slot(&key, "feed.items", payload, None, Some(timeout_ms), cancel);

        let raw = match tokio::time::timeout(timeout, call).await {
            Ok(Ok(value)) => value,
            Ok(Err(err)) => {
                if !CallCancelledError::is_in(&err) {
                    tracing::warn!(
                        ext_id = %manifest.id,
                        "feed.items hook failed (fail-open): {err:#}"
                    );
                }
                return Vec::new();
            }
            Err(_) => {
                tracing::warn!(
                    ext_id = %manifest.id,
                    "feed.items hook timed out after {timeout_ms} ms (fail-open)"
                );
                return Vec::new();
            }
        };

        parse_feed_items_response(&manifest, raw)
    }
}

async fn join_all<F, T>(futs: Vec<F>) -> Vec<T>
where
    F: Future<Output = T>,
{
    let mut pinned: Vec<Option<Pin<Box<F>>>> =
        futs.into_iter().map(|f| Some(Box::pin(f))).collect();
    let mut results: Vec<Option<T>> = (0..pinned.len()).map(|_| None).collect();

    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (slot, res_slot) in pinned.iter_mut().zip(results.iter_mut()) {
            if let Some(fut) = slot.as_mut() {
                match fut.as_mut().poll(cx) {
                    Poll::Ready(val) => {
                        *res_slot = Some(val);
                        *slot = None;
                    }
                    Poll::Pending => {
                        pending = true;
                    }
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;

    results.into_iter().flatten().collect()
}

fn parse_feed_items_response(manifest: &ExtensionManifest, value: Value) -> Vec<FeedItemRecord> {
    let raw_items = match value {
        Value::Null => return Vec::new(),
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("items") {
            Some(Value::Array(items)) => items,
            Some(Value::Null) | None => return Vec::new(),
            Some(_) => {
                tracing::warn!(
                    ext_id = %manifest.id,
                    "feed.items hook returned non-array `items` field; ignoring"
                );
                return Vec::new();
            }
        },
        _ => {
            tracing::warn!(
                ext_id = %manifest.id,
                "feed.items hook returned unexpected JSON shape; ignoring"
            );
            return Vec::new();
        }
    };

    let default_source = sanitize_optional_text(&manifest.name, MAX_FEED_SOURCE_NAME_CHARS);
    let mut out = Vec::with_capacity(raw_items.len().min(MAX_FEED_ITEMS_PER_EXTENSION));

    for entry in raw_items.into_iter().take(MAX_RAW_FEED_ITEMS_SCANNED) {
        if out.len() >= MAX_FEED_ITEMS_PER_EXTENSION {
            break;
        }
        let Ok(raw) = serde_json::from_value::<RawFeedItem>(entry) else {
            continue;
        };
        if let Some(record) = sanitize_feed_item(&manifest.id, default_source.as_deref(), raw) {
            out.push(record);
        }
    }

    out
}

fn sanitize_feed_item(
    ext_id: &str,
    default_source: Option<&str>,
    raw: RawFeedItem,
) -> Option<FeedItemRecord> {
    let url = validate_public_https_url(raw.url.as_deref()?)?;
    let title = sanitize_optional_text(raw.title.as_deref()?, MAX_FEED_TITLE_CHARS)?;

    let id = raw
        .id
        .as_deref()
        .and_then(|s| sanitize_optional_text(s, MAX_FEED_ID_CHARS))
        .unwrap_or_else(|| sanitize_text(&url, MAX_FEED_ID_CHARS));

    let source = raw
        .source
        .as_deref()
        .and_then(|s| sanitize_optional_text(s, MAX_FEED_SOURCE_NAME_CHARS))
        .or_else(|| default_source.map(str::to_owned));

    let summary = raw
        .summary
        .as_deref()
        .and_then(|s| sanitize_optional_text(s, MAX_FEED_SUMMARY_CHARS));

    let image_url = raw.image_url.as_deref().and_then(validate_public_https_url);

    let published_at = raw.published_at.and_then(sanitize_published_at);

    Some(FeedItemRecord {
        ext_id: ext_id.to_owned(),
        id,
        title,
        url,
        source,
        summary,
        image_url,
        published_at,
    })
}

fn sanitize_published_at(value: Value) -> Option<String> {
    match value {
        Value::String(s) => sanitize_optional_text(&s, MAX_FEED_PUBLISHED_AT_CHARS),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Some(u.to_string())
            } else {
                n.as_i64().filter(|&v| v >= 0).map(|v| v.to_string())
            }
        }
        _ => None,
    }
}

/// Strictly validate an `https://` URL targeting an explicit non-loopback,
/// non-private public host. Rejects `javascript:`, `file://`, `http://`,
/// embedded credentials, loopback/RFC1918/link-local/ULA IPs, and reserved
/// local domain names (`localhost`, `*.localhost`, `*.local`, etc.).
pub(crate) fn validate_public_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_FEED_URL_BYTES
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host()?;
    match host {
        Host::Ipv4(v4) => {
            if !irori_core_io::http::is_global_ip(IpAddr::V4(v4)) {
                return None;
            }
        }
        Host::Ipv6(v6) => {
            if !irori_core_io::http::is_global_ip(IpAddr::V6(v6)) {
                return None;
            }
        }
        Host::Domain(domain) => {
            if !is_public_domain_name(domain) {
                return None;
            }
        }
    }
    Some(parsed.to_string())
}

fn is_public_domain_name(domain: &str) -> bool {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty() || !lower.contains('.') {
        return false;
    }
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".localdomain")
        || lower.ends_with(".internal")
        || lower.ends_with(".home.arpa")
        || lower.ends_with(".lan")
    {
        return false;
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        return irori_core_io::http::is_global_ip(ip);
    }
    true
}

fn sanitize_optional_text(raw: &str, max_chars: usize) -> Option<String> {
    let clean = sanitize_text(raw, max_chars);
    if clean.is_empty() { None } else { Some(clean) }
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut last_was_space = true;
    let mut count = 0usize;

    for ch in raw.chars() {
        let mapped = if ch.is_whitespace() {
            ' '
        } else if ch.is_control() {
            continue;
        } else {
            ch
        };
        if mapped == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }
        if count >= max_chars {
            break;
        }
        out.push(mapped);
        count += 1;
    }

    while out.ends_with(' ') {
        out.pop();
    }
    out
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
