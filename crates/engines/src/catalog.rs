//! Remote pre-resolved engine catalog (`engines-catalog.v2.json`) and
//! release index (`releases-index.v2.json`) client with conditional HTTP
//! (`If-None-Match` / `If-Modified-Since`), strict payload size bounds,
//! offline disk caching, and built-in fallback.
//!
//! Mirrors the conditional catalog protocol in `crates/recomp/src/lib.rs`:
//! the Emulators page fetches a single pre-resolved `releases-index.v2.json`
//! instead of firing 25+ sequential per-engine API requests against GitHub.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::host::Host;
use crate::manifest::EngineManifest;
use crate::releases::Release;

/// Default base URL hosting `engines-catalog.v2.json` and
/// `releases-index.v2.json`.
pub const DEFAULT_CATALOG_BASE_URL: &str = "https://irori-app.github.io/irori/catalog/";

/// Remote engine manifest catalog filename.
pub const ENGINES_CATALOG_FILE: &str = "engines-catalog.v2.json";

/// Remote pre-resolved per-host release index filename.
pub const RELEASES_INDEX_FILE: &str = "releases-index.v2.json";

/// Upper bound on a catalog/index JSON payload to prevent unbounded memory use.
pub const MAX_CATALOG_BYTES: usize = 8 * 1024 * 1024;

/// Default timeout for a catalog HTTP request.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a cached remote index is considered fresh before revalidating
/// (matches the 4-hourly scheduled catalog workflow).
const CACHE_FRESH_SECS: u64 = 4 * 60 * 60;

fn default_schema_version() -> u32 {
    2
}

/// Remote catalog of validated engine manifests (`engines-catalog.v2.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnginesCatalog {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub engines: Vec<EngineManifest>,
}

/// Pre-resolved releases per engine and host key (`releases-index.v2.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleasesIndex {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub generated_at: String,
    /// `engine_id -> host_key (e.g. "linux-x86_64") -> releases (newest first)`.
    #[serde(default)]
    pub engines: BTreeMap<String, BTreeMap<String, Vec<Release>>>,
}

impl ReleasesIndex {
    /// Look up pre-resolved releases for `engine_id` on `host`.
    pub fn releases_for(&self, engine_id: &str, host: Host) -> Option<&[Release]> {
        self.engines
            .get(engine_id)?
            .get(&host.key())
            .map(Vec::as_slice)
            .filter(|list| !list.is_empty())
    }
}

/// Outcome of a conditional catalog JSON fetch.
#[derive(Debug, Clone)]
pub enum FetchStatus<T> {
    /// Server confirmed `304 Not Modified`; the on-disk cache remains current.
    NotModified,
    /// Fresh validated JSON payload.
    Updated {
        value: T,
        raw_bytes: Vec<u8>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HttpCacheMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_modified: Option<String>,
    #[serde(default)]
    fetched_at: u64,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn join_base(base_url: Option<&str>, file: &str) -> String {
    let base = base_url.unwrap_or(DEFAULT_CATALOG_BASE_URL);
    if base.ends_with('/') {
        format!("{base}{file}")
    } else {
        format!("{base}/{file}")
    }
}

/// Default on-disk directory for cached remote catalog files.
pub fn cache_dir() -> PathBuf {
    crate::dirs::cache().join("catalog")
}

/// Whether the user placed a local manifest override (`<config>/engines/<id>.json`)
/// for `engine_id`, in which case direct forge fetches take precedence over
/// the shared remote release index.
pub fn has_user_override(engine_id: &str) -> bool {
    crate::dirs::overrides()
        .join(format!("{engine_id}.json"))
        .is_file()
}

/// Parse all built-in manifests bundled into the binary (`BUILT_IN`).
pub fn built_in_manifests() -> Vec<EngineManifest> {
    crate::BUILT_IN
        .iter()
        .filter_map(|(id, raw)| match EngineManifest::parse(raw) {
            Ok(m) => Some(m),
            Err(e) => {
                tracing::error!("built-in manifest {id} failed to parse: {e:#}");
                None
            }
        })
        .collect()
}

/// Fetch and parse a remote JSON document with conditional HTTP headers
/// (`If-None-Match` / `If-Modified-Since`) and a strict [`MAX_CATALOG_BYTES`]
/// byte limit.
pub async fn fetch_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<FetchStatus<T>> {
    let parsed = url::Url::parse(url).context("invalid engine catalog URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("engine catalog URL must use http or https");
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
        .context("could not reach the engine catalog")?;

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(FetchStatus::NotModified);
    }
    if !resp.status().is_success() {
        bail!("engine catalog returned HTTP {}", resp.status().as_u16());
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_CATALOG_BYTES
    {
        bail!(
            "engine catalog exceeds the {} MiB safety limit",
            MAX_CATALOG_BYTES / (1024 * 1024)
        );
    }

    let new_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() < 300)
        .map(str::to_owned);
    let new_lm = resp
        .headers()
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() < 300)
        .map(str::to_owned);

    let mut raw = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading the engine catalog failed")?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_CATALOG_BYTES {
            bail!(
                "engine catalog exceeds the {} MiB safety limit",
                MAX_CATALOG_BYTES / (1024 * 1024)
            );
        }
        raw.extend_from_slice(&chunk);
    }

    let value: T = serde_json::from_slice(&raw).context("invalid engine catalog JSON")?;
    Ok(FetchStatus::Updated {
        value,
        raw_bytes: raw,
        etag: new_etag,
        last_modified: new_lm,
    })
}

/// Load `engines-catalog.v2.json` from `base_url` (defaulting to
/// [`DEFAULT_CATALOG_BASE_URL`]) with conditional HTTP and disk caching in
/// `dir`, falling back to the cached copy and then to [`crate::BUILT_IN`].
pub async fn load_engines_catalog(
    base_url: Option<&str>,
    dir: &Path,
    force_refresh: bool,
) -> Vec<EngineManifest> {
    let data_path = dir.join(ENGINES_CATALOG_FILE);
    let meta_path = dir.join("engines-catalog.v2.meta.json");
    let cached: Option<EnginesCatalog> = read_cached(&data_path);
    let meta: HttpCacheMeta = json_store::read_or_default(&meta_path);

    if !force_refresh
        && let Some(cat) = &cached
        && unix_now().saturating_sub(meta.fetched_at) < CACHE_FRESH_SECS
    {
        let valid = valid_manifests(&cat.engines);
        if !valid.is_empty() {
            return valid;
        }
    }

    let url = join_base(base_url, ENGINES_CATALOG_FILE);
    let (etag, lm) = if cached.is_some() {
        (meta.etag.as_deref(), meta.last_modified.as_deref())
    } else {
        (None, None)
    };
    match fetch_json::<EnginesCatalog>(&irori_core_io::http::client(), &url, etag, lm).await {
        Ok(FetchStatus::Updated {
            value,
            raw_bytes,
            etag,
            last_modified,
        }) => {
            let valid = valid_manifests(&value.engines);
            if !valid.is_empty() {
                write_cached(&data_path, &meta_path, &raw_bytes, etag, last_modified);
                return valid;
            }
        }
        Ok(FetchStatus::NotModified) => {
            if let Some(cat) = cached {
                bump_meta(&meta_path, meta);
                let valid = valid_manifests(&cat.engines);
                if !valid.is_empty() {
                    return valid;
                }
            }
        }
        Err(e) => {
            tracing::debug!("remote engines catalog unavailable: {e:#}");
            if let Some(cat) = cached {
                let valid = valid_manifests(&cat.engines);
                if !valid.is_empty() {
                    return valid;
                }
            }
        }
    }
    built_in_manifests()
}

/// Load `releases-index.v2.json` from `base_url` (defaulting to
/// [`DEFAULT_CATALOG_BASE_URL`]) with conditional HTTP and disk caching in
/// `dir`. Offline, returns the cached index when present.
pub async fn load_releases_index(
    base_url: Option<&str>,
    dir: &Path,
    force_refresh: bool,
) -> Result<ReleasesIndex> {
    let data_path = dir.join(RELEASES_INDEX_FILE);
    let meta_path = dir.join("releases-index.v2.meta.json");
    let cached: Option<ReleasesIndex> = read_cached(&data_path);
    let meta: HttpCacheMeta = json_store::read_or_default(&meta_path);

    if !force_refresh
        && let Some(index) = &cached
        && unix_now().saturating_sub(meta.fetched_at) < CACHE_FRESH_SECS
    {
        return Ok(index.clone());
    }

    let url = join_base(base_url, RELEASES_INDEX_FILE);
    let (etag, lm) = if cached.is_some() {
        (meta.etag.as_deref(), meta.last_modified.as_deref())
    } else {
        (None, None)
    };
    match fetch_json::<ReleasesIndex>(&irori_core_io::http::client(), &url, etag, lm).await {
        Ok(FetchStatus::Updated {
            value,
            raw_bytes,
            etag,
            last_modified,
        }) => {
            write_cached(&data_path, &meta_path, &raw_bytes, etag, last_modified);
            Ok(value)
        }
        Ok(FetchStatus::NotModified) => {
            bump_meta(&meta_path, meta);
            cached.context("received 304 Not Modified without a cached releases index")
        }
        Err(e) => match cached {
            Some(index) if !force_refresh => {
                tracing::debug!("remote releases index unavailable: {e:#}; using disk cache");
                Ok(index)
            }
            _ => Err(e),
        },
    }
}

/// Convenience wrapper loading `releases-index.v2.json` from the default URL
/// and Irori's cache directory.
pub async fn fetch_releases_index(force_refresh: bool) -> Result<ReleasesIndex> {
    load_releases_index(None, &cache_dir(), force_refresh).await
}

/// Read the cached `releases-index.v2.json` from disk without hitting the
/// network.
pub fn cached_releases_index() -> Option<ReleasesIndex> {
    read_cached(&cache_dir().join(RELEASES_INDEX_FILE))
}

fn valid_manifests(manifests: &[EngineManifest]) -> Vec<EngineManifest> {
    manifests
        .iter()
        .filter(|m| match m.validate() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("skipping invalid remote engine manifest {}: {e:#}", m.id);
                false
            }
        })
        .cloned()
        .collect()
}

fn read_cached<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > MAX_CATALOG_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn write_cached(
    data_path: &Path,
    meta_path: &Path,
    raw_bytes: &[u8],
    etag: Option<String>,
    last_modified: Option<String>,
) {
    if let Err(e) = json_store::write_bytes(data_path, raw_bytes) {
        tracing::warn!("caching {}: {e:#}", data_path.display());
        return;
    }
    let meta = HttpCacheMeta {
        etag,
        last_modified,
        fetched_at: unix_now(),
    };
    if let Err(e) = json_store::write(meta_path, &meta) {
        tracing::warn!("caching {}: {e:#}", meta_path.display());
    }
}

fn bump_meta(meta_path: &Path, mut meta: HttpCacheMeta) {
    meta.fetched_at = unix_now();
    if let Err(e) = json_store::write(meta_path, &meta) {
        tracing::warn!("updating {}: {e:#}", meta_path.display());
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_depot::test_server::{Resp, TestServer};

    use super::*;
    use crate::host::Os;

    #[tokio::test]
    async fn releases_index_supports_etag_304_and_offline_cache_fallback() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = hits.clone();
        let index_json = serde_json::json!({
            "schemaVersion": 2,
            "generatedAt": "2026-07-01T00:00:00Z",
            "engines": {
                "pcsx2": {
                    "linux-x86_64": [{
                        "version": "2.4.0",
                        "date": "2026-07-01",
                        "url": "https://github.com/PCSX2/pcsx2/releases/download/v2.4.0/pcsx2.AppImage",
                        "fileName": "pcsx2.AppImage",
                        "sha256": "a".repeat(64)
                    }]
                }
            }
        })
        .to_string();

        let server = TestServer::start(move |req| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            let has_etag = req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"idx-v2\"");
            if has_etag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"idx-v2\"".into()),
                    ],
                    body: index_json.as_bytes().to_vec(),
                    ..Default::default()
                }
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let base = server.url("/catalog/");
        let host = Host {
            os: Os::Linux,
            arch: "x86_64",
        };

        // 1. Cold fetch populates disk cache.
        let first = load_releases_index(Some(&base), tmp.path(), false)
            .await
            .unwrap();
        assert_eq!(
            first.releases_for("pcsx2", host).unwrap()[0].version,
            "2.4.0"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 2. Fresh cache hit makes zero HTTP calls.
        let cached = load_releases_index(Some(&base), tmp.path(), false)
            .await
            .unwrap();
        assert_eq!(
            cached.releases_for("pcsx2", host).unwrap()[0].version,
            "2.4.0"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 3. Forced refresh sends If-None-Match and handles 304 cleanly.
        let revalidated = load_releases_index(Some(&base), tmp.path(), true)
            .await
            .unwrap();
        assert_eq!(
            revalidated.releases_for("pcsx2", host).unwrap()[0].version,
            "2.4.0"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn engines_catalog_falls_back_to_built_in_when_unreachable() {
        let tmp = tempfile::tempdir().unwrap();
        let server = TestServer::start(|_| Resp::status(503));
        let manifests =
            load_engines_catalog(Some(&server.url("/catalog/")), tmp.path(), true).await;
        assert_eq!(manifests.len(), crate::BUILT_IN.len());
    }

    #[tokio::test]
    async fn rejects_non_http_and_oversized_payloads() {
        let client = reqwest::Client::new();
        assert!(
            fetch_json::<ReleasesIndex>(&client, "file:///etc/passwd", None, None)
                .await
                .is_err()
        );
        let server = TestServer::start(|_| Resp {
            status: 200,
            headers: vec![("Content-Length".into(), (MAX_CATALOG_BYTES + 1).to_string())],
            body: Vec::new(),
            ..Default::default()
        });
        assert!(
            fetch_json::<ReleasesIndex>(&client, &server.url("/big.json"), None, None)
                .await
                .is_err()
        );
    }
}
