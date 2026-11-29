//! Disk-cached catalog fetching (`ETag` / `If-Modified-Since`) and rate-limit
//! guarded GitHub release resolution.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, bail};
use irori_core::github_releases::{CheckKind, GuardedFetch};
use irori_core::{json_store, net};
use irori_recomp_api::{
    AssetKind, BootKind, Catalog, CatalogEntry, DEFAULT_CATALOG_URL, FetchStatus, Os, ReleaseAsset,
    classify_asset,
};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use serde::{Deserialize, Serialize};

use crate::records::Layout;

/// Freshness TTL for the on-disk catalog copy (1 hour).
pub const CATALOG_FRESH_SECS: u64 = 3600;
/// Freshness TTL for a single repository's cached GitHub release metadata.
pub const RELEASE_FRESH_SECS: u64 = 6 * 3600;
/// Short reuse window for `CheckKind::Manual` so `install_info` followed by
/// `install` does not hit GitHub twice in a row.
pub const MANUAL_REUSE_SECS: u64 = 5 * 60;
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HttpValidators {
    etag: Option<String>,
    last_modified: Option<String>,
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

/// Read the cached catalog from disk without touching the network.
pub fn load_cached(layout: &Layout) -> Option<Catalog> {
    let bytes = std::fs::read(layout.catalog_file()).ok()?;
    match irori_recomp_api::catalog::parse_bytes(&bytes) {
        Ok(cat) => Some(cat),
        Err(e) => {
            tracing::warn!("ignoring unreadable cached Recomp catalog: {e:#}");
            None
        }
    }
}

/// Effective catalog URL (test override, else user setting, else default).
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

/// Refresh the catalog when stale or forced, falling back to the cached disk
/// copy if offline or if the catalog server is unreachable.
pub async fn fetch_or_cached(layout: &Layout, url: &str, force: bool) -> Result<Arc<Catalog>> {
    let cached_path = layout.catalog_file();
    let cached = load_cached(layout);
    if !force
        && let Some(cat) = cached.as_ref()
        && file_age_secs(&cached_path).is_some_and(|age| age < CATALOG_FRESH_SECS)
    {
        return Ok(Arc::new(cat.clone()));
    }

    if net::working_offline() {
        return cached
            .map(Arc::new)
            .context("Working offline and no cached Recomp catalog is available");
    }

    let validators: HttpValidators = json_store::read_or_default(&layout.catalog_tag_file());
    let fetch = irori_recomp_api::fetch_catalog(
        irori_core::http::client(),
        url,
        validators.etag.as_deref(),
        validators.last_modified.as_deref(),
    )
    .await;

    match fetch {
        Ok(FetchStatus::NotModified) => {
            // Bump mtime so the TTL resets without rewriting the whole catalog.
            let _ = touch_mtime(&cached_path);
            cached
                .map(Arc::new)
                .context("Catalog returned 304 Not Modified without a local cache")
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
            let _ = json_store::write(
                &layout.catalog_tag_file(),
                &HttpValidators {
                    etag,
                    last_modified,
                },
            );
            Ok(Arc::new(catalog))
        }
        Err(e) => {
            if let Some(cat) = cached {
                tracing::warn!("Recomp catalog refresh failed; using cached copy: {e:#}");
                Ok(Arc::new(cat))
            } else {
                Err(e)
            }
        }
    }
}

fn touch_mtime(path: &Path) -> Result<()> {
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
    if let Some(rel) = cached.as_ref()
        && file_age_secs(&cache_path).is_some_and(|age| age < reuse_ttl)
    {
        return Ok(rel.clone());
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
        irori_core::github_releases::fetch_guarded_json_with(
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
        irori_core::github_releases::fetch_guarded_json(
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
            let json: serde_json::Value = serde_json::from_str(&body)
                .with_context(|| format!("invalid GitHub releases JSON for {owner}/{repo}"))?;
            let parsed = parse_github_releases(&json)
                .with_context(|| format!("{owner}/{repo} has no installable releases yet"))?;
            let _ = json_store::write(&cache_path, &parsed);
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

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['*', '?', '/', '\\'])
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

fn build_direct_download_url(
    base: &str,
    owner: &str,
    repo: &str,
    tag: &str,
    name: &str,
) -> Option<String> {
    if !is_safe_asset_name(name) {
        return None;
    }
    let tag_segments: Vec<&str> = tag.split('/').collect();
    if tag_segments.is_empty()
        || tag_segments.iter().any(|seg| {
            seg.is_empty()
                || *seg == "."
                || *seg == ".."
                || seg.contains('\\')
                || seg.chars().any(char::is_control)
        })
    {
        return None;
    }
    let mut url = reqwest::Url::parse(base).ok()?;
    {
        let mut segs = url.path_segments_mut().ok()?;
        segs.push(owner);
        segs.push(repo);
        segs.push("releases");
        segs.push("download");
        for seg in tag_segments {
            segs.push(seg);
        }
        segs.push(name);
    }
    Some(url.to_string())
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.trim().rsplit_once('/')?;
    total.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

fn header_content_length(resp: &reqwest::Response) -> Option<u64> {
    resp.content_length().filter(|&n| n > 0).or_else(|| {
        resp.headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&n| n > 0)
    })
}

async fn probe_remote_asset_size(url: &str) -> Option<u64> {
    let client = irori_core::http::client();
    if let Ok(resp) = client.head(url).timeout(PROBE_TIMEOUT).send().await {
        if resp.status().is_success()
            && let Some(len) = header_content_length(&resp)
        {
            return Some(len);
        }
        if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::GONE) {
            return None;
        }
    }

    let resp = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if resp.status() == StatusCode::PARTIAL_CONTENT {
        return resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total);
    }
    if resp.status().is_success() {
        return header_content_length(&resp);
    }
    None
}

/// Resolve a GitHub release asset directly from `pc-catalog.json`'s `tag` and
/// `files[os].name` using GitHub's uncounted web/CDN download route, avoiding
/// `api.github.com`'s 60 req/hr rate limit completely.
///
/// Returns `None` when the entry lacks an exact catalog filename, when working
/// offline, or if the direct URL does not respond with a valid file (so the
/// caller falls back cleanly to `fetch_latest_release`).
pub async fn resolve_direct_catalog_asset(
    layout: &Layout,
    entry: &CatalogEntry,
    os: Os,
    boot_kind: Option<BootKind>,
) -> Option<(ParsedRelease, ReleaseAsset, AssetKind)> {
    if net::working_offline() {
        return None;
    }
    let (owner, repo) = entry.github_repo()?;
    let tag = entry
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let file_digest = entry.files.get(os.catalog_key())?;
    let name = file_digest
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let kind = classify_asset(name, boot_kind);
    if kind == AssetKind::Unsupported {
        return None;
    }

    let base = layout
        .github_api_base
        .as_deref()
        .unwrap_or("https://github.com");
    let download_url = build_direct_download_url(base, owner, repo, tag, name)?;
    let size = probe_remote_asset_size(&download_url).await?;

    let sha256 = file_digest
        .sha256
        .as_deref()
        .map(str::trim)
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    let html_url = format!("https://github.com/{owner}/{repo}/releases/tag/{tag}");
    let asset = ReleaseAsset {
        name: name.to_owned(),
        download_url: download_url.clone(),
        size,
        sha256: sha256.clone(),
    };
    let release = ParsedRelease {
        tag_name: tag.to_owned(),
        name: None,
        html_url: Some(html_url),
        body: None,
        prerelease: false,
        assets: vec![CachedAsset {
            name: name.to_owned(),
            browser_download_url: download_url,
            size,
            sha256,
        }],
    };
    Some((release, asset, kind))
}
