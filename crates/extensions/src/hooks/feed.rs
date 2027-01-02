//! `feed.items` extension hook dispatch for Discover gaming news feeds.

use std::net::IpAddr;
use std::time::Duration;

use irori_core::cmd_spec::CancellationToken;
use serde::Deserialize;
use serde_json::{Value, json};
use url::{Host, Url};

use crate::ext_host::{ExtHostManager, ExtensionManifest};

use super::FeedItemRecord;

pub const FEED_HOOK_TIMEOUT_MS: u64 = 5_000;
const FEED_HOOK_TIMEOUT: Duration = Duration::from_millis(FEED_HOOK_TIMEOUT_MS);
pub const MAX_FEED_ITEMS_PER_EXTENSION: usize = 50;
const MAX_RAW_FEED_ITEMS_SCANNED: usize = 250;
pub const MAX_FEED_TITLE_CHARS: usize = 256;
pub const MAX_FEED_SUMMARY_CHARS: usize = 1_024;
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
        self.queries
            .feeds
            .fetch(
                self,
                || Ok(json!({"max_items": MAX_FEED_ITEMS_PER_EXTENSION})),
                timeout.min(FEED_HOOK_TIMEOUT),
                cancel,
                parse_feed_items_response,
            )
            .await
    }
}

fn parse_feed_items_response(manifest: &ExtensionManifest, value: Value) -> Vec<FeedItemRecord> {
    let raw_items = match value {
        Value::Null => return Vec::new(),
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("items") {
            Some(Value::Array(items)) => items,
            Some(Value::Null) | None => return Vec::new(),
            Some(_) => {
                tracing::warn!(ext_id = %manifest.id, "feed.items hook returned non-array `items`; ignoring");
                return Vec::new();
            }
        },
        _ => {
            tracing::warn!(ext_id = %manifest.id, "feed.items hook returned unexpected JSON shape; ignoring");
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
        if let Some(rec) = sanitize_feed_item(&manifest.id, default_source.as_deref(), raw) {
            out.push(rec);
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
        Value::Number(n) => n
            .as_u64()
            .map(|u| u.to_string())
            .or_else(|| n.as_i64().filter(|&v| v >= 0).map(|v| v.to_string())),
        _ => None,
    }
}

pub(crate) fn validate_public_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_FEED_URL_BYTES
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let ok = match parsed.host()? {
        Host::Ipv4(v4) => irori_core_io::http::is_global_ip(IpAddr::V4(v4)),
        Host::Ipv6(v6) => irori_core_io::http::is_global_ip(IpAddr::V6(v6)),
        Host::Domain(d) => is_public_domain_name(d),
    };
    ok.then(|| parsed.to_string())
}

fn is_public_domain_name(domain: &str) -> bool {
    let lower = domain.trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty()
        || !lower.contains('.')
        || lower == "localhost"
        || [
            ".localhost",
            ".local",
            ".localdomain",
            ".internal",
            ".home.arpa",
            ".lan",
        ]
        .iter()
        .any(|s| lower.ends_with(s))
    {
        return false;
    }
    lower
        .parse::<IpAddr>()
        .map_or(true, irori_core_io::http::is_global_ip)
}

fn sanitize_optional_text(raw: &str, max_chars: usize) -> Option<String> {
    let clean = sanitize_text(raw, max_chars);
    (!clean.is_empty()).then_some(clean)
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    let (mut out, mut last_space, mut count) = (String::new(), true, 0usize);
    for ch in raw.chars() {
        let mapped = if ch.is_whitespace() {
            ' '
        } else if ch.is_control() {
            continue;
        } else {
            ch
        };
        if mapped == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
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
