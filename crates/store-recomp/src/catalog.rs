//! Disk-cached catalog fetching (`ETag` / `If-Modified-Since`) and rate-limit
//! guarded GitHub release resolution.

mod feeds;
mod web_release;

use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use irori_core_io::{
    github_releases::{CheckKind, GuardedFetch},
    json_store, net,
};
use irori_recomp_api::{
    Catalog, CatalogEntry, CatalogSource, DEFAULT_CATALOG_URL, DEFAULT_QUIVER_API_URL, FetchStatus,
    Os, QuiverAsset, QuiverRelease, ReleaseAsset, merge_all_catalogs,
};
use serde::{Deserialize, Serialize};

use crate::records::Layout;

pub(crate) use feeds::{fetch_unbaked_projects_cached, unbaked_api_url};
pub use web_release::{
    resolve_direct_assets_entry, resolve_direct_catalog_asset, resolve_web_release,
};

/// Freshness TTL for the on-disk RecompLauncher catalog copy (1 hour).
pub const CATALOG_FRESH_SECS: u64 = 3600;
/// Freshness TTL for the on-disk Quiver catalog copy (6 hours).
pub const QUIVER_FRESH_SECS: u64 = 6 * 3600;
/// Freshness TTL for a single repository's cached GitHub/Quiver release metadata.
pub const RELEASE_FRESH_SECS: u64 = 6 * 3600;
/// Short reuse window for `CheckKind::Manual` so `install_info` followed by
/// `install` does not hit GitHub/Quiver twice in a row.
pub const MANUAL_REUSE_SECS: u64 = 5 * 60;

/// Non-fatal warning when one catalog feed failed while another succeeded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogWarning {
    pub source: CatalogSource,
    pub message: String,
}

/// Outcome of loading and merging RecompLauncher + Quiver catalogs.
#[derive(Debug, Clone)]
pub struct LoadedCatalog {
    pub catalog: Arc<Catalog>,
    pub warnings: Vec<CatalogWarning>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct HttpValidators {
    pub(super) etag: Option<String>,
    pub(super) last_modified: Option<String>,
}

/// Minimal parsed GitHub release record stored in the per-repo cache.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ParsedRelease {
    pub tag_name: String,
    pub name: Option<String>,
    pub html_url: Option<String>,
    pub body: Option<String>,
    pub prerelease: bool,
    pub assets: Vec<CachedAsset>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

impl ParsedRelease {
    pub fn release_assets(&self) -> Vec<ReleaseAsset> {
        self.assets
            .iter()
            .map(|a| ReleaseAsset {
                name: a.name.clone(),
                download_url: a.browser_download_url.clone(),
                size: a.size,
                sha256: a.sha256.clone(),
            })
            .collect()
    }
}

fn file_age_secs(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        SystemTime::now()
            .duration_since(modified)
            .unwrap_or_default()
            .as_secs(),
    )
}

/// Read the cached catalog(s) from disk without touching the network,
/// streaming `catalog.json` directly from disk to keep peak memory low.
pub fn load_cached(layout: &Layout) -> Option<Catalog> {
    let rl = load_cached_rl(layout);
    let quiver = load_cached_quiver(layout).unwrap_or_default();
    let unbaked = feeds::load_cached_unbaked(layout).unwrap_or_default();
    if rl.is_none() && quiver.is_empty() && unbaked.is_empty() {
        return None;
    }
    Some(merge_all_catalogs(rl.unwrap_or_default(), quiver, unbaked))
}

fn load_cached_rl(layout: &Layout) -> Option<Catalog> {
    let file = std::fs::File::open(layout.catalog_file()).ok()?;
    match irori_recomp_api::catalog::parse_reader(BufReader::new(file)) {
        Ok(cat) => Some(cat),
        Err(e) => {
            tracing::warn!("ignoring unreadable cached Recomp catalog: {e:#}");
            None
        }
    }
}

fn load_cached_quiver(layout: &Layout) -> Option<Vec<CatalogEntry>> {
    let file = std::fs::File::open(layout.quiver_catalog_file()).ok()?;
    match serde_json::from_reader::<_, Vec<CatalogEntry>>(BufReader::new(file)) {
        Ok(list) if !list.is_empty() => Some(list),
        Ok(_) => None,
        Err(e) => {
            tracing::warn!("ignoring unreadable cached Quiver catalog: {e:#}");
            None
        }
    }
}

/// Effective RecompLauncher catalog URL (test override, else user setting, else default).
pub fn catalog_url(layout: &Layout, configured: &str) -> String {
    if let Some(over) = &layout.catalog_url {
        return over.clone();
    }
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        DEFAULT_CATALOG_URL.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Effective Quiver API base URL: enabled by default when using the default
/// RecompLauncher catalog URL, disabled when a custom catalog URL is set
/// (unless overridden explicitly in `layout.quiver_api_url` for tests).
pub(crate) fn quiver_api_url(layout: &Layout, configured_rl_url: &str) -> Option<String> {
    if let Some(over) = &layout.quiver_api_url {
        let trimmed = over.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if layout.catalog_url.is_some() {
        return None;
    }
    let trimmed = configured_rl_url.trim();
    let is_default = trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_CATALOG_URL);
    is_default.then(|| DEFAULT_QUIVER_API_URL.to_owned())
}

/// Refresh RecompLauncher, Quiver, and `unbaked.games` catalogs in parallel,
/// merging all feeds and falling back gracefully if any feed is unreachable.
pub async fn fetch_or_cached_merged(
    layout: &Layout,
    rl_url: &str,
    quiver_url: Option<&str>,
    unbaked_url: Option<&str>,
    force: bool,
) -> Result<LoadedCatalog> {
    let (rl_res, quiver_res, unbaked_res) = tokio::join!(
        fetch_or_cached_rl(layout, rl_url, force),
        async {
            match quiver_url {
                Some(url) => Some(fetch_or_cached_quiver(layout, url, force).await),
                None => None,
            }
        },
        async {
            match unbaked_url {
                Some(url) => Some(feeds::fetch_or_cached_unbaked(layout, url, force).await),
                None => None,
            }
        },
    );

    let mut warnings = Vec::new();
    let rl_cat = match rl_res {
        Ok(cat) => Some(cat),
        Err(e) => {
            warnings.push(CatalogWarning {
                source: CatalogSource::RecompLauncher,
                message: format!("{e:#}"),
            });
            None
        }
    };
    let quiver_entries = match quiver_res {
        Some(Ok(entries)) => entries,
        Some(Err(e)) => {
            warnings.push(CatalogWarning {
                source: CatalogSource::Quiver,
                message: format!("{e:#}"),
            });
            Vec::new()
        }
        None => Vec::new(),
    };
    let unbaked_entries = match unbaked_res {
        Some(Ok(entries)) => entries,
        Some(Err(e)) => {
            warnings.push(CatalogWarning {
                source: CatalogSource::Unbaked,
                message: format!("{e:#}"),
            });
            Vec::new()
        }
        None => Vec::new(),
    };

    if rl_cat.is_none() && quiver_entries.is_empty() && unbaked_entries.is_empty() {
        let reason = warnings
            .first()
            .map(|w| w.message.clone())
            .unwrap_or_else(|| "could not reach any Recomp catalog".to_owned());
        bail!("{reason}");
    }

    Ok(LoadedCatalog {
        catalog: Arc::new(merge_all_catalogs(
            rl_cat.unwrap_or_default(),
            quiver_entries,
            unbaked_entries,
        )),
        warnings,
    })
}

/// Refresh the RecompLauncher catalog when stale or forced, falling back to the
/// cached disk copy if offline or unreachable.
pub async fn fetch_or_cached(layout: &Layout, url: &str, force: bool) -> Result<Arc<Catalog>> {
    fetch_or_cached_rl(layout, url, force).await.map(Arc::new)
}

async fn fetch_or_cached_rl(layout: &Layout, url: &str, force: bool) -> Result<Catalog> {
    let cached_path = layout.catalog_file();
    let cached = load_cached_rl(layout);
    if !force
        && file_age_secs(&cached_path).is_some_and(|age| age < CATALOG_FRESH_SECS)
        && let Some(cat) = cached
    {
        return Ok(cat);
    }

    if net::working_offline() {
        return cached.context("Working offline and no cached Recomp catalog is available");
    }

    let validators: HttpValidators = if cached.is_some() {
        json_store::read_or_default(&layout.catalog_tag_file())
    } else {
        HttpValidators::default()
    };
    let fetch = irori_recomp_api::fetch_catalog(
        &irori_core_io::http::client(),
        url,
        validators.etag.as_deref(),
        validators.last_modified.as_deref(),
    )
    .await;

    match fetch {
        Ok(FetchStatus::NotModified) => {
            if let Err(e) = touch_mtime(&cached_path) {
                tracing::debug!("touching Recomp catalog mtime: {e:#}");
            }
            cached.context("Catalog returned 304 Not Modified without a local cache")
        }
        Ok(FetchStatus::Updated {
            catalog,
            raw_bytes,
            etag,
            last_modified,
        }) => {
            if let Err(e) = json_store::write_bytes(&cached_path, &raw_bytes) {
                tracing::warn!("saving Recomp catalog cache: {e:#}");
            }
            if let Err(e) = json_store::write_compact(
                &layout.catalog_tag_file(),
                &HttpValidators {
                    etag,
                    last_modified,
                },
            ) {
                tracing::warn!("saving Recomp catalog validators: {e:#}");
            }
            Ok(*catalog)
        }
        Err(e) => {
            if let Some(cat) = cached {
                tracing::warn!("Recomp catalog refresh failed; using cached copy: {e:#}");
                Ok(cat)
            } else {
                tracing::warn!("Recomp catalog fetch failed: {e:#}");
                Err(e)
            }
        }
    }
}

async fn fetch_or_cached_quiver(
    layout: &Layout,
    base_url: &str,
    force: bool,
) -> Result<Vec<CatalogEntry>> {
    let cached_path = layout.quiver_catalog_file();
    let cached = load_cached_quiver(layout);
    if !force
        && file_age_secs(&cached_path).is_some_and(|age| age < QUIVER_FRESH_SECS)
        && let Some(entries) = cached
    {
        return Ok(entries);
    }
    if net::working_offline() {
        return cached.context("Working offline and no cached Quiver catalog is available");
    }
    match irori_recomp_api::fetch_quiver_catalog(&irori_core_io::http::client(), base_url).await {
        Ok(entries) if !entries.is_empty() => {
            if let Err(e) = json_store::write_compact(&cached_path, &entries) {
                tracing::warn!("saving Quiver catalog cache: {e:#}");
            }
            Ok(entries)
        }
        Ok(_) => {
            if let Some(entries) = cached {
                Ok(entries)
            } else {
                bail!("Quiver catalog returned an empty list")
            }
        }
        Err(e) => {
            if let Some(entries) = cached {
                tracing::warn!("Quiver catalog refresh failed; using cached copy: {e:#}");
                Ok(entries)
            } else {
                tracing::warn!("Quiver catalog fetch failed: {e:#}");
                Err(e)
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedQuiverRelease {
    version: String,
    assets: Vec<CachedQuiverAsset>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedQuiverAsset {
    name: String,
    download_url: String,
    size: u64,
    sha256: Option<String>,
    os: Option<Os>,
    architecture: String,
}

impl From<&QuiverRelease> for CachedQuiverRelease {
    fn from(r: &QuiverRelease) -> Self {
        Self {
            version: r.version.clone(),
            assets: r
                .assets
                .iter()
                .map(|a| CachedQuiverAsset {
                    name: a.asset.name.clone(),
                    download_url: a.asset.download_url.clone(),
                    size: a.asset.size,
                    sha256: a.asset.sha256.clone(),
                    os: a.os,
                    architecture: a.architecture.clone(),
                })
                .collect(),
        }
    }
}

impl From<CachedQuiverRelease> for QuiverRelease {
    fn from(c: CachedQuiverRelease) -> Self {
        Self {
            version: c.version,
            assets: c
                .assets
                .into_iter()
                .map(|a| QuiverAsset {
                    asset: ReleaseAsset {
                        name: a.name,
                        download_url: a.download_url,
                        size: a.size,
                        sha256: a.sha256,
                    },
                    os: a.os,
                    architecture: a.architecture,
                })
                .collect(),
        }
    }
}

/// Fetch and cache the latest verified release assets for a Quiver app `slug`.
pub async fn fetch_quiver_release_cached(
    layout: &Layout,
    base_url: &str,
    slug: &str,
    check: CheckKind,
) -> Result<Option<QuiverRelease>> {
    let cache_path = layout.quiver_release_cache_file(slug);
    let cached: Option<QuiverRelease> = json_store::read::<CachedQuiverRelease>(&cache_path)
        .ok()
        .flatten()
        .map(Into::into);
    let reuse_ttl = match check {
        CheckKind::Automatic => RELEASE_FRESH_SECS,
        CheckKind::Manual => MANUAL_REUSE_SECS,
    };
    if file_age_secs(&cache_path).is_some_and(|age| age < reuse_ttl)
        && let Some(rel) = cached
    {
        return Ok(Some(rel));
    }
    if net::working_offline() {
        return Ok(cached);
    }
    match irori_recomp_api::fetch_quiver_release(&irori_core_io::http::client(), base_url, slug)
        .await
    {
        Ok(Some(rel)) => {
            if let Err(e) = json_store::write_compact(&cache_path, &CachedQuiverRelease::from(&rel))
            {
                tracing::warn!("saving Quiver release cache for {slug}: {e:#}");
            }
            Ok(Some(rel))
        }
        Ok(None) => Ok(None),
        Err(e) => {
            if let Some(rel) = cached {
                tracing::warn!("using cached Quiver release for {slug}: {e:#}");
                Ok(Some(rel))
            } else {
                Err(e)
            }
        }
    }
}

pub(super) fn touch_mtime(path: &Path) -> Result<()> {
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.set_modified(SystemTime::now())?;
    Ok(())
}

/// Fetch the latest non-draft GitHub release for `owner/repo` using Irori's
/// shared GitHub rate-limit guard (`releases.atom` + `ETag` + budget).
pub async fn fetch_latest_release(
    layout: &Layout,
    owner: &str,
    repo: &str,
    check: CheckKind,
) -> Result<ParsedRelease> {
    let cache_path = layout.release_cache_file(owner, repo);
    let cached: Option<ParsedRelease> = json_store::read(&cache_path).ok().flatten();
    let reuse_ttl = match check {
        CheckKind::Automatic => RELEASE_FRESH_SECS,
        CheckKind::Manual => MANUAL_REUSE_SECS,
    };
    if file_age_secs(&cache_path).is_some_and(|age| age < reuse_ttl)
        && let Some(rel) = cached
    {
        return Ok(rel);
    }

    if net::working_offline() {
        return cached
            .context("Working offline and no cached release info is available for this port");
    }

    let cache_key = format!("recomp:{owner}/{repo}");
    let (api_url, is_test) = match &layout.github_api_base {
        Some(base) => (
            format!(
                "{}/repos/{owner}/{repo}/releases?per_page=8",
                base.trim_end_matches('/')
            ),
            true,
        ),
        None => (
            format!("https://api.github.com/repos/{owner}/{repo}/releases?per_page=8"),
            false,
        ),
    };

    let fetched = if is_test {
        let state = layout.github_state_file();
        irori_core_io::github_releases::fetch_guarded_json_with(
            &api_url,
            None,
            &cache_key,
            cached.is_some(),
            check,
            &state,
            None,
            false,
        )
        .await
    } else {
        irori_core_io::github_releases::fetch_guarded_json(
            &api_url,
            &cache_key,
            cached.is_some(),
            check,
        )
        .await
    };

    match fetched {
        Ok(GuardedFetch::Unchanged) => {
            let _ = touch_mtime(&cache_path);
            cached.context("GitHub release metadata was unchanged, but cache is missing")
        }
        Ok(GuardedFetch::NotFound) => {
            bail!("No published releases were found for {owner}/{repo}")
        }
        Ok(GuardedFetch::Updated(body)) => {
            let json: serde_json::Value = irori_core_io::json_store::from_str(&body)
                .with_context(|| format!("invalid GitHub releases JSON for {owner}/{repo}"))?;
            let parsed = parse_github_releases(&json)
                .with_context(|| format!("{owner}/{repo} has no installable releases yet"))?;
            if let Err(e) = json_store::write_compact(&cache_path, &parsed) {
                tracing::warn!("saving Recomp release cache for {owner}/{repo}: {e:#}");
            }
            Ok(parsed)
        }
        Err(e) => {
            if let Some(rel) = cached {
                tracing::warn!("using cached release for {owner}/{repo}: {e:#}");
                Ok(rel)
            } else {
                Err(e)
            }
        }
    }
}

/// Pick the newest non-draft release (preferring stable releases over prereleases).
pub fn parse_github_releases(json: &serde_json::Value) -> Option<ParsedRelease> {
    let items: Vec<&serde_json::Value> = if let Some(arr) = json.as_array() {
        arr.iter().collect()
    } else if json.is_object() {
        vec![json]
    } else {
        return None;
    };

    let mut fallback: Option<ParsedRelease> = None;
    for item in items {
        if item.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let parsed = parse_single_release(item)?;
        if parsed.assets.is_empty() {
            continue;
        }
        if !parsed.prerelease {
            return Some(parsed);
        }
        if fallback.is_none() {
            fallback = Some(parsed);
        }
    }
    fallback
}

fn parse_single_release(v: &serde_json::Value) -> Option<ParsedRelease> {
    let tag_name = v.get("tag_name")?.as_str()?.trim().to_string();
    if tag_name.is_empty() {
        return None;
    }
    let assets = v
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let name = a.get("name")?.as_str()?.trim().to_string();
                    let url = a.get("browser_download_url")?.as_str()?.trim().to_string();
                    let size = a.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
                    let sha256 = a
                        .get("digest")
                        .and_then(|d| d.as_str())
                        .and_then(|s| s.strip_prefix("sha256:"))
                        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                        .map(str::to_ascii_lowercase);
                    (!name.is_empty() && !url.is_empty()).then_some(CachedAsset {
                        name,
                        browser_download_url: url,
                        size,
                        sha256,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Some(ParsedRelease {
        tag_name,
        name: v
            .get("name")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        html_url: v
            .get("html_url")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        body: v
            .get("body")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        prerelease: v
            .get("prerelease")
            .and_then(|b| b.as_bool())
            .unwrap_or(false),
        assets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_test_server::{Resp, TestServer};

    #[tokio::test]
    async fn fetch_or_cached_omits_etag_when_cached_catalog_is_unreadable() {
        let server = TestServer::start(|req| {
            let sent_etag = req
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("if-none-match"));
            if sent_etag {
                Resp::status(304)
            } else {
                Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"v1\"".into()),
                    ],
                    body: br#"{"apps":[{"id":"ok","name":"Recovered","server":true}]}"#.to_vec(),
                    ..Default::default()
                }
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let layout = Layout {
            config: tmp.path().join("config"),
            cache: tmp.path().join("cache"),
            data: tmp.path().join("data"),
            catalog_url: Some(server.url("/pc-catalog.json")),
            ..Layout::default()
        };
        std::fs::create_dir_all(&layout.cache).unwrap();
        // Simulate a corrupted cached catalog alongside a stale ETag file.
        std::fs::write(layout.catalog_file(), b"{truncated").unwrap();
        json_store::write(
            &layout.catalog_tag_file(),
            &HttpValidators {
                etag: Some("\"v1\"".into()),
                last_modified: Some("Wed, 09 Dec 2026 00:00:00 GMT".into()),
            },
        )
        .unwrap();

        let url = catalog_url(&layout, "");
        let cat = fetch_or_cached(&layout, &url, false).await.unwrap();
        assert_eq!(cat.apps.len(), 1);
        assert_eq!(cat.apps[0].id, "ok");
        assert_eq!(cat.apps[0].server, None);
    }
}
