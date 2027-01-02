//! Weekly trending chart protocol (`https://recomplauncher.com/trending.json`).
//!
//! Fetches the lightweight (~4 KiB) weekly chart using conditional HTTP headers
//! (`If-None-Match` / `If-Modified-Since`) and a strict byte cap so offline
//! caches stay fresh with minimal network traffic.

use std::io::Read;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::{Deserialize, Serialize};

use crate::catalog::de::{
    enum_lenient, lenient_struct_vec, opt_string_lenient, opt_u32_lenient, string_lenient,
    u32_lenient,
};

/// Default weekly trending chart feed served by RecompLauncher.
pub const DEFAULT_TRENDING_URL: &str = "https://recomplauncher.com/trending.json";

/// Upper bound on a trending JSON payload (512 KiB).
pub const MAX_TRENDING_BYTES: usize = 512 * 1024;

const TRENDING_TIMEOUT: Duration = Duration::from_secs(15);

/// Week-over-week movement indicator emitted by `trending.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrendingMove {
    Same,
    Up,
    Down,
    New,
    Re,
    #[default]
    #[serde(other)]
    Unknown,
}

/// One ranked entry in the weekly RecompLauncher trending chart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrendingEntry {
    #[serde(deserialize_with = "string_lenient")]
    pub id: String,
    #[serde(deserialize_with = "u32_lenient")]
    pub rank: u32,
    #[serde(deserialize_with = "opt_u32_lenient")]
    pub last: Option<u32>,
    #[serde(deserialize_with = "opt_u32_lenient")]
    pub peak: Option<u32>,
    #[serde(deserialize_with = "opt_u32_lenient")]
    pub weeks: Option<u32>,
    #[serde(rename = "move", deserialize_with = "enum_lenient")]
    pub movement: TrendingMove,
}

impl TrendingEntry {
    /// Rank change relative to last week (`last - rank`, positive when moving up).
    pub fn rank_delta(&self) -> Option<i32> {
        let last = i32::try_from(self.last?).ok()?;
        let rank = i32::try_from(self.rank).ok()?;
        Some(last - rank)
    }

    /// Whether this entry newly entered or re-entered the weekly chart.
    pub fn is_new_entry(&self) -> bool {
        matches!(self.movement, TrendingMove::New | TrendingMove::Re)
    }
}

/// Top-level weekly trending chart payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrendingFeed {
    #[serde(deserialize_with = "opt_string_lenient")]
    pub week: Option<String>,
    #[serde(deserialize_with = "opt_string_lenient")]
    pub updated: Option<String>,
    #[serde(deserialize_with = "lenient_struct_vec")]
    pub entries: Vec<TrendingEntry>,
}

/// Outcome of a conditional trending chart fetch.
#[derive(Debug, Clone)]
pub enum TrendingFetchStatus {
    /// Server confirmed `304 Not Modified`; the on-disk cache remains current.
    NotModified,
    /// Fresh chart bytes validated and parsed.
    Updated {
        feed: TrendingFeed,
        raw_bytes: Vec<u8>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// Parse a trending chart JSON buffer, enforcing [`MAX_TRENDING_BYTES`].
pub(crate) fn parse_trending_bytes(bytes: &[u8]) -> Result<TrendingFeed> {
    if bytes.len() > MAX_TRENDING_BYTES {
        bail!(
            "Recomp trending feed exceeds the {} KiB safety limit",
            MAX_TRENDING_BYTES / 1024
        );
    }
    let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if !matches!(
        trimmed.iter().find(|b| !b.is_ascii_whitespace()),
        Some(b'{')
    ) {
        bail!("could not parse the Recomp trending JSON: expected a top-level JSON object");
    }
    let mut feed: TrendingFeed =
        serde_json::from_slice(trimmed).context("could not parse the Recomp trending JSON")?;
    feed.entries
        .retain(|e| !e.id.trim().is_empty() && e.rank > 0);
    Ok(feed)
}

/// Stream-parse a cached trending JSON reader, enforcing [`MAX_TRENDING_BYTES`].
pub fn parse_trending_reader<R: Read>(reader: R) -> Result<TrendingFeed> {
    let mut buf = Vec::new();
    let mut limited = reader.take(MAX_TRENDING_BYTES as u64 + 1);
    limited
        .read_to_end(&mut buf)
        .context("reading the Recomp trending feed failed")?;
    parse_trending_bytes(&buf)
}

/// Fetch and parse `trending.json` with conditional HTTP headers
/// (`If-None-Match` / `If-Modified-Since`) and a strict byte cap.
pub async fn fetch_trending(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<TrendingFetchStatus> {
    let parsed = url::Url::parse(url).context("invalid Recomp trending URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("Recomp trending URL must use http or https");
    }

    let mut req = client.get(parsed).timeout(TRENDING_TIMEOUT);
    if let Some(tag) = etag.filter(|s| !s.is_empty()) {
        req = req.header(IF_NONE_MATCH, tag);
    }
    if let Some(lm) = last_modified.filter(|s| !s.is_empty()) {
        req = req.header(IF_MODIFIED_SINCE, lm);
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("could not reach the Recomp trending feed")?;

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(TrendingFetchStatus::NotModified);
    }
    if !resp.status().is_success() {
        bail!(
            "Recomp trending feed returned HTTP {}",
            resp.status().as_u16()
        );
    }

    let max_bytes = MAX_TRENDING_BYTES as u64;
    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        bail!(
            "Recomp trending feed exceeds the {} KiB safety limit",
            MAX_TRENDING_BYTES / 1024
        );
    }

    let new_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() < 300)
        .map(str::to_owned);
    let new_lm = resp
        .headers()
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() < 300)
        .map(str::to_owned);

    let initial_cap = resp
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(MAX_TRENDING_BYTES));
    let mut raw = Vec::with_capacity(initial_cap);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading the Recomp trending feed failed")?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_TRENDING_BYTES {
            bail!(
                "Recomp trending feed exceeds the {} KiB safety limit",
                MAX_TRENDING_BYTES / 1024
            );
        }
        raw.extend_from_slice(&chunk);
    }

    let feed = parse_trending_bytes(&raw)?;
    Ok(TrendingFetchStatus::Updated {
        feed,
        raw_bytes: raw,
        etag: new_etag,
        last_modified: new_lm,
    })
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use super::*;
    use irori_test_server::{Resp, TestServer};

    const SAMPLE: &str = r#"{
        "week": "2026-12-25",
        "updated": "2026-12-26T00:54:23+00:00",
        "entries": [
            {"id": "longshot", "rank": 1, "last": 1, "peak": 1, "weeks": 6, "move": "same"},
            {"id": "mkw-recomp", "rank": 2, "last": 3, "peak": 2, "weeks": 7, "move": "up"},
            {"id": "larp", "rank": 11, "last": 5, "peak": 4, "weeks": 3, "move": "down"},
            {"id": "gen2recomped", "rank": 20, "last": null, "peak": 20, "weeks": 1, "move": "new"},
            {"id": "fable-2-recomp", "rank": 30, "last": null, "peak": 30, "weeks": 2, "move": "re"},
            {"id": "", "rank": 0, "move": "same"}
        ]
    }"#;

    #[test]
    fn parses_entries_and_computes_rank_deltas() {
        let feed = parse_trending_bytes(SAMPLE.as_bytes()).unwrap();
        assert_eq!(feed.week.as_deref(), Some("2026-12-25"));
        assert_eq!(feed.entries.len(), 5);
        assert_eq!(feed.entries[0].rank_delta(), Some(0));
        assert!(!feed.entries[0].is_new_entry());
        assert_eq!(feed.entries[1].rank_delta(), Some(1));
        assert_eq!(feed.entries[1].movement, TrendingMove::Up);
        assert_eq!(feed.entries[2].rank_delta(), Some(-6));
        assert_eq!(feed.entries[2].movement, TrendingMove::Down);
        assert_eq!(feed.entries[3].rank_delta(), None);
        assert!(feed.entries[3].is_new_entry());
        assert!(feed.entries[4].is_new_entry());
    }

    #[tokio::test]
    async fn fetch_trending_supports_etag_304_and_rejects_bad_scheme() {
        let server = TestServer::start(|req| {
            let has_etag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"t1\"");
            if has_etag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"t1\"".into()),
                    ],
                    body: SAMPLE.as_bytes().to_vec(),
                    ..Default::default()
                }
            }
        });

        let client = reqwest::Client::new();
        let url = server.url("/trending.json");
        let first = fetch_trending(&client, &url, None, None).await.unwrap();
        let etag = match first {
            TrendingFetchStatus::Updated { feed, etag, .. } => {
                assert_eq!(feed.entries.len(), 5);
                assert_eq!(etag.as_deref(), Some("\"t1\""));
                etag
            }
            TrendingFetchStatus::NotModified => panic!("expected updated trending feed"),
        };

        let second = fetch_trending(&client, &url, etag.as_deref(), None)
            .await
            .unwrap();
        assert!(matches!(second, TrendingFetchStatus::NotModified));

        let err = fetch_trending(&client, "file:///etc/passwd", None, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("http"));
    }
}
