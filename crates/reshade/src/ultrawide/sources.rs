//! Lazy, bounded, ETag/TTL disk-cached live fetchers for Ultrawide fixes:
//! - Lyall's Codeberg repositories (`codeberg.org/api/v1/users/Lyall/repos`)
//! - `ThirteenAG/WidescreenFixesPack` releases on GitHub
//! - Optional remote community JSON catalog (`iroriUltrawideCatalogUrl`)
//!
//! Zero network calls happen at startup; everything is fetched on demand when
//! the user opens a game's Ultrawide panel or checks for fixes.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core::json_store;
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::layer::GraphicsMod;

use super::catalog::{FixSourceKind, FixStrategy, UltrawideCatalog, UltrawideFixCandidate};

/// Official Codeberg Forgejo API endpoint for Lyall's ultrawide fix repositories.
pub const CODEBERG_LYALL_REPOS_URL: &str =
    "https://codeberg.org/api/v1/users/Lyall/repos?limit=100";
/// Official GitHub API endpoint for `ThirteenAG/WidescreenFixesPack` releases.
pub const THIRTEENAG_RELEASES_URL: &str =
    "https://api.github.com/repos/ThirteenAG/WidescreenFixesPack/releases?per_page=100";
/// Official GitHub API endpoint for `RoseTheFlower/UltrawideIndex` releases.
pub const ROSE_RELEASES_URL: &str =
    "https://api.github.com/repos/RoseTheFlower/UltrawideIndex/releases?per_page=100";
/// Official GitHub API endpoint for `p1xel8ted/UltrawideFixes` Unity releases.
pub const P1XEL8TED_RELEASES_URL: &str =
    "https://api.github.com/repos/p1xel8ted/UltrawideFixes/releases?per_page=100";

/// Minimum TTL before revalidating cached upstream catalog responses (15 minutes).
pub const CATALOG_TTL: Duration = Duration::from_secs(15 * 60);
/// Hard cap on downloaded JSON catalog payloads (8 MiB).
pub const MAX_CATALOG_BYTES: usize = 8 * 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Endpoints used by [`fetch_live_catalog`]; overridable in offline tests.
#[derive(Debug, Clone)]
pub struct UltrawideEndpoints {
    pub community_catalog: Option<String>,
    pub lyall_repos: Option<String>,
    pub thirteenag_releases: Option<String>,
    pub rose_releases: Option<String>,
    pub p1xel8ted_releases: Option<String>,
}

impl UltrawideEndpoints {
    pub fn official(custom_catalog_url: &str) -> Self {
        let trimmed = custom_catalog_url.trim();
        Self {
            community_catalog: (!trimmed.is_empty()).then(|| trimmed.to_string()),
            lyall_repos: Some(CODEBERG_LYALL_REPOS_URL.into()),
            thirteenag_releases: Some(THIRTEENAG_RELEASES_URL.into()),
            rose_releases: Some(ROSE_RELEASES_URL.into()),
            p1xel8ted_releases: Some(P1XEL8TED_RELEASES_URL.into()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedJson {
    fetched_at: u64,
    etag: Option<String>,
    body: String,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn cache_file(name: &str) -> PathBuf {
    GraphicsMod::Ultrawide
        .cache_dir()
        .join(format!("{name}.json"))
}

async fn fetch_cached_json(url: &str, cache_name: &str) -> Result<String> {
    let path = cache_file(cache_name);
    let cached: Option<CachedJson> = json_store::read(&path).ok().flatten();
    let now = unix_now();
    if let Some(c) = &cached
        && now.saturating_sub(c.fetched_at) < CATALOG_TTL.as_secs()
        && !c.body.is_empty()
    {
        return Ok(c.body.clone());
    }

    let client = irori_core::http::client();
    let mut req = client.get(url).timeout(HTTP_TIMEOUT);
    if let Some(etag) = cached.as_ref().and_then(|c| c.etag.as_deref()) {
        req = req.header(IF_NONE_MATCH, etag);
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            if let Some(c) = cached {
                return Ok(c.body);
            }
            return Err(e.without_url().into());
        }
    };

    if resp.status() == StatusCode::NOT_MODIFIED
        && let Some(mut c) = cached
    {
        c.fetched_at = now;
        let _ = json_store::write(&path, &c);
        return Ok(c.body);
    }

    if !resp.status().is_success() {
        if let Some(c) = cached {
            return Ok(c.body);
        }
        bail!("upstream catalog returned HTTP {}", resp.status().as_u16());
    }

    let etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let mut raw = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading ultrawide catalog response")?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_CATALOG_BYTES {
            bail!("ultrawide catalog exceeds safety limit");
        }
        raw.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(raw).context("ultrawide catalog is not valid UTF-8")?;
    let entry = CachedJson {
        fetched_at: now,
        etag,
        body: body.clone(),
    };
    if let Err(e) = json_store::write(&path, &entry) {
        tracing::warn!("caching ultrawide catalog {cache_name}: {e:#}");
    }
    Ok(body)
}

/// Fetch the optional community JSON catalog + live Lyall, p1xel8ted,
/// RoseTheFlower, and ThirteenAG release candidates concurrently.
/// Individual upstream failures degrade cleanly instead of failing the lookup.
pub async fn fetch_live_catalog(
    endpoints: &UltrawideEndpoints,
) -> (UltrawideCatalog, Vec<UltrawideFixCandidate>, Vec<String>) {
    let community_fut = async {
        let Some(url) = &endpoints.community_catalog else {
            return (UltrawideCatalog::default(), None);
        };
        match fetch_cached_json(url, "community-catalog").await {
            Ok(text) => match serde_json::from_str::<UltrawideCatalog>(&text) {
                Ok(parsed) => (parsed, None),
                Err(e) => (
                    UltrawideCatalog::default(),
                    Some(format!("Community catalog parse error: {e}")),
                ),
            },
            Err(e) => (
                UltrawideCatalog::default(),
                Some(format!("Community catalog unavailable: {e:#}")),
            ),
        }
    };

    let lyall_fut = async {
        let Some(url) = &endpoints.lyall_repos else {
            return (Vec::new(), None);
        };
        match fetch_cached_json(url, "lyall-codeberg-repos").await {
            Ok(text) => (parse_lyall_repos(&text), None),
            Err(e) => (
                Vec::new(),
                Some(format!("Lyall Codeberg feed unavailable: {e:#}")),
            ),
        }
    };

    let thirteen_fut = async {
        let Some(url) = &endpoints.thirteenag_releases else {
            return (Vec::new(), None);
        };
        match fetch_cached_json(url, "thirteenag-releases").await {
            Ok(text) => (parse_thirteenag_releases(&text), None),
            Err(e) => (
                Vec::new(),
                Some(format!("ThirteenAG feed unavailable: {e:#}")),
            ),
        }
    };

    let rose_fut = async {
        let Some(url) = &endpoints.rose_releases else {
            return (Vec::new(), None);
        };
        match fetch_cached_json(url, "rose-ultrawide-releases").await {
            Ok(text) => (
                parse_github_releases(&text, "rose", FixSourceKind::RoseUltrawideIndex, None),
                None,
            ),
            Err(e) => (
                Vec::new(),
                Some(format!("UltrawideIndex feed unavailable: {e:#}")),
            ),
        }
    };

    let p1xel_fut = async {
        let Some(url) = &endpoints.p1xel8ted_releases else {
            return (Vec::new(), None);
        };
        match fetch_cached_json(url, "p1xel8ted-ultrawide-releases").await {
            Ok(text) => (parse_p1xel8ted_releases(&text), None),
            Err(e) => (
                Vec::new(),
                Some(format!("p1xel8ted feed unavailable: {e:#}")),
            ),
        }
    };

    let (
        (catalog, community_warn),
        (lyall_items, lyall_warn),
        (thirteen_items, thirteen_warn),
        (rose_items, rose_warn),
        (p1xel_items, p1xel_warn),
    ) = tokio::join!(community_fut, lyall_fut, thirteen_fut, rose_fut, p1xel_fut);

    let mut live = Vec::with_capacity(
        lyall_items.len() + thirteen_items.len() + rose_items.len() + p1xel_items.len(),
    );
    live.extend(lyall_items);
    live.extend(p1xel_items);
    live.extend(rose_items);
    live.extend(thirteen_items);

    let warnings = [
        community_warn,
        lyall_warn,
        thirteen_warn,
        rose_warn,
        p1xel_warn,
    ]
    .into_iter()
    .flatten()
    .collect();

    (catalog, live, warnings)
}

/// Parse Codeberg Forgejo `/users/Lyall/repos` JSON into live candidates.
/// Actual release zip download URL is resolved lazily when the user clicks Apply.
pub(crate) fn parse_lyall_repos(json: &str) -> Vec<UltrawideFixCandidate> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for repo in items {
        let Some(name) = repo.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !name.ends_with("Fix") && !name.contains("Fix") && !name.contains("Ultrawide") {
            continue;
        }
        let html_url = repo
            .get("html_url")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let desc = repo
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let api_releases =
            format!("https://codeberg.org/api/v1/repos/Lyall/{name}/releases?limit=1");
        out.push(UltrawideFixCandidate {
            id: format!("lyall-{}", name.to_ascii_lowercase()),
            name: name.to_string(),
            version: "latest".into(),
            source: FixSourceKind::LyallCodeberg,
            homepage: html_url,
            notes: desc,
            strategy: FixStrategy::ArchiveMod {
                url: api_releases,
                sha256: None,
                subdir: None,
                proxy_dll: Some("winmm.dll".into()),
                renamable_proxy: true,
                ini_patches: Vec::new(),
            },
            rank_score: 0,
        });
    }
    out
}

/// Parse GitHub `ThirteenAG/WidescreenFixesPack` releases JSON into live candidates.
pub(crate) fn parse_thirteenag_releases(json: &str) -> Vec<UltrawideFixCandidate> {
    parse_github_releases(
        json,
        "thirteenag",
        FixSourceKind::ThirteenAg,
        Some("dinput8.dll"),
    )
}

/// Parse GitHub `p1xel8ted/UltrawideFixes` releases JSON into live Unity candidates.
pub(crate) fn parse_p1xel8ted_releases(json: &str) -> Vec<UltrawideFixCandidate> {
    parse_github_releases(
        json,
        "p1xel8ted",
        FixSourceKind::P1xel8ted,
        Some("winhttp.dll"),
    )
}

fn parse_github_releases(
    json: &str,
    prefix: &str,
    source: FixSourceKind,
    default_proxy: Option<&str>,
) -> Vec<UltrawideFixCandidate> {
    let Ok(Value::Array(releases)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for rel in releases {
        let Some(tag) = rel.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let title = rel
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(tag);
        let html_url = rel
            .get("html_url")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(assets) = rel.get("assets").and_then(Value::as_array) else {
            continue;
        };
        let Some(asset) = assets.iter().find(|a| {
            a.get("name").and_then(Value::as_str).is_some_and(|n| {
                let lower = n.to_ascii_lowercase();
                (lower.ends_with(".zip") || lower.ends_with(".7z")) && !lower.contains("source")
            })
        }) else {
            continue;
        };
        let Some(download_url) = asset.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        let sha256 = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_owned);
        let proxy_dll = default_proxy.map(str::to_owned);

        out.push(UltrawideFixCandidate {
            id: format!("{prefix}-{}", tag.to_ascii_lowercase()),
            name: title.to_string(),
            version: tag.to_string(),
            source,
            homepage: html_url,
            notes: None,
            strategy: FixStrategy::ArchiveMod {
                url: download_url.to_string(),
                sha256,
                subdir: None,
                proxy_dll,
                renamable_proxy: source != FixSourceKind::P1xel8ted,
                ini_patches: Vec::new(),
            },
            rank_score: 0,
        });
    }
    out
}

/// Resolve a Codeberg `/releases?limit=1` API URL into the direct `.zip`/`.7z`
/// asset URL when applying a live Lyall fix.
pub(crate) async fn resolve_release_asset_url(url: &str) -> Result<(String, Option<String>)> {
    if !url.contains("/releases") || url.ends_with(".zip") || url.ends_with(".7z") {
        return Ok((url.to_string(), None));
    }
    let client = irori_core::http::client();
    let resp = client
        .get(url)
        .timeout(HTTP_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("fetching latest ultrawide release info")?;
    if !resp.status().is_success() {
        bail!("release lookup returned HTTP {}", resp.status().as_u16());
    }
    let text = resp
        .text()
        .await
        .map_err(|e| e.without_url())
        .context("reading release info")?;
    let val: Value = serde_json::from_str(&text).context("parsing release JSON")?;
    let first = match &val {
        Value::Array(arr) => arr.first(),
        obj @ Value::Object(_) => Some(obj),
        _ => None,
    }
    .context("no release published yet for this fix")?;
    let version = first
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let assets = first
        .get("assets")
        .and_then(Value::as_array)
        .context("release has no downloadable archive")?;
    let asset = assets
        .iter()
        .find(|a| {
            a.get("name").and_then(Value::as_str).is_some_and(|n| {
                let l = n.to_ascii_lowercase();
                l.ends_with(".zip") || l.ends_with(".7z")
            })
        })
        .context("no .zip or .7z archive found in release")?;
    let dl = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .context("release asset missing download URL")?;
    Ok((dl.to_string(), version))
}

/// Helper for tests or cache cleanup: path of the Ultrawide cache folder.
pub fn cache_root() -> PathBuf {
    let dir = GraphicsMod::Ultrawide.cache_dir();
    let _ = Path::new(&dir);
    dir
}
