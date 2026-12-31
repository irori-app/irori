//! Public `unbaked.games` catalog index and lazy per-game project API client.
//!
//! Fetches `/games.json` with conditional HTTP headers (`ETag` /
//! `If-Modified-Since`) and resolves individual game repositories lazily via
//! `/games/{slug}.json` on demand.

use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use serde::Deserialize;

use crate::catalog::{AboutInfo, CatalogEntry, CatalogSource, UnbakedInfo};
use crate::consoles;

/// Default public `unbaked.games` API root.
pub const DEFAULT_UNBAKED_API_URL: &str = "https://unbaked.games/api";

/// Upper bound on `/games.json` payload size.
pub const MAX_UNBAKED_INDEX_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound on a single `/games/{slug}.json` payload size.
pub const MAX_UNBAKED_GAME_BYTES: usize = 2 * 1024 * 1024;
/// Request timeout for `unbaked.games` API calls.
const UNBAKED_TIMEOUT: Duration = Duration::from_secs(30);

/// Outcome of a conditional `/games.json` fetch.
#[derive(Debug, Clone)]
pub enum UnbakedFetchStatus {
    /// Server confirmed `304 Not Modified`.
    NotModified,
    /// Fresh filtered entries parsed from `/games.json`.
    Updated {
        entries: Vec<CatalogEntry>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GamesIndex {
    games: Vec<RawGameSummary>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawGameSummary {
    slug: String,
    title: String,
    platform: String,
    year: Option<u32>,
    methods: Vec<String>,
    toolchains: Vec<String>,
    has_public_code: bool,
    native_build: bool,
    stars: Option<u64>,
    last_push: Option<String>,
    runs_on: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawGameDetail {
    slug: String,
    title: String,
    platform: String,
    year: Option<u32>,
    genre: Option<String>,
    projects: Vec<RawProject>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawProject {
    name: String,
    url: String,
    methods: Vec<String>,
    toolchain: Option<String>,
    stars: Option<u64>,
    last_push: Option<String>,
    runs_on: Vec<String>,
    license: Option<String>,
    archived: bool,
    description: Option<String>,
    notes: Option<String>,
}

fn validate_base_url(base_url: &str) -> Result<String> {
    let parsed = url::Url::parse(base_url).context("invalid unbaked.games API URL")?;
    if !matches!(parsed.scheme(), "https" | "http") {
        bail!("unbaked.games API URL must use http or https");
    }
    Ok(base_url.trim_end_matches('/').to_owned())
}

/// Validate an `unbaked.games` game slug before placing it in a request path or cache filename.
fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 160
        && !slug.starts_with('.')
        && !slug.contains("..")
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse_pc_systems(runs_on: &[String]) -> Vec<String> {
    let mut systems = Vec::new();
    for raw in runs_on {
        let mapped = match raw.trim().to_ascii_lowercase().as_str() {
            "windows" => Some("windows"),
            "linux" => Some("linux"),
            "macos" | "mac" | "darwin" => Some("macos"),
            _ => None,
        };
        if let Some(sys) = mapped
            && !systems.iter().any(|s: &String| s == sys)
        {
            systems.push(sys.to_owned());
        }
    }
    systems
}

fn clean_opt(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn clean_license(raw: Option<String>) -> Option<String> {
    clean_opt(raw).filter(|l| !l.eq_ignore_ascii_case("none"))
}

fn collect_tags(methods: &[String], toolchains: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in methods.iter().chain(toolchains.iter()) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|t: &String| t.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn parse_repo_url(raw_url: &str) -> (Option<String>, Option<String>, Option<String>) {
    let trimmed = raw_url.trim();
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return (None, None, None);
    };
    if parsed.scheme() != "https" {
        return (None, None, None);
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return (None, None, None);
    };
    let path = parsed.path().trim_matches('/');
    if path.is_empty() {
        return (None, None, None);
    }
    let clean_path = path.strip_suffix(".git").unwrap_or(path);
    if host == "github.com" || host == "www.github.com" {
        let mut parts = clean_path.split('/');
        if let (Some(owner), Some(repo)) = (parts.next(), parts.next())
            && !owner.is_empty()
            && !repo.is_empty()
        {
            return (Some(format!("{owner}/{repo}")), None, None);
        }
        return (None, None, None);
    }
    if host == "gitlab.com" || host == "www.gitlab.com" {
        return (None, Some(clean_path.to_owned()), None);
    }
    (Some(clean_path.to_owned()), None, Some(host))
}

async fn read_bounded(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        bail!("unbaked.games API response exceeds safety limit");
    }
    let initial_cap = resp
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(max_bytes));
    let mut raw = Vec::with_capacity(initial_cap);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| e.without_url())
        .context("reading unbaked.games API response failed")?
    {
        if raw.len().saturating_add(chunk.len()) > max_bytes {
            bail!("unbaked.games API response exceeds safety limit");
        }
        raw.extend_from_slice(&chunk);
    }
    Ok(raw)
}

/// Fetch and filter PC-runnable public-code games from `unbaked.games/api/games.json`.
pub async fn fetch_unbaked_catalog(
    client: &reqwest::Client,
    base_url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<UnbakedFetchStatus> {
    let base = validate_base_url(base_url)?;
    let url = format!("{base}/games.json");
    let mut req = client.get(&url).timeout(UNBAKED_TIMEOUT);
    if let Some(tag) = etag.filter(|s| !s.is_empty()) {
        req = req.header(IF_NONE_MATCH, tag);
    }
    if let Some(lm) = last_modified.filter(|s| !s.is_empty()) {
        req = req.header(IF_MODIFIED_SINCE, lm);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("could not reach unbaked.games")?;

    if resp.status() == StatusCode::NOT_MODIFIED {
        return Ok(UnbakedFetchStatus::NotModified);
    }
    if resp.status() == StatusCode::TOO_MANY_REQUESTS {
        bail!("unbaked.games rate limit reached (HTTP 429); try again later");
    }
    if !resp.status().is_success() {
        bail!("unbaked.games API returned HTTP {}", resp.status().as_u16());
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

    let raw = read_bounded(resp, MAX_UNBAKED_INDEX_BYTES).await?;
    let entries = parse_games_index(&raw)?;
    Ok(UnbakedFetchStatus::Updated {
        entries,
        etag: new_etag,
        last_modified: new_lm,
    })
}

/// Parse a raw `/games.json` payload into filtered PC-runnable [`CatalogEntry`] rows.
fn parse_games_index(raw: &[u8]) -> Result<Vec<CatalogEntry>> {
    if raw.len() > MAX_UNBAKED_INDEX_BYTES {
        bail!("unbaked.games index exceeds safety limit");
    }
    let index: GamesIndex =
        serde_json::from_slice(raw).context("invalid unbaked.games index JSON")?;
    Ok(index
        .games
        .into_iter()
        .filter_map(convert_summary)
        .collect())
}

fn convert_summary(g: RawGameSummary) -> Option<CatalogEntry> {
    if !g.has_public_code {
        return None;
    }
    let slug = g.slug.trim();
    let title = g.title.trim();
    if !is_safe_slug(slug) || title.is_empty() {
        return None;
    }
    let systems = parse_pc_systems(&g.runs_on);
    if systems.is_empty() {
        return None;
    }
    let origin = {
        let canon = consoles::canonical(&g.platform);
        (!canon.is_empty()).then_some(canon)
    };
    let tags = collect_tags(&g.methods, &g.toolchains);
    let about = g.year.filter(|&y| y > 0).map(|y| AboutInfo {
        released: Some(y.to_string()),
        ..Default::default()
    });
    let released = clean_opt(g.last_push);
    Some(CatalogEntry {
        id: format!("unbaked:{slug}"),
        name: title.to_owned(),
        game: Some(title.to_owned()),
        origin,
        released,
        stars: g.stars.filter(|&n| n > 0),
        systems,
        tags,
        about,
        sources: vec![CatalogSource::Unbaked],
        unbaked: Some(UnbakedInfo {
            slug: slug.to_owned(),
            methods: g.methods,
            toolchains: g.toolchains,
            native_build: g.native_build,
        }),
        ..Default::default()
    })
}

/// Fetch and convert individual upstream projects for one `unbaked.games` game `slug`.
pub async fn fetch_unbaked_game_projects(
    client: &reqwest::Client,
    base_url: &str,
    slug: &str,
) -> Result<Vec<CatalogEntry>> {
    let base = validate_base_url(base_url)?;
    let slug = slug.trim();
    if !is_safe_slug(slug) {
        bail!("invalid unbaked.games slug");
    }
    let url = format!("{base}/games/{slug}.json");
    let resp = client
        .get(&url)
        .timeout(UNBAKED_TIMEOUT)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("could not reach unbaked.games")?;

    if resp.status() == StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    if resp.status() == StatusCode::TOO_MANY_REQUESTS {
        bail!("unbaked.games rate limit reached (HTTP 429); try again later");
    }
    if !resp.status().is_success() {
        bail!("unbaked.games API returned HTTP {}", resp.status().as_u16());
    }
    let raw = read_bounded(resp, MAX_UNBAKED_GAME_BYTES).await?;
    parse_game_projects(&raw, slug)
}

/// Parse a raw `/games/{slug}.json` payload into per-project [`CatalogEntry`] items.
fn parse_game_projects(raw: &[u8], fallback_slug: &str) -> Result<Vec<CatalogEntry>> {
    if raw.len() > MAX_UNBAKED_GAME_BYTES {
        bail!("unbaked.games detail payload exceeds safety limit");
    }
    let detail: RawGameDetail =
        serde_json::from_slice(raw).context("invalid unbaked.games detail JSON")?;
    let slug = if is_safe_slug(detail.slug.trim()) {
        detail.slug.trim()
    } else {
        fallback_slug.trim()
    };
    let game_title = clean_opt(Some(detail.title));
    let origin = {
        let canon = consoles::canonical(&detail.platform);
        (!canon.is_empty()).then_some(canon)
    };
    let genre = clean_opt(detail.genre);
    let year_str = detail.year.filter(|&y| y > 0).map(|y| y.to_string());

    let mut out = Vec::new();
    for (idx, proj) in detail.projects.into_iter().enumerate() {
        let (repo, gitlab, server) = parse_repo_url(&proj.url);
        if repo.is_none() && gitlab.is_none() && server.is_none() {
            continue;
        }
        let name = clean_opt(Some(proj.name))
            .or_else(|| game_title.clone())
            .unwrap_or_else(|| format!("{slug}-{idx}"));
        let systems = parse_pc_systems(&proj.runs_on);
        let toolchains: Vec<String> = clean_opt(proj.toolchain).into_iter().collect();
        let tags = collect_tags(&proj.methods, &toolchains);
        let desc = clean_opt(proj.description);
        let notes = clean_opt(proj.notes);
        let (blurb, description) = match (desc, notes) {
            (Some(d), Some(n)) => (Some(d), Some(n)),
            (Some(d), None) => (Some(d.clone()), Some(d)),
            (None, Some(n)) => (Some(n.clone()), Some(n)),
            (None, None) => (None, None),
        };
        let native_build = !systems.is_empty() && !proj.archived;
        let about = year_str.as_ref().map(|y| AboutInfo {
            released: Some(y.clone()),
            ..Default::default()
        });
        out.push(CatalogEntry {
            id: format!("unbaked-proj:{slug}:{idx}"),
            name,
            game: game_title.clone(),
            origin: origin.clone(),
            repo,
            gitlab,
            server,
            released: clean_opt(proj.last_push),
            stars: proj.stars.filter(|&n| n > 0),
            archived: proj.archived,
            blurb,
            description,
            systems,
            tags,
            license: clean_license(proj.license),
            genre: genre.clone(),
            about,
            sources: vec![CatalogSource::Unbaked],
            unbaked: Some(UnbakedInfo {
                slug: slug.to_owned(),
                methods: proj.methods,
                toolchains,
                native_build,
            }),
            ..Default::default()
        });
    }
    Ok(out)
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]
mod tests {
    use super::*;
    use irori_test_server::{Resp, TestServer};

    #[tokio::test]
    async fn fetches_index_with_etag_filters_non_pc_and_resolves_projects() {
        let server = TestServer::start(|req| {
            if req.path == "/games.json" {
                let has_etag = req
                    .headers
                    .iter()
                    .any(|(k, v)| k.eq_ignore_ascii_case("if-none-match") && v == "\"u1\"");
                if has_etag {
                    return Resp::status(304);
                }
                return Resp {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/json".into()),
                        ("ETag".into(), "\"u1\"".into()),
                    ],
                    body: serde_json::to_vec(&serde_json::json!({
                        "games": [
                            {
                                "slug": "doom-3",
                                "title": "Doom 3",
                                "platform": "PC",
                                "year": 2004,
                                "methods": ["Source release", "Source port"],
                                "toolchains": ["idTech4"],
                                "has_public_code": true,
                                "native_build": true,
                                "stars": 4200,
                                "last_push": "2026-12-20",
                                "runs_on": ["Windows", "Linux", "macOS", "Android"]
                            },
                            {
                                "slug": "decomp-only",
                                "title": "Decomp Only",
                                "platform": "Wii",
                                "year": 2008,
                                "methods": ["Matching decomp"],
                                "has_public_code": true,
                                "native_build": false,
                                "stars": 50,
                                "runs_on": ["Windows"]
                            },
                            {
                                "slug": "mobile-only",
                                "title": "Mobile Only",
                                "platform": "Mobile",
                                "has_public_code": true,
                                "native_build": true,
                                "runs_on": ["Android"]
                            },
                            {
                                "slug": "no-code",
                                "title": "Candidate",
                                "platform": "N64",
                                "has_public_code": false,
                                "native_build": true,
                                "runs_on": ["Windows"]
                            }
                        ]
                    }))
                    .unwrap(),
                    ..Default::default()
                };
            }
            if req.path == "/games/doom-3.json" {
                return Resp::json(serde_json::json!({
                    "slug": "doom-3",
                    "title": "Doom 3",
                    "platform": "PC",
                    "year": 2004,
                    "genre": "FPS",
                    "projects": [
                        {
                            "name": "dhewm3",
                            "url": "https://github.com/dhewm/dhewm3",
                            "methods": ["Source port"],
                            "toolchain": "SDL2",
                            "stars": 2600,
                            "last_push": "2026-12-18",
                            "runs_on": ["Windows", "Linux", "macOS"],
                            "license": "GPL-3.0",
                            "archived": false,
                            "description": "Doom 3 source port"
                        },
                        {
                            "name": "doom3-source",
                            "url": "https://github.com/id-Software/DOOM-3",
                            "methods": ["Source release"],
                            "stars": 4200,
                            "runs_on": [],
                            "license": "GPL-3.0",
                            "archived": false,
                            "description": "Original source release"
                        },
                        {
                            "name": "gitlab-fork",
                            "url": "https://gitlab.com/team/d3fork",
                            "methods": ["Source port"],
                            "runs_on": ["Linux"],
                            "license": "none",
                            "archived": true
                        },
                        {
                            "name": "bad-http",
                            "url": "http://insecure.example/repo",
                            "methods": ["Source port"],
                            "runs_on": ["Linux"]
                        }
                    ]
                }));
            }
            Resp::status(404)
        });

        let client = reqwest::Client::new();
        let base = server.url("");
        let first = fetch_unbaked_catalog(&client, &base, None, None)
            .await
            .unwrap();
        let etag = match first {
            UnbakedFetchStatus::Updated { entries, etag, .. } => {
                assert_eq!(entries.len(), 2);
                assert_eq!(entries[0].id, "unbaked:doom-3");
                assert_eq!(entries[0].origin.as_deref(), Some("pc"));
                assert_eq!(entries[0].systems, vec!["windows", "linux", "macos"]);
                assert!(entries[0].unbaked.as_ref().unwrap().native_build);
                assert_eq!(entries[1].id, "unbaked:decomp-only");
                assert!(!entries[1].unbaked.as_ref().unwrap().native_build);
                etag
            }
            UnbakedFetchStatus::NotModified => panic!("expected updated"),
        };

        let second = fetch_unbaked_catalog(&client, &base, etag.as_deref(), None)
            .await
            .unwrap();
        assert!(matches!(second, UnbakedFetchStatus::NotModified));

        let projects = fetch_unbaked_game_projects(&client, &base, "doom-3")
            .await
            .unwrap();
        assert_eq!(projects.len(), 3, "non-https project must be dropped");
        assert_eq!(projects[0].id, "unbaked-proj:doom-3:0");
        assert_eq!(projects[0].repo.as_deref(), Some("dhewm/dhewm3"));
        assert_eq!(projects[0].systems, vec!["windows", "linux", "macos"]);
        assert!(projects[0].unbaked.as_ref().unwrap().native_build);
        assert_eq!(projects[1].systems, Vec::<String>::new());
        assert!(!projects[1].unbaked.as_ref().unwrap().native_build);
        assert_eq!(projects[2].gitlab.as_deref(), Some("team/d3fork"));
        assert_eq!(projects[2].license, None);
        assert!(projects[2].archived);
    }

    #[tokio::test]
    async fn rejects_unsafe_slugs_and_oversized_payloads() {
        let server = TestServer::start(|_| Resp {
            status: 200,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                (
                    "Content-Length".into(),
                    (MAX_UNBAKED_INDEX_BYTES + 1).to_string(),
                ),
            ],
            ..Default::default()
        });
        let client = reqwest::Client::new();
        for bad in ["", "../etc/passwd", "a/b", ".hidden", "has space"] {
            assert!(!is_safe_slug(bad), "expected unsafe: {bad}");
            assert!(
                fetch_unbaked_game_projects(&client, &server.url(""), bad)
                    .await
                    .is_err()
            );
        }
        let err = fetch_unbaked_catalog(&client, &server.url(""), None, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("safety limit"));
    }
}
