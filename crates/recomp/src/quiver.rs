//! Public Quiver Launcher catalog and verified release API client.
//!
//! Fetches `/apps`, `/release-status`, and `/apps/{slug}/releases?limit=1`
//! without authentication, validating cursors, URL schemes, and SHA-256
//! checksums.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::catalog::{CatalogEntry, CatalogSource, QuiverInfo};
use crate::consoles;
use crate::match_asset::{Os, ReleaseAsset};

/// Default public Quiver API root.
pub const DEFAULT_QUIVER_API_URL: &str = "https://api.quiverlauncher.com/api/v1";

/// Maximum pages of 100 items to walk per endpoint.
const MAX_QUIVER_PAGES: usize = 400;
/// Upper bound per JSON page payload (8 MiB).
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
/// Request timeout for Quiver API calls.
const QUIVER_TIMEOUT: Duration = Duration::from_secs(30);

/// Verified release returned by `/apps/{slug}/releases?limit=1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuiverRelease {
    pub version: String,
    pub assets: Vec<QuiverAsset>,
}

/// One platform asset from a Quiver verified release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuiverAsset {
    pub asset: ReleaseAsset,
    pub os: Option<Os>,
    pub architecture: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    #[serde(default)]
    items: Vec<serde_json::Value>,
    #[serde(default)]
    next_cursor: Option<String>,
    #[serde(default)]
    is_done: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct QuiverApp {
    catalog_id: String,
    slug: String,
    name: String,
    project_name: String,
    project_type: String,
    description: String,
    games: Vec<QuiverGame>,
    consoles: Vec<String>,
    based_on: QuiverBasedOn,
    developer: QuiverDeveloper,
    library_art: QuiverArt,
    artwork: String,
    tags: Vec<String>,
    #[serde(rename = "supportedOS")]
    supported_os: Vec<String>,
    release_formats: Vec<String>,
    recommended: u64,
    verified: Option<QuiverVerified>,
    launcher: QuiverLauncher,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverGame {
    title: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverBasedOn {
    console: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverDeveloper {
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverArt {
    capsule: String,
    hero: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct QuiverVerified {
    version: String,
    released_at: f64,
    pinned: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct QuiverLauncher {
    preferred_executables: BTreeMap<String, Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverStatus {
    slug: String,
    provider: String,
    repository: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawRelease {
    version: String,
    assets: Vec<RawAsset>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawAsset {
    url: String,
    filename: String,
    os: String,
    architecture: String,
    size: f64,
    checksum: String,
}

fn validate_base_url(base_url: &str) -> Result<String> {
    let parsed = url::Url::parse(base_url).context("invalid Quiver API URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("Quiver API URL must use http or https");
    }
    Ok(base_url.trim_end_matches('/').to_owned())
}

fn is_safe_cursor(cursor: &str) -> bool {
    !cursor.is_empty()
        && cursor.len() <= 512
        && cursor
            .chars()
            .all(|c| c.is_ascii_graphic() && !matches!(c, '&' | '#' | '%' | '+'))
}

fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 160
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

async fn get_bounded_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut resp = client
        .get(url)
        .timeout(QUIVER_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("could not reach quiverlauncher.com")?;

    if resp.status() == StatusCode::TOO_MANY_REQUESTS {
        bail!("Quiver API rate limit reached (HTTP 429); try again later");
    }
    if !resp.status().is_success() {
        bail!("Quiver API returned HTTP {}", resp.status().as_u16());
    }
    if let Some(len) = resp.content_length()
        && len > MAX_PAGE_BYTES as u64
    {
        bail!("Quiver API response exceeds safety limit");
    }
    let initial_cap = resp
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(MAX_PAGE_BYTES));
    let mut raw = Vec::with_capacity(initial_cap);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading Quiver API response failed")?
    {
        if raw.len().saturating_add(chunk.len()) > MAX_PAGE_BYTES {
            bail!("Quiver API response exceeds safety limit");
        }
        raw.extend_from_slice(&chunk);
    }
    Ok(raw)
}

async fn fetch_pages<T: DeserializeOwned>(
    client: &reqwest::Client,
    base: &str,
    path: &str,
) -> Result<Vec<T>> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    for _ in 0..MAX_QUIVER_PAGES {
        let url = format!("{base}{path}?limit=100{cursor}");
        let raw = get_bounded_bytes(client, &url).await?;
        let page: Page = serde_json::from_slice(&raw).context("invalid Quiver page payload")?;
        for item in page.items {
            if let Ok(parsed) = serde_json::from_value::<T>(item) {
                out.push(parsed);
            }
        }
        match page
            .next_cursor
            .filter(|c| !page.is_done && is_safe_cursor(c))
        {
            Some(next) => cursor = format!("&cursor={next}"),
            None => break,
        }
    }
    Ok(out)
}

/// Fetch and convert all PC recompilation port entries from Quiver's public API.
pub async fn fetch_quiver_catalog(
    client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<CatalogEntry>> {
    let base = validate_base_url(base_url)?;
    let apps: Vec<QuiverApp> = fetch_pages(client, &base, "/apps").await?;
    let statuses: Vec<QuiverStatus> = fetch_pages(client, &base, "/release-status").await?;
    let repos: HashMap<String, QuiverStatus> = statuses
        .into_iter()
        .filter(|s| !s.slug.is_empty())
        .map(|s| (s.slug.clone(), s))
        .collect();

    Ok(apps
        .into_iter()
        .filter(|a| {
            a.project_type.eq_ignore_ascii_case("port")
                && !a.catalog_id.trim().is_empty()
                && is_safe_slug(a.slug.trim())
        })
        .filter_map(|a| convert_app(a, &repos))
        .collect())
}

fn convert_app(app: QuiverApp, repos: &HashMap<String, QuiverStatus>) -> Option<CatalogEntry> {
    let status = repos.get(&app.slug)?;
    let repo_str = status.repository.trim();
    if repo_str.is_empty() || !repo_str.contains('/') {
        return None;
    }
    let (repo, gitlab) = match status.provider.trim().to_ascii_lowercase().as_str() {
        "github" => (Some(repo_str.to_owned()), None),
        "gitlab" => (None, Some(repo_str.to_owned())),
        _ => return None,
    };

    let systems: Vec<String> = app
        .supported_os
        .iter()
        .filter_map(|o| match o.trim().to_ascii_lowercase().as_str() {
            "linux" => Some("linux".to_owned()),
            "windows" => Some("windows".to_owned()),
            "macos" | "mac" | "darwin" => Some("macos".to_owned()),
            _ => None,
        })
        .collect();
    if systems.is_empty() {
        return None;
    }

    let verified = app.verified.unwrap_or_default();
    let has_fmt = |fmt: &str| {
        app.release_formats
            .iter()
            .any(|f| f.eq_ignore_ascii_case(fmt))
    };
    let installable_os: Vec<String> = systems
        .iter()
        .filter(|os| {
            let own = match os.as_str() {
                "linux" => "appimage",
                "windows" => "exe",
                "macos" => "dmg",
                _ => "",
            };
            verified.pinned
                && !verified.version.trim().is_empty()
                && (has_fmt("archive") || (!own.is_empty() && has_fmt(own)))
        })
        .cloned()
        .collect();

    let raw_console = Some(app.based_on.console.as_str())
        .filter(|c| !c.trim().is_empty())
        .or_else(|| app.consoles.first().map(String::as_str))
        .unwrap_or_default();
    let origin = {
        let canon = consoles::canonical(raw_console);
        (!canon.is_empty()).then_some(canon)
    };

    let game = app
        .games
        .into_iter()
        .map(|g| g.title.trim().to_owned())
        .find(|t| !t.is_empty())
        .or_else(|| (!app.name.trim().is_empty()).then(|| app.name.trim().to_owned()));
    let name = if app.project_name.trim().is_empty() {
        app.name.trim().to_owned()
    } else {
        app.project_name.trim().to_owned()
    };
    if name.is_empty() {
        return None;
    }

    let https_only = |u: String| {
        let t = u.trim();
        t.starts_with("https://").then(|| t.to_owned())
    };
    let cover = https_only(app.library_art.capsule).or_else(|| https_only(app.artwork));
    let hero = https_only(app.library_art.hero);
    let released_secs = if verified.released_at.is_finite() && verified.released_at > 0.0 {
        Some((verified.released_at / 1000.0) as i64)
    } else {
        None
    };
    let version = (!verified.version.trim().is_empty()).then(|| verified.version.trim().to_owned());
    let features = map_quiver_features(&app.tags);
    let description =
        (!app.description.trim().is_empty()).then(|| app.description.trim().to_owned());
    let author =
        (!app.developer.name.trim().is_empty()).then(|| app.developer.name.trim().to_owned());

    Some(CatalogEntry {
        id: format!("quiver:{}", app.catalog_id.trim()),
        name,
        game,
        origin,
        repo,
        gitlab,
        version: version.clone(),
        tag: version.clone(),
        blurb: description.clone(),
        description,
        author,
        cover,
        hero,
        systems,
        features,
        sources: vec![CatalogSource::Quiver],
        quiver: Some(QuiverInfo {
            catalog_id: app.catalog_id.trim().to_owned(),
            slug: app.slug.trim().to_owned(),
            version,
            pinned: verified.pinned,
            released_at: released_secs,
            recommended: app.recommended,
            installable_systems: installable_os,
            preferred_executables: app.launcher.preferred_executables,
        }),
        ..Default::default()
    })
}

fn map_quiver_features(tags: &[String]) -> Vec<String> {
    const FEATURES: &[(&str, &str)] = &[
        ("widescreen", "Widescreen"),
        ("ultrawide", "Ultrawide"),
        ("unlocked framerate", "High FPS"),
        ("increased internal resolution", "Upscaling"),
        ("controller support", "Controller"),
        ("keyboard and mouse", "Keyboard & Mouse"),
        ("mod support", "Mods"),
        ("online multiplayer", "Online"),
        ("split screen", "Split Screen"),
        ("hd textures", "HD Textures"),
    ];
    FEATURES
        .iter()
        .filter(|(tag, _)| tags.iter().any(|t| t.eq_ignore_ascii_case(tag)))
        .map(|(_, label)| (*label).to_owned())
        .collect()
}

/// Fetch the newest verified release assets for a Quiver app `slug`.
pub async fn fetch_quiver_release(
    client: &reqwest::Client,
    base_url: &str,
    slug: &str,
) -> Result<Option<QuiverRelease>> {
    let base = validate_base_url(base_url)?;
    let allow_http_assets = base.starts_with("http://");
    if !is_safe_slug(slug) {
        bail!("invalid Quiver app slug");
    }
    let url = format!("{base}/apps/{slug}/releases?limit=1");
    let raw = get_bounded_bytes(client, &url).await?;
    let page: Page = serde_json::from_slice(&raw).context("invalid Quiver release payload")?;
    let Some(first) = page.items.into_iter().next() else {
        return Ok(None);
    };
    let release: RawRelease =
        serde_json::from_value(first).context("invalid Quiver release entry")?;

    let assets = release
        .assets
        .into_iter()
        .filter_map(|a| {
            let url_ok = a.url.starts_with("https://")
                || (allow_http_assets && a.url.starts_with("http://"));
            let sha256 = a
                .checksum
                .trim()
                .strip_prefix("sha256:")
                .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase)?;
            let name = a.filename.trim();
            if !url_ok || name.is_empty() {
                return None;
            }
            let os = match a.os.trim().to_ascii_lowercase().as_str() {
                "linux" => Some(Os::Linux),
                "windows" => Some(Os::Windows),
                "macos" | "mac" | "darwin" => Some(Os::Mac),
                _ => None,
            };
            let size = if a.size.is_finite() && a.size > 0.0 {
                a.size as u64
            } else {
                0
            };
            Some(QuiverAsset {
                asset: ReleaseAsset {
                    name: name.to_owned(),
                    download_url: a.url,
                    size,
                    sha256: Some(sha256),
                },
                os,
                architecture: a.architecture.trim().to_ascii_lowercase(),
            })
        })
        .collect();

    Ok(Some(QuiverRelease {
        version: release.version.trim().to_owned(),
        assets,
    }))
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};

    #[tokio::test]
    async fn fetches_paginated_quiver_ports_and_verified_releases() {
        let sha = "ab".repeat(32);
        let sha_srv = sha.clone();
        let server = TestServer::start(move |req| {
            if req.path == "/apps?limit=100" {
                return Resp::json(serde_json::json!({
                    "items": [
                        {
                            "catalogId": "q_soh",
                            "slug": "ship-of-harkinian",
                            "name": "Ocarina of Time",
                            "projectName": "Ship of Harkinian",
                            "projectType": "port",
                            "description": " Native OoT port. ",
                            "games": [{"title": "The Legend of Zelda: Ocarina of Time"}],
                            "basedOn": {"console": "N64"},
                            "developer": {"name": "HarbourMasters"},
                            "libraryArt": {"capsule": "https://cdn.example/c.webp", "hero": "http://insecure/h.webp"},
                            "tags": ["widescreen", "mod support"],
                            "supportedOS": ["linux", "windows", "macos"],
                            "releaseFormats": ["archive", "appimage"],
                            "recommended": 150,
                            "verified": {"version": "9.3.3", "releasedAt": 1794682030000u64, "pinned": true},
                            "launcher": {"preferredExecutables": {"linux": ["SoH-*.AppImage"]}}
                        },
                        {
                            "catalogId": "q_tool",
                            "slug": "helper-tool",
                            "name": "Tool",
                            "projectType": "tool",
                            "supportedOS": ["linux"]
                        }
                    ],
                    "nextCursor": "page2",
                    "isDone": false
                }));
            }
            if req.path == "/apps?limit=100&cursor=page2" {
                return Resp::json(serde_json::json!({
                    "items": [
                        {
                            "catalogId": "q_unpinned",
                            "slug": "unpinned-port",
                            "name": "Unpinned",
                            "projectType": "port",
                            "basedOn": {"console": "gcn"},
                            "supportedOS": ["windows"],
                            "releaseFormats": ["archive"],
                            "verified": {"version": "1.0", "pinned": false}
                        }
                    ],
                    "isDone": true
                }));
            }
            if req.path.starts_with("/release-status") {
                return Resp::json(serde_json::json!({
                    "items": [
                        {"slug": "ship-of-harkinian", "provider": "github", "repository": "HarbourMasters/Shipwright"},
                        {"slug": "unpinned-port", "provider": "github", "repository": "Example/Unpinned"}
                    ],
                    "isDone": true
                }));
            }
            if req.path.starts_with("/apps/ship-of-harkinian/releases") {
                return Resp::json(serde_json::json!({
                    "items": [{
                        "version": "9.3.3",
                        "assets": [
                            {
                                "filename": "SoH-9.3.3-Linux.AppImage",
                                "url": "https://github.com/HarbourMasters/Shipwright/releases/download/9.3.3/SoH-9.3.3-Linux.AppImage",
                                "os": "linux",
                                "architecture": "x64",
                                "size": 50000,
                                "checksum": format!("sha256:{sha_srv}")
                            },
                            {
                                "filename": "SoH-no-checksum.zip",
                                "url": "https://github.com/HarbourMasters/Shipwright/releases/download/9.3.3/SoH-no-checksum.zip",
                                "os": "linux",
                                "architecture": "x64",
                                "size": 50000,
                                "checksum": ""
                            }
                        ]
                    }]
                }));
            }
            Resp::status(404)
        });

        let client = reqwest::Client::new();
        let entries = fetch_quiver_catalog(&client, &server.url(""))
            .await
            .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, "quiver:q_soh");
        assert_eq!(entries[0].origin.as_deref(), Some("n64"));
        assert_eq!(entries[0].hero, None, "non-https art must be dropped");
        assert_eq!(entries[0].features, vec!["Widescreen", "Mods"]);
        assert_eq!(
            entries[0].quiver.as_ref().unwrap().installable_systems,
            vec!["linux", "windows", "macos"]
        );
        assert_eq!(entries[1].origin.as_deref(), Some("gc"));
        assert!(
            entries[1]
                .quiver
                .as_ref()
                .unwrap()
                .installable_systems
                .is_empty()
        );

        let rel = fetch_quiver_release(&client, &server.url(""), "ship-of-harkinian")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rel.version, "9.3.3");
        assert_eq!(rel.assets.len(), 1);
        assert_eq!(rel.assets[0].asset.sha256.as_deref(), Some(sha.as_str()));
    }

    #[tokio::test]
    async fn reports_rate_limit_cleanly() {
        let server = TestServer::start(|_| Resp::status(429));
        let client = reqwest::Client::new();
        let err = fetch_quiver_release(&client, &server.url(""), "slug")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("429"));
    }
}
