//! Recomp catalog protocol, declarative `recomplauncher.json` manifest parsing,
//! and GitHub release asset selection.
//!
//! This crate intentionally stays independent of `irori-core`, paths, settings,
//! and UI state. Callers pass an HTTP client, endpoints, and cached HTTP
//! validators explicitly.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod consoles;
pub mod external_launchers;
pub mod manifest;
pub mod match_asset;
pub mod merge;
pub mod quiver;
pub mod trending;

use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};

pub use catalog::{
    AboutInfo, BannerInfo, BootFiles, BootKind, BootSpec, Catalog, CatalogEntry, CatalogSource,
    FileDigest, FileMode, GroupedEntry, HandheldInfo, Origin, QuiverInfo, StartIs, SupportInfo,
    TitleGroup,
};
pub use external_launchers::{
    ExternalInputCopy, ExternalInstallEntry, ExternalLaunchOptions, is_clean_abs_path,
    parse_quiver_installs, parse_recomplauncher_library,
};
pub use manifest::{Manifest, ManifestInput, ManifestStart, safe_rel_path};
pub use match_asset::{Arch, AssetKind, Os, PickedAsset, ReleaseAsset, classify_asset, pick_asset};
pub use merge::merge_catalogs;
pub use quiver::{
    DEFAULT_QUIVER_API_URL, QuiverAsset, QuiverRelease, fetch_quiver_catalog, fetch_quiver_release,
};
pub use trending::{
    DEFAULT_TRENDING_URL, MAX_TRENDING_BYTES, TrendingEntry, TrendingFeed, TrendingFetchStatus,
    TrendingMove, fetch_trending, parse_trending_reader,
};

/// Default PC recompilation catalog feed served by RecompLauncher.
pub const DEFAULT_CATALOG_URL: &str = "https://recomplauncher.com/pc-catalog.json";

/// Upper bound on a catalog JSON payload to prevent unbounded memory growth.
pub const MAX_CATALOG_BYTES: usize = 48 * 1024 * 1024;

/// Default timeout for a catalog fetch when the caller does not configure one.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);

/// Outcome of a conditional catalog fetch.
#[derive(Debug, Clone)]
pub enum FetchStatus {
    /// Server confirmed `304 Not Modified`; the on-disk cache remains current.
    NotModified,
    /// Fresh catalog bytes validated and parsed.
    Updated {
        catalog: Box<Catalog>,
        raw_bytes: Vec<u8>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// Fetch and parse a catalog JSON document with conditional HTTP headers
/// (`If-None-Match` / `If-Modified-Since`) and a strict byte limit.
pub async fn fetch_catalog(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<FetchStatus> {
    let parsed = url::Url::parse(url).context("invalid Recomp catalog URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("Recomp catalog URL must use http or https");
    }

    let mut req = client.get(parsed).timeout(CATALOG_TIMEOUT);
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
        .context("could not reach the Recomp catalog")?;

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(FetchStatus::NotModified);
    }
    if !resp.status().is_success() {
        bail!("Recomp catalog returned HTTP {}", resp.status().as_u16());
    }

    let max_bytes = MAX_CATALOG_BYTES as u64;
    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        bail!(
            "Recomp catalog exceeds the {} MiB safety limit",
            MAX_CATALOG_BYTES / (1024 * 1024)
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
        .map_or(0, |len| len.min(MAX_CATALOG_BYTES));
    let mut raw = Vec::with_capacity(initial_cap);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading the Recomp catalog failed")?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_CATALOG_BYTES {
            bail!(
                "Recomp catalog exceeds the {} MiB safety limit",
                MAX_CATALOG_BYTES / (1024 * 1024)
            );
        }
        raw.extend_from_slice(&chunk);
    }

    let catalog = Box::new(catalog::parse_bytes(&raw)?);
    Ok(FetchStatus::Updated {
        catalog,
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

    const FIXTURE: &str = r#"{
        "catalogVersion": 1,
        "platform": "pc",
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "x360", "name": "Xbox 360"}
        ],
        "titles": [
            {
                "id": "zelda-oot",
                "name": "The Legend of Zelda: Ocarina of Time",
                "origin": "n64",
                "pick": "pc:shipwright",
                "why": "Easy Setup",
                "pc": ["shipwright", "oot-alt"]
            }
        ],
        "apps": [
            {
                "id": "shipwright",
                "name": "Ship of Harkinian",
                "title": "zelda-oot",
                "origin": "n64",
                "repo": "HarbourMasters/Shipwright",
                "version": "9.3.1",
                "tag": "9.3.1",
                "stars": 5000,
                "systems": ["windows", "linux", "macos"],
                "assets": {
                    "linux": "SoH-*-Linux.appimage",
                    "windows": "SoH-*-Win64.zip"
                },
                "needs": "Your Ocarina of Time ROM",
                "boot": {
                    "kind": "portable",
                    "start": "soh.exe",
                    "start_is": "game",
                    "files": {
                        "how": "folder",
                        "folder": ".",
                        "accepts": "file",
                        "what": "Your Ocarina of Time ROM (.z64)"
                    }
                }
            },
            {
                "id": "oot-alt",
                "name": "OoT Alt Recomp",
                "title": "zelda-oot",
                "origin": "n64",
                "repo": "example/oot-alt",
                "version": "1.0.0",
                "systems": ["windows"]
            },
            {
                "id": "some-tool",
                "name": "Not a Game Tool",
                "origin": "n64",
                "repo": "example/tool",
                "systems": ["windows"],
                "boot": {"kind": "not-a-game"}
            }
        ]
    }"#;

    #[tokio::test]
    async fn fetch_catalog_supports_etag_and_304() {
        let server = TestServer::start(|req| {
            let has_etag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"v1\"");
            if has_etag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"v1\"".into()),
                    ],
                    body: FIXTURE.as_bytes().to_vec(),
                    ..Default::default()
                }
            }
        });

        let client = reqwest::Client::new();
        let url = server.url("/pc-catalog.json");
        let first = fetch_catalog(&client, &url, None, None).await.unwrap();
        let etag = match first {
            FetchStatus::Updated { catalog, etag, .. } => {
                assert_eq!(catalog.apps.len(), 3);
                assert_eq!(etag.as_deref(), Some("\"v1\""));
                etag
            }
            FetchStatus::NotModified => panic!("expected updated catalog"),
        };

        let second = fetch_catalog(&client, &url, etag.as_deref(), None)
            .await
            .unwrap();
        assert!(matches!(second, FetchStatus::NotModified));
    }

    #[tokio::test]
    async fn fetch_catalog_rejects_non_http_scheme() {
        let client = reqwest::Client::new();
        let err = fetch_catalog(&client, "file:///etc/passwd", None, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("http"));
    }

    #[tokio::test]
    async fn fetch_catalog_accepts_payload_above_legacy_16_mib_cap() {
        const TARGET_BYTES: usize = 17 * 1024 * 1024;
        let prefix = br#"{"apps":[{"id":"big","name":"Big Catalog"}]}"#;
        let pad_len = TARGET_BYTES - prefix.len();
        let mut payload = Vec::with_capacity(TARGET_BYTES);
        payload.extend_from_slice(&prefix[..prefix.len() - 1]);
        payload.resize(TARGET_BYTES - 1, b' ');
        payload.push(b'}');
        assert_eq!(payload.len(), TARGET_BYTES);
        assert!(pad_len > 0);

        let body = std::sync::Arc::new(payload);
        let server = TestServer::start(move |_| Resp {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.as_ref().clone(),
            ..Default::default()
        });

        let client = reqwest::Client::new();
        let url = server.url("/pc-catalog.json");
        let status = fetch_catalog(&client, &url, None, None).await.unwrap();
        match status {
            FetchStatus::Updated {
                catalog, raw_bytes, ..
            } => {
                assert_eq!(raw_bytes.len(), TARGET_BYTES);
                assert_eq!(catalog.apps.len(), 1);
                assert_eq!(catalog.apps[0].id, "big");
            }
            FetchStatus::NotModified => panic!("expected updated catalog"),
        }
    }

    #[tokio::test]
    async fn fetch_catalog_rejects_oversized_content_length() {
        let server = TestServer::start(|_| Resp {
            status: 200,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Content-Length".into(), (MAX_CATALOG_BYTES + 1).to_string()),
            ],
            ..Default::default()
        });

        let client = reqwest::Client::new();
        let url = server.url("/pc-catalog.json");
        let err = fetch_catalog(&client, &url, None, None).await.unwrap_err();
        assert!(
            err.to_string().contains("48 MiB safety limit"),
            "unexpected error: {err:#}"
        );
    }
}
