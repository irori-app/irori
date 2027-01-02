//! Disk-cached weekly trending chart (`https://recomplauncher.com/trending.json`)
//! with conditional `ETag` / `If-Modified-Since` validation.

use std::io::BufReader;

use irori_core_io::{json_store, net};
use irori_recomp_api::{
    DEFAULT_CATALOG_URL, DEFAULT_TRENDING_URL, TrendingFeed, TrendingFetchStatus,
};

use super::{CATALOG_FRESH_SECS, HttpValidators, file_age_secs, touch_mtime};
use crate::records::Layout;

/// Effective RecompLauncher trending chart URL: enabled by default when using
/// the default RecompLauncher catalog URL, disabled when a custom catalog URL
/// or offline test `layout.catalog_url` is set unless `layout.trending_url` is
/// explicitly overridden.
pub(crate) fn trending_url(layout: &Layout, configured_rl_url: &str) -> Option<String> {
    if let Some(over) = &layout.trending_url {
        let trimmed = over.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if layout.catalog_url.is_some() {
        return None;
    }
    let trimmed = configured_rl_url.trim();
    let is_default = trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_CATALOG_URL);
    is_default.then(|| DEFAULT_TRENDING_URL.to_owned())
}

/// Read the cached weekly trending feed from disk without touching the network.
pub(crate) fn load_cached_trending(layout: &Layout) -> Option<TrendingFeed> {
    let file = std::fs::File::open(layout.trending_file()).ok()?;
    match irori_recomp_api::parse_trending_reader(BufReader::new(file)) {
        Ok(feed) if !feed.entries.is_empty() => Some(feed),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!("ignoring unreadable cached Recomp trending feed: {e:#}");
            None
        }
    }
}

/// Refresh `trending.json` when stale or forced, falling back gracefully to the
/// cached disk copy (or `None`) if offline or temporarily unreachable.
pub(crate) async fn fetch_or_cached_trending(
    layout: &Layout,
    url: &str,
    force: bool,
) -> Option<TrendingFeed> {
    let cached_path = layout.trending_file();
    let cached = load_cached_trending(layout);
    if !force
        && file_age_secs(&cached_path).is_some_and(|age| age < CATALOG_FRESH_SECS)
        && let Some(feed) = cached
    {
        return Some(feed);
    }
    if net::working_offline() {
        return cached;
    }

    let validators: HttpValidators = if cached.is_some() {
        json_store::read_or_default(&layout.trending_tag_file())
    } else {
        HttpValidators::default()
    };
    let fetch = irori_recomp_api::fetch_trending(
        &irori_core_io::http::client(),
        url,
        validators.etag.as_deref(),
        validators.last_modified.as_deref(),
    )
    .await;

    match fetch {
        Ok(TrendingFetchStatus::NotModified) => {
            if let Err(e) = touch_mtime(&cached_path) {
                tracing::debug!("touching Recomp trending mtime: {e:#}");
            }
            cached
        }
        Ok(TrendingFetchStatus::Updated {
            feed,
            raw_bytes,
            etag,
            last_modified,
        }) => {
            if let Err(e) = json_store::write_bytes(&cached_path, &raw_bytes) {
                tracing::warn!("saving Recomp trending cache: {e:#}");
            }
            if let Err(e) = json_store::write_compact(
                &layout.trending_tag_file(),
                &HttpValidators {
                    etag,
                    last_modified,
                },
            ) {
                tracing::warn!("saving Recomp trending validators: {e:#}");
            }
            (!feed.entries.is_empty()).then_some(feed)
        }
        Err(e) => {
            tracing::warn!("Recomp trending feed refresh failed; using cached copy: {e:#}");
            cached
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_test_server::{Resp, TestServer};

    #[test]
    fn trending_url_respects_custom_and_test_overrides() {
        let mut layout = Layout::default();
        assert_eq!(
            trending_url(&layout, "").as_deref(),
            Some(DEFAULT_TRENDING_URL)
        );
        assert_eq!(
            trending_url(&layout, "https://custom.example/cat.json"),
            None
        );

        layout.catalog_url = Some("http://127.0.0.1:9/pc-catalog.json".into());
        assert_eq!(trending_url(&layout, ""), None);

        layout.trending_url = Some("http://127.0.0.1:9/trending.json".into());
        assert_eq!(
            trending_url(&layout, "").as_deref(),
            Some("http://127.0.0.1:9/trending.json")
        );
    }

    #[tokio::test]
    async fn fetch_or_cached_trending_caches_and_reuses_etag_304() {
        let body = br#"{"week":"2026-12-25","entries":[{"id":"longshot","rank":1,"last":1,"move":"same"}]}"#;
        let server = TestServer::start(move |req| {
            let has_etag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"tr1\"");
            if has_etag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"tr1\"".into()),
                    ],
                    body: body.to_vec(),
                    ..Default::default()
                }
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout {
            config: tmp.path().join("config"),
            cache: tmp.path().join("cache"),
            data: tmp.path().join("data"),
            trending_url: Some(server.url("/trending.json")),
            ..Layout::default()
        };
        let url = trending_url(&layout, "").unwrap();
        let first = fetch_or_cached_trending(&layout, &url, false)
            .await
            .expect("first fetch");
        assert_eq!(first.entries.len(), 1);
        assert_eq!(first.entries[0].id, "longshot");

        let second = fetch_or_cached_trending(&layout, &url, true)
            .await
            .expect("304 cached fetch");
        assert_eq!(second.entries[0].id, "longshot");
    }
}
