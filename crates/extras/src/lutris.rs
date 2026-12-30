//! Keyless Lutris game catalogue fallback (`lutris.net/api/games`):
//! descriptions, release years, genres, cover art, and backgrounds for PC and
//! emulated games when primary databases have no match.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{ExtraInfo, Runner};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::Instant;

use crate::{title_match, util};

pub const DEFAULT_BASE: &str = "https://lutris.net";
pub const SOURCE_NAME: &str = "Lutris";
pub const LUTRIS_NONE: &str = "none";

const REQUEST_GAP: Duration = Duration::from_millis(500);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const FOUND_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const MISSING_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

/// Overridable Lutris API endpoints for offline tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub base: String,
    pub pace: Duration,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE.to_owned(),
            pace: REQUEST_GAP,
        }
    }
}

/// Which library game to resolve on Lutris.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub runner: Runner,
    pub app_name: String,
    pub title: String,
    pub release_year: Option<u32>,
    /// Pinned Lutris slug (`iroriLutrisSlug`), or [`LUTRIS_NONE`].
    pub chosen: Option<String>,
}

/// Normalized game record from Lutris.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LutrisGame {
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    pub cover_url: Option<String>,
    pub background_url: Option<String>,
}

/// Shared paced Lutris client.
pub struct Client {
    endpoints: Endpoints,
    pace: tokio::sync::Mutex<Option<Instant>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self::with_endpoints(Endpoints::default())
    }

    pub fn with_endpoints(endpoints: Endpoints) -> Self {
        Self {
            endpoints,
            pace: tokio::sync::Mutex::new(None),
        }
    }

    async fn get_json(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        irori_core_io::net::ensure_online()?;
        if !self.endpoints.pace.is_zero() {
            let mut next = self.pace.lock().await;
            let now = Instant::now();
            let start = next.map_or(now, |n| n.max(now));
            tokio::time::sleep_until(start).await;
            *next = Some(start + self.endpoints.pace);
        }
        let url = format!("{}{path}", self.endpoints.base.trim_end_matches('/'));
        let resp = irori_core_io::http::client()
            .get(&url)
            .query(query)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach Lutris")?;
        let status = resp.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            bail!("Lutris returned HTTP {status}");
        }
        let bytes = util::read_bounded_bytes(resp, MAX_BODY_BYTES, "Lutris").await?;
        let val = serde_json::from_slice(&bytes).context("Lutris returned unexpected JSON")?;
        Ok(Some(val))
    }

    /// Search Lutris games matching `query`.
    pub async fn search(&self, query: &str) -> Result<Vec<LutrisGame>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let Some(body) = self.get_json("/api/games", &[("search", q)]).await? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for item in body
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(game) = parse_game(item, None)
                && !out.iter().any(|g: &LutrisGame| g.slug == game.slug)
            {
                out.push(game);
            }
        }
        Ok(out)
    }

    /// Fetch full detail for one Lutris `slug`.
    pub async fn game(&self, slug: &str) -> Result<Option<LutrisGame>> {
        let slug = slug.trim();
        if slug.is_empty()
            || !slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Ok(None);
        }
        let Some(body) = self.get_json(&format!("/api/games/{slug}"), &[]).await? else {
            return Ok(None);
        };
        Ok(parse_game(&body, Some(slug)))
    }
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn https_url(raw: Option<&str>) -> Option<String> {
    util::validated_https_url(raw?, &["lutris.net", "images.igdb.com"])
}

fn parse_year(v: Option<&Value>) -> Option<u32> {
    match v {
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|y| u32::try_from(y).ok())
            .filter(|&y| y > 1950),
        Some(Value::String(s)) => s.trim().get(..4)?.parse().ok().filter(|&y| y > 1950),
        _ => None,
    }
}

fn strip_html(raw: &str) -> Option<String> {
    let re_tags = lazy_regex::lazy_regex!(r"<[^>]+>");
    let re_ws = lazy_regex::lazy_regex!(r"\s+");
    let no_tags = re_tags.replace_all(raw, " ");
    let decoded = no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    let clean = re_ws.replace_all(decoded.trim(), " ").into_owned();
    (!clean.is_empty()).then_some(clean)
}

fn parse_genres(v: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    for item in v.and_then(Value::as_array).into_iter().flatten() {
        let name = match item {
            Value::String(s) => Some(s.as_str()),
            other => other.get("name").and_then(Value::as_str),
        };
        if let Some(n) = name.map(str::trim).filter(|s| !s.is_empty())
            && !out.iter().any(|g: &String| g.eq_ignore_ascii_case(n))
        {
            out.push(n.to_owned());
        }
    }
    out
}

fn parse_game(v: &Value, fallback_slug: Option<&str>) -> Option<LutrisGame> {
    let name = str_field(v, "name")?;
    let slug = str_field(v, "slug").or(fallback_slug)?;
    Some(LutrisGame {
        slug: slug.to_owned(),
        name: name.to_owned(),
        description: str_field(v, "description").and_then(strip_html),
        year: parse_year(v.get("year")),
        genres: parse_genres(v.get("genres")),
        cover_url: https_url(str_field(v, "coverart"))
            .or_else(|| https_url(str_field(v, "cover_url"))),
        background_url: https_url(str_field(v, "background_url"))
            .or_else(|| https_url(str_field(v, "banner_url"))),
    })
}

/// Disk cache folder for Lutris lookups.
pub fn cache_dir() -> PathBuf {
    util::cache_dir("lutris")
}

fn cache_file(dir: &Path, lookup: &Lookup) -> PathBuf {
    let choice = lookup
        .chosen
        .as_deref()
        .map(|c| format!("-slug{}", irori_core::paths::sanitize(c)))
        .unwrap_or_default();
    dir.join(format!(
        "{}-{}{choice}.json",
        lookup.runner.id(),
        irori_core::paths::sanitize(&lookup.app_name)
    ))
}

/// Forget the cached Lutris lookup for `lookup`.
pub async fn forget(dir: &Path, lookup: &Lookup) {
    let path = cache_file(dir, lookup);
    if let Err(e) = tokio::fs::remove_file(&path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("forgetting Lutris answer: {e}");
    }
}

/// Resolve `lookup` on Lutris (cached 30d hit / 7d miss).
pub async fn game_for(client: &Client, dir: &Path, lookup: &Lookup) -> Result<Option<LutrisGame>> {
    if lookup.chosen.as_deref() == Some(LUTRIS_NONE) {
        return Ok(None);
    }
    let path = cache_file(dir, lookup);
    if let Some((found, age)) = util::cache_read_entry::<Option<LutrisGame>>(&path).await {
        let ttl = if found.is_some() {
            FOUND_TTL
        } else {
            MISSING_TTL
        };
        if age <= ttl {
            return Ok(found);
        }
    }

    let found = match lookup.chosen.as_deref() {
        Some(slug) => client.game(slug).await?,
        None => {
            let results = client.search(&lookup.title).await?;
            let matched = results.into_iter().find(|g| {
                title_match::same_game(&lookup.title, lookup.release_year, &g.name, g.year)
            });
            match matched {
                Some(hit) => client.game(&hit.slug).await?.or(Some(hit)),
                None => None,
            }
        }
    };

    if let Err(e) = util::cache_write(&path, &found).await {
        tracing::warn!("caching Lutris answer: {e:#}");
    }
    Ok(found)
}

/// Fill missing fields of `info` from Lutris's record.
pub fn fill_extra(info: &mut ExtraInfo, game: &LutrisGame) -> bool {
    let mut filled = false;
    let empty = |s: &Option<String>| s.as_deref().is_none_or(|v| v.trim().is_empty());
    if empty(&info.description)
        && empty(&info.short_description)
        && let Some(desc) = &game.description
    {
        info.description = Some(desc.clone());
        filled = true;
    }
    if empty(&info.release_date)
        && let Some(year) = game.year
    {
        info.release_date = Some(year.to_string());
        filled = true;
    }
    if info.genres.is_empty() && !game.genres.is_empty() {
        info.genres = game.genres.clone();
        filled = true;
    }
    if info.art_cover.is_none()
        && let Some(cover) = &game.cover_url
    {
        info.art_cover = Some(cover.clone());
        filled = true;
    }
    if info.art_background.is_none()
        && let Some(bg) = &game.background_url
    {
        info.art_background = Some(bg.clone());
        filled = true;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    filled
}

#[cfg(test)]
mod tests {
    use irori_depot::test_server::{Resp, TestServer};

    use super::*;

    #[tokio::test]
    async fn searches_fetches_detail_strips_html_and_filters_https_art() {
        let server = TestServer::start(|req| match req.path.split('?').next().unwrap_or("") {
            "/api/games" => Resp::json(serde_json::json!({
                "results": [
                    {"slug": "portal-2", "name": "Portal 2", "year": 2011},
                    {"slug": "portal", "name": "Portal", "year": 2007}
                ]
            })),
            "/api/games/portal" => Resp::json(serde_json::json!({
                "slug": "portal",
                "name": "Portal",
                "year": 2007,
                "description": "<p>Test &amp; <b>think</b> with portals.</p>",
                "genres": [{"name": "Puzzle"}],
                "coverart": "https://lutris.net/media/cover.jpg",
                "background_url": "http://insecure.example/bg.jpg"
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            base: server.url(""),
            pace: Duration::ZERO,
        });
        let lookup = Lookup {
            runner: Runner::Sideload,
            app_name: "p1".into(),
            title: "Portal".into(),
            release_year: Some(2007),
            chosen: None,
        };

        let found = game_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.slug, "portal");
        assert_eq!(
            found.description.as_deref(),
            Some("Test & think with portals.")
        );
        assert_eq!(
            found.cover_url.as_deref(),
            Some("https://lutris.net/media/cover.jpg")
        );
        assert!(found.background_url.is_none(), "non-HTTPS URL rejected");

        let mut extra = ExtraInfo::default();
        assert!(fill_extra(&mut extra, &found));
        assert_eq!(extra.details_from.as_deref(), Some("Lutris"));

        // Path-traversal slug rejected without network traffic; LUTRIS_NONE skips lookup.
        let before = server.requests().len();
        assert!(client.game("../evil").await.unwrap().is_none());
        let none_lookup = Lookup {
            chosen: Some(LUTRIS_NONE.into()),
            ..lookup.clone()
        };
        assert!(
            game_for(&client, dir.path(), &none_lookup)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(server.requests().len(), before);

        // Pinned slug and host allowlist rejection work; forget clears disk cache.
        assert!(https_url(Some("https://evil.example/cover.jpg")).is_none());
        assert!(https_url(Some("https://images.igdb.com/igdb/image/upload/co1.jpg")).is_some());
        forget(dir.path(), &lookup).await;
        assert!(
            game_for(&client, dir.path(), &lookup)
                .await
                .unwrap()
                .is_some()
        );
        assert!(server.requests().len() > before);
    }
}
