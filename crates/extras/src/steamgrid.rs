//! SteamGridDB: game search and artwork listings for picking custom art.
//!
//! The API key is stored in `<config>/steamgriddb.json` through `irori_secrets`
//! and exposed by `Backend::cached_steamgrid_api_key`. It is wrapped in
//! [`ApiKey`], whose `Debug` output is redacted, and it is never logged or put
//! into error messages.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::{ExtraInfo, Runner};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{title_match, util};

const BASE: &str = "https://www.steamgriddb.com/api/v2";
const TIMEOUT: Duration = Duration::from_secs(20);
const AUTO_HIT_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const AUTO_MISS_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Prefix of keys Heroic encrypted with Electron's safeStorage.
const HEROIC_ENCRYPTED_PREFIX: &str = "sgdb:v1:";

/// Overridable SteamGridDB base URL for deterministic offline tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub base: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            base: BASE.to_owned(),
        }
    }
}

/// A SteamGridDB API key.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

impl ApiKey {
    /// A trimmed, non-empty key. Heroic's encrypted form is not usable.
    pub fn new(key: &str) -> Option<Self> {
        let key = key.trim();
        (!key.is_empty() && !key.starts_with(HEROIC_ENCRYPTED_PREFIX))
            .then(|| Self(key.to_string()))
    }
}

/// A search hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SgdbGame {
    pub id: u64,
    pub name: String,
    /// Unix timestamp of the release date, when SteamGridDB provides one.
    #[serde(default)]
    pub release_date: Option<i64>,
}

impl SgdbGame {
    /// Four-digit release year derived from [`Self::release_date`].
    pub fn release_year(&self) -> Option<u32> {
        let ts = self.release_date?;
        let dt = time::OffsetDateTime::from_unix_timestamp(ts).ok()?;
        u32::try_from(dt.year()).ok().filter(|&y| y > 0)
    }
}

/// An artwork asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SgdbImage {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    /// The full-size picture's size in pixels, when the source says it
    /// (SteamGridDB does).
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    /// MIME type reported by SteamGridDB (e.g. `"image/png"`, `"image/webp"`, `"image/gif"`).
    #[serde(default)]
    pub mime: Option<String>,
}

impl SgdbImage {
    /// Width and height, when both are known.
    pub fn size(&self) -> Option<(u32, u32)> {
        Some((
            self.width.filter(|w| *w > 0)?,
            self.height.filter(|h| *h > 0)?,
        ))
    }

    /// Whether this SteamGridDB asset is animated (`image/webp` or `image/gif`).
    pub fn is_animated(&self) -> bool {
        if let Some(mime) = self.mime.as_deref() {
            let m = mime.trim();
            return m.eq_ignore_ascii_case("image/webp") || m.eq_ignore_ascii_case("image/gif");
        }
        let path = self.url.split(['?', '#']).next().unwrap_or(&self.url);
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gif") || e.eq_ignore_ascii_case("webp"))
    }
}

/// Optional filters for artwork listings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageFilter {
    /// e.g. `"600x900"`, `"920x430"`.
    pub dimensions: Vec<String>,
    /// e.g. `"alternate"`, `"material"`.
    pub styles: Vec<String>,
    /// e.g. `"static"`, `"animated"`.
    pub types: Vec<String>,
}

impl ImageFilter {
    fn query(&self) -> String {
        let mut parts = Vec::new();
        if !self.dimensions.is_empty() {
            parts.push(format!(
                "dimensions={}",
                util::encode_component(&self.dimensions.join(","))
            ));
        }
        if !self.styles.is_empty() {
            parts.push(format!(
                "styles={}",
                util::encode_component(&self.styles.join(","))
            ));
        }
        if !self.types.is_empty() {
            parts.push(format!(
                "types={}",
                util::encode_component(&self.types.join(","))
            ));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("?{}", parts.join("&"))
        }
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    #[serde(default = "Option::default")]
    data: Option<T>,
    #[serde(default)]
    errors: Vec<String>,
}

/// Decode the response envelope.
fn unwrap_envelope<T: DeserializeOwned>(body: &[u8], what: &str) -> Result<T> {
    let env: Envelope<T> = serde_json::from_slice(body)
        .with_context(|| format!("SteamGridDB: unexpected {what} response"))?;
    if !env.success {
        let msg = if env.errors.is_empty() {
            format!("SteamGridDB: {what} failed")
        } else {
            format!("SteamGridDB: {}", env.errors.join(", "))
        };
        bail!(msg);
    }
    env.data
        .with_context(|| format!("SteamGridDB: {what} returned no data"))
}

async fn get_at<T: DeserializeOwned>(
    base: &str,
    key: &ApiKey,
    path: &str,
    what: &str,
) -> Result<T> {
    let resp = irori_core::http::client()
        .get(format!("{}{path}", base.trim_end_matches('/')))
        .bearer_auth(&key.0)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("SteamGridDB {what} failed: {}", e.without_url()))?;
    let status = resp.status();
    let body = resp
        .bytes()
        .await
        .context("SteamGridDB: reading response")?;
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        bail!("SteamGridDB rejected the API key. Check it in Settings.");
    }
    if !status.is_success() {
        if let Ok(env) = serde_json::from_slice::<Envelope<serde_json::Value>>(&body)
            && !env.errors.is_empty()
        {
            bail!("SteamGridDB: {}", env.errors.join(", "));
        }
        bail!("SteamGridDB {what} failed (HTTP {status})");
    }
    unwrap_envelope(&body, what)
}

async fn get<T: DeserializeOwned>(key: &ApiKey, path: &str, what: &str) -> Result<T> {
    get_at(BASE, key, path, what).await
}

/// Look up a SteamGridDB game by its exact Steam App ID.
pub async fn game_by_steam_id(key: &ApiKey, steam_app_id: u32) -> Result<Option<SgdbGame>> {
    game_by_steam_id_at(BASE, key, steam_app_id).await
}

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Look up a SteamGridDB game by Steam App ID against a custom base URL.
pub async fn game_by_steam_id_at(
    base: &str,
    key: &ApiKey,
    steam_app_id: u32,
) -> Result<Option<SgdbGame>> {
    let resp = irori_core::http::client()
        .get(format!(
            "{}/games/steam/{steam_app_id}",
            base.trim_end_matches('/')
        ))
        .bearer_auth(&key.0)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("SteamGridDB steam lookup failed: {}", e.without_url()))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        bail!("SteamGridDB returned HTTP {}", status.as_u16());
    }
    let body = util::read_bounded_bytes(resp, MAX_BODY_BYTES, "SteamGridDB").await?;
    Ok(unwrap_envelope::<SgdbGame>(&body, "game").ok())
}

/// Which library artwork slots still need filling via personal-key SteamGridDB.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NeededArt {
    pub cover: bool,
    pub square: bool,
    pub wide: bool,
    pub background: bool,
    pub logo: bool,
    pub icon: bool,
}

impl NeededArt {
    pub fn any(self) -> bool {
        self.cover || self.square || self.wide || self.background || self.logo || self.icon
    }
}

/// Input for automatic personal-key SteamGridDB artwork gap-fill.
#[derive(Debug, Clone)]
pub struct AutoLookup {
    pub runner: Runner,
    pub app_name: String,
    pub title: String,
    pub release_year: Option<u32>,
    pub steam_app_id: Option<u32>,
}

/// Disk cache folder for automatic SteamGridDB game-ID matches.
pub fn auto_cache_dir() -> PathBuf {
    util::cache_dir("steamgriddb")
}

fn auto_cache_file(dir: &Path, lookup: &AutoLookup) -> PathBuf {
    dir.join(format!(
        "{}-{}.json",
        lookup.runner.id(),
        irori_core::paths::sanitize(&lookup.app_name)
    ))
}

/// Forget the cached SteamGridDB auto-match for `lookup`.
pub async fn forget_auto(dir: &Path, lookup: &AutoLookup) {
    let path = auto_cache_file(dir, lookup);
    if let Err(e) = tokio::fs::remove_file(&path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("forgetting SteamGridDB auto match: {e}");
    }
}

fn pick_https_url(images: Vec<SgdbImage>) -> Option<String> {
    images
        .into_iter()
        .find_map(|i| util::validated_https_url(&i.url, &["steamgriddb.com"]))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedSlot {
    url: Option<String>,
    fetched_at: u64,
}

impl CachedSlot {
    fn is_fresh(&self, now: u64) -> bool {
        let ttl = if self.url.is_some() {
            AUTO_HIT_TTL.as_secs()
        } else {
            AUTO_MISS_TTL.as_secs()
        };
        now.saturating_sub(self.fetched_at) <= ttl
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct AutoArtCache {
    game_id: Option<u64>,
    matched_at: u64,
    cover: Option<CachedSlot>,
    square: Option<CachedSlot>,
    wide: Option<CachedSlot>,
    background: Option<CachedSlot>,
    logo: Option<CachedSlot>,
    icon: Option<CachedSlot>,
}

impl AutoArtCache {
    fn id_is_fresh(&self, now: u64) -> bool {
        if self.matched_at == 0 {
            return false;
        }
        let ttl = if self.game_id.is_some() {
            AUTO_HIT_TTL.as_secs()
        } else {
            AUTO_MISS_TTL.as_secs()
        };
        now.saturating_sub(self.matched_at) <= ttl
    }
}

struct SlotCtx<'a> {
    base: &'a str,
    key: &'a ApiKey,
    now: u64,
    dirty: bool,
}

async fn resolve_slot(
    ctx: &mut SlotCtx<'_>,
    route: &str,
    kind: &str,
    slot_cache: &mut Option<CachedSlot>,
    target: &mut Option<String>,
) -> bool {
    if target.is_some() {
        return false;
    }
    if let Some(cached) = slot_cache.as_ref()
        && cached.is_fresh(ctx.now)
    {
        if let Some(url) = cached
            .url
            .as_deref()
            .and_then(|u| util::validated_https_url(u, &["steamgriddb.com"]))
        {
            *target = Some(url);
            return true;
        }
        return false;
    }
    if let Ok(imgs) = get_at::<Vec<SgdbImage>>(ctx.base, ctx.key, route, kind).await {
        let picked = pick_https_url(imgs);
        *slot_cache = Some(CachedSlot {
            url: picked.clone(),
            fetched_at: ctx.now,
        });
        ctx.dirty = true;
        if let Some(url) = picked {
            *target = Some(url);
            return true;
        }
    }
    false
}

/// Fill only the empty artwork slots in `info` from the user's personal
/// SteamGridDB API key. Matches by Steam App ID first, else strict folded exact
/// title (+ year slack); caches both game ID and per-slot hits/misses; never
/// overwrites existing art.
pub async fn resolve_missing_art(
    endpoints: &Endpoints,
    dir: &Path,
    key: &ApiKey,
    lookup: &AutoLookup,
    needed: NeededArt,
    info: &mut ExtraInfo,
) -> Result<bool> {
    if !needed.any() {
        return Ok(false);
    }
    irori_core::net::ensure_online()?;

    let now = irori_core::util::unix_now();
    let path = auto_cache_file(dir, lookup);
    let mut cache = util::cache_read_entry::<AutoArtCache>(&path)
        .await
        .map(|(c, _)| c)
        .unwrap_or_default();
    let mut dirty = false;

    if !cache.id_is_fresh(now) {
        let found = if let Some(app_id) = lookup.steam_app_id {
            game_by_steam_id_at(&endpoints.base, key, app_id)
                .await?
                .map(|g| g.id)
        } else {
            None
        };
        let found = match found {
            Some(id) => Some(id),
            None => {
                let wanted = title_match::fold_words(&lookup.title);
                if wanted.is_empty() {
                    None
                } else {
                    let hits: Vec<SgdbGame> = get_at(
                        &endpoints.base,
                        key,
                        &format!(
                            "/search/autocomplete/{}",
                            util::encode_component(lookup.title.trim())
                        ),
                        "search",
                    )
                    .await?;
                    hits.into_iter()
                        .find(|g| {
                            title_match::fold_words(&g.name) == wanted
                                && match (lookup.release_year, g.release_year()) {
                                    (Some(a), Some(b)) => a.abs_diff(b) <= title_match::YEAR_SLACK,
                                    _ => true,
                                }
                        })
                        .map(|g| g.id)
                }
            }
        };
        cache = AutoArtCache {
            game_id: found,
            matched_at: now,
            ..Default::default()
        };
        dirty = true;
    }

    let Some(game_id) = cache.game_id else {
        if dirty && let Err(e) = util::cache_write(&path, &cache).await {
            tracing::debug!("saving SteamGridDB auto-match cache: {e:#}");
        }
        return Ok(false);
    };

    let mut ctx = SlotCtx {
        base: &endpoints.base,
        key,
        now,
        dirty,
    };
    let mut filled = false;
    let static_only = ImageFilter {
        types: vec!["static".into()],
        ..Default::default()
    };
    if needed.cover {
        let filter = ImageFilter {
            dimensions: vec!["600x900".into(), "342x482".into()],
            types: vec!["static".into()],
            ..Default::default()
        };
        filled |= resolve_slot(
            &mut ctx,
            &format!("/grids/game/{game_id}{}", filter.query()),
            "grids",
            &mut cache.cover,
            &mut info.art_cover,
        )
        .await;
    }
    if needed.square {
        let filter = ImageFilter {
            dimensions: vec!["512x512".into(), "1024x1024".into()],
            types: vec!["static".into()],
            ..Default::default()
        };
        filled |= resolve_slot(
            &mut ctx,
            &format!("/grids/game/{game_id}{}", filter.query()),
            "grids",
            &mut cache.square,
            &mut info.art_square,
        )
        .await;
    }
    if needed.wide {
        let filter = ImageFilter {
            dimensions: vec!["920x430".into(), "460x215".into()],
            types: vec!["static".into()],
            ..Default::default()
        };
        filled |= resolve_slot(
            &mut ctx,
            &format!("/grids/game/{game_id}{}", filter.query()),
            "grids",
            &mut cache.wide,
            &mut info.art_wide,
        )
        .await;
    }
    if needed.background {
        filled |= resolve_slot(
            &mut ctx,
            &format!("/heroes/game/{game_id}{}", static_only.query()),
            "heroes",
            &mut cache.background,
            &mut info.art_background,
        )
        .await;
    }
    if needed.logo {
        filled |= resolve_slot(
            &mut ctx,
            &format!("/logos/game/{game_id}{}", static_only.query()),
            "logos",
            &mut cache.logo,
            &mut info.art_logo,
        )
        .await;
    }
    if needed.icon {
        filled |= resolve_slot(
            &mut ctx,
            &format!("/icons/game/{game_id}{}", static_only.query()),
            "icons",
            &mut cache.icon,
            &mut info.art_icon,
        )
        .await;
    }
    if ctx.dirty
        && let Err(e) = util::cache_write(&path, &cache).await
    {
        tracing::debug!("saving SteamGridDB auto-match cache: {e:#}");
    }
    Ok(filled)
}

/// Search games by name (autocomplete).
pub async fn search_games(key: &ApiKey, query: &str) -> Result<Vec<SgdbGame>> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    get(
        key,
        &format!("/search/autocomplete/{}", util::encode_component(query)),
        "search",
    )
    .await
}

/// Grid (capsule) images of a game.
pub async fn grids(key: &ApiKey, game_id: u64, filter: &ImageFilter) -> Result<Vec<SgdbImage>> {
    get(
        key,
        &format!("/grids/game/{game_id}{}", filter.query()),
        "grids",
    )
    .await
}

/// Hero (banner) images of a game.
pub async fn heroes(key: &ApiKey, game_id: u64, filter: &ImageFilter) -> Result<Vec<SgdbImage>> {
    get(
        key,
        &format!("/heroes/game/{game_id}{}", filter.query()),
        "heroes",
    )
    .await
}

/// Logo images of a game.
pub async fn logos(key: &ApiKey, game_id: u64, filter: &ImageFilter) -> Result<Vec<SgdbImage>> {
    get(
        key,
        &format!("/logos/game/{game_id}{}", filter.query()),
        "logos",
    )
    .await
}

/// Icon images of a game.
pub async fn icons(key: &ApiKey, game_id: u64, filter: &ImageFilter) -> Result<Vec<SgdbImage>> {
    get(
        key,
        &format!("/icons/game/{game_id}{}", filter.query()),
        "icons",
    )
    .await
}

#[cfg(test)]
mod tests;
