//! LizardByte GameDB (`app.lizardbyte.dev/GameDB`): keyless static IGDB-derived
//! PC game catalogue with SHA-256 sharded Steam/GOG store indexes, 2-character
//! title buckets with bounded in-memory LRU caching, strict IGDB CDN URL
//! reconstruction, pacing, and 429/5xx cooldown handling.

mod bucket_cache;
mod model;
mod store_index;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::{Runner, json_store};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::time::Instant as TokioInstant;

pub use model::{GameDbGame, OwnStoreId, SOURCE_NAME, fill_extra};

use crate::{title_match, util};
use bucket_cache::{Bucket, BucketCache};
use model::RawGame;
use store_index::{Indexed, lookup_store_index};

pub const DEFAULT_BASE: &str = "https://app.lizardbyte.dev/GameDB";
pub const GAMEDB_NONE: &str = "none";

const REQUEST_GAP: Duration = Duration::from_millis(500);
const TIMEOUT: Duration = Duration::from_secs(20);
const COOLDOWN_DEFAULT: Duration = Duration::from_secs(60);
const GAME_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const MISS_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_BUCKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_GAME_BYTES: usize = 1024 * 1024;
const MAX_CANDIDATES: usize = 8;
const MAX_SEARCH: usize = 12;

/// Lightweight index hit from a cached 2-character GameDB title bucket before
/// `/games/{id}.json` is hydrated on demand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameDbIndexHit {
    pub id: u64,
    pub name: String,
    pub exact: bool,
}

/// Result entry returned by [`Client::search_hybrid`]: either a full hydrated
/// [`GameDbGame`] (from disk cache or bounded network fetch) or a lightweight
/// index stub whose `/games/{id}.json` is loaded only if the user clicks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameDbSearchItem {
    Full(Box<GameDbGame>),
    Stub(GameDbIndexHit),
}

impl GameDbSearchItem {
    pub fn id(&self) -> u64 {
        match self {
            Self::Full(g) => g.id,
            Self::Stub(h) => h.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Full(g) => &g.name,
            Self::Stub(h) => &h.name,
        }
    }

    pub fn into_full(self) -> Option<GameDbGame> {
        match self {
            Self::Full(g) => Some(*g),
            Self::Stub(_) => None,
        }
    }
}

/// Overridable GameDB endpoints for offline tests.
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

/// Which PC library game to resolve in LizardByte GameDB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub runner: Runner,
    pub app_name: String,
    pub title: String,
    pub release_year: Option<u32>,
    pub own_store_id: Option<OwnStoreId>,
    /// Pinned GameDB/IGDB ID (`iroriGameDbId`), or [`GAMEDB_NONE`].
    pub chosen: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("GameDB is in cooldown")]
pub struct Cooldown(pub Duration);

/// Shared paced client with bounded bucket LRU cache and 429/5xx cooldown.
pub struct Client {
    endpoints: Endpoints,
    pace: tokio::sync::Mutex<Option<TokioInstant>>,
    cooldown_until: Mutex<Option<Instant>>,
    buckets: Mutex<BucketCache>,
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
            cooldown_until: Mutex::new(None),
            buckets: Mutex::new(BucketCache::default()),
        }
    }

    async fn wait_pace(&self) {
        if self.endpoints.pace.is_zero() {
            return;
        }
        let mut next = self.pace.lock().await;
        let now = TokioInstant::now();
        let start = next.map_or(now, |n| n.max(now));
        tokio::time::sleep_until(start).await;
        *next = Some(start + self.endpoints.pace);
    }

    pub(super) async fn get_json<T: DeserializeOwned>(
        &self,
        route: &str,
        max_bytes: usize,
    ) -> Result<Option<T>> {
        if let Some(wait) = self
            .cooldown_until
            .lock()
            .and_then(|until| until.checked_duration_since(Instant::now()))
        {
            return Err(Cooldown(wait).into());
        }
        irori_core::net::ensure_online()?;
        self.wait_pace().await;

        let url = format!("{}{route}", self.endpoints.base.trim_end_matches('/'));
        let resp = irori_core::http::client()
            .get(&url)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("Could not reach GameDB")?;

        let status = resp.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if matches!(status, 401 | 403 | 429) || status >= 500 {
            let wait = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|secs| Duration::from_secs(secs.clamp(30, 3600)))
                .unwrap_or(COOLDOWN_DEFAULT);
            *self.cooldown_until.lock() = Some(Instant::now() + wait);
            return Err(anyhow::Error::new(Cooldown(wait))
                .context(format!("GameDB unavailable (HTTP {status})")));
        }
        if !(200..300).contains(&status) {
            bail!("GameDB returned HTTP {status}");
        }
        let bytes = util::read_bounded_bytes(resp, max_bytes, "GameDB").await?;
        let parsed = serde_json::from_slice(&bytes).context("GameDB returned unexpected JSON")?;
        Ok(Some(parsed))
    }

    async fn bucket(&self, dir: &Path, key: &str) -> Result<Arc<Bucket>> {
        if key != "@"
            && (!(1..=2).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            bail!("Invalid GameDB bucket key");
        }
        let path = dir.join("buckets").join(format!("{key}.json"));
        let stat_path = path.clone();
        let stamp =
            irori_core::task::spawn_blocking(move || bucket_cache::DiskStamp::read(&stat_path))
                .await
                .ok()
                .flatten();
        if let Some(cached) = self.buckets.lock().get_mem(&path, stamp) {
            return Ok(cached);
        }
        if stamp.is_some() {
            let read_path = path.clone();
            if let Ok(Some((disk_stamp, rows))) =
                irori_core::task::spawn_blocking(move || bucket_cache::read_disk(&read_path)).await
                && let Some(rem) = disk_stamp.remaining()
            {
                let expires = Instant::now() + rem;
                return Ok(self.buckets.lock().put_with_stamp(
                    path,
                    Some(disk_stamp),
                    expires,
                    rows,
                ));
            }
        }
        let rows: Bucket = self
            .get_json(&format!("/buckets/{key}.json"), MAX_BUCKET_BYTES)
            .await?
            .unwrap_or_default();
        save_json(&path, &rows).await;
        let stat_after = path.clone();
        let new_stamp =
            irori_core::task::spawn_blocking(move || bucket_cache::DiskStamp::read(&stat_after))
                .await
                .ok()
                .flatten();
        Ok(self.buckets.lock().put_with_stamp(
            path,
            new_stamp,
            Instant::now() + bucket_cache::BUCKET_TTL,
            rows,
        ))
    }

    async fn cached_raw_game(&self, dir: &Path, id: u64) -> Option<RawGame> {
        let path = dir.join("games").join(format!("{id}.json"));
        fresh_json::<RawGame>(&path, GAME_TTL)
            .await
            .filter(|g| g.id == id && !g.name.trim().is_empty())
    }

    async fn raw_game(&self, dir: &Path, id: u64) -> Result<Option<RawGame>> {
        if let Some(cached) = self.cached_raw_game(dir, id).await {
            return Ok(Some(cached));
        }
        let path = dir.join("games").join(format!("{id}.json"));
        let Some(raw) = self
            .get_json::<RawGame>(&format!("/games/{id}.json"), MAX_GAME_BYTES)
            .await?
        else {
            return Ok(None);
        };
        if raw.id != id || raw.name.trim().is_empty() {
            return Ok(None);
        }
        save_json(&path, &raw).await;
        Ok(Some(raw))
    }

    /// Warm the 2-character GameDB title bucket(s) for `query` in RAM and disk
    /// so subsequent searches match in under 1 ms.
    pub async fn prefetch_bucket(&self, dir: &Path, query: &str) -> Result<()> {
        if query.trim().len() < 2 {
            return Ok(());
        }
        for bkey in title_buckets(query) {
            self.bucket(dir, &bkey).await?;
        }
        Ok(())
    }

    /// Fetch a single GameDB game by its exact IGDB/GameDB ID.
    pub async fn game(&self, dir: &Path, id: u64) -> Result<Option<GameDbGame>> {
        Ok(self.raw_game(dir, id).await?.map(GameDbGame::from))
    }

    /// Search GameDB title buckets for `query` and fetch top matching PC games.
    pub async fn search(&self, dir: &Path, query: &str) -> Result<Vec<GameDbGame>> {
        self.search_with_scope(dir, query, true, MAX_SEARCH).await
    }

    /// Search GameDB title buckets for `query`, optionally including console
    /// games (`pc_only = false`) and capping uncached record fetches at `limit`.
    pub async fn search_with_scope(
        &self,
        dir: &Path,
        query: &str,
        pc_only: bool,
        limit: usize,
    ) -> Result<Vec<GameDbGame>> {
        let items = self
            .search_hybrid(dir, query, pc_only, limit, limit, false)
            .await?;
        Ok(items
            .into_iter()
            .filter_map(GameDbSearchItem::into_full)
            .collect())
    }

    /// Fast hybrid bucket search: returns disk-cached hits immediately (0 ms),
    /// hydrates at most `hydrate_uncached` uncached records over the network,
    /// and returns remaining ranked hits as lightweight [`GameDbSearchItem::Stub`]
    /// entries whose `/games/{id}.json` is loaded on demand if picked.
    ///
    /// When `stop_after_exact` is true (used by `Add game` auto-match), stops
    /// fetching additional uncached records as soon as an exact hydrated match
    /// is found.
    pub async fn search_hybrid(
        &self,
        dir: &Path,
        query: &str,
        pc_only: bool,
        hydrate_uncached: usize,
        total_limit: usize,
        stop_after_exact: bool,
    ) -> Result<Vec<GameDbSearchItem>> {
        let wanted = normalize_title(query);
        if wanted.is_empty() || total_limit == 0 {
            return Ok(Vec::new());
        }
        let mut ranked: Vec<(u8, u64, String)> = Vec::new();
        for bkey in title_buckets(query) {
            let bucket = self.bucket(dir, &bkey).await?;
            for (&id, hit) in bucket.iter() {
                if id == 0 {
                    continue;
                }
                let score = rank_hit(&wanted, &hit.name);
                if score > 0 {
                    ranked.push((score, id, hit.name.clone()));
                }
            }
        }
        irori_core::util::sort_by(&mut ranked, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        ranked.dedup_by_key(|(_, id, _)| *id);
        let cap = total_limit.min(MAX_SEARCH);
        ranked.truncate(cap);

        let mut out = Vec::new();
        let mut net_fetches = 0usize;
        let mut has_exact_full = false;
        for (score, id, name) in ranked {
            if let Some(raw) = self.cached_raw_game(dir, id).await {
                if !pc_only || raw.is_pc() {
                    if score >= 95 {
                        has_exact_full = true;
                    }
                    out.push(GameDbSearchItem::Full(Box::new(GameDbGame::from(raw))));
                }
                continue;
            }
            if !(stop_after_exact && has_exact_full) && net_fetches < hydrate_uncached {
                net_fetches += 1;
                if let Ok(Some(raw)) = self.raw_game(dir, id).await
                    && (!pc_only || raw.is_pc())
                {
                    if score >= 95 {
                        has_exact_full = true;
                    }
                    out.push(GameDbSearchItem::Full(Box::new(GameDbGame::from(raw))));
                }
            } else if !stop_after_exact {
                out.push(GameDbSearchItem::Stub(GameDbIndexHit {
                    id,
                    name,
                    exact: score >= 95,
                }));
            }
        }
        Ok(out)
    }
}

/// Disk cache folder for LizardByte GameDB.
pub fn cache_dir() -> PathBuf {
    util::cache_dir("gamedb").join("v1")
}

pub(super) async fn fresh_json<T: DeserializeOwned + Send + 'static>(
    path: &Path,
    ttl: Duration,
) -> Option<T> {
    let path = path.to_path_buf();
    irori_core::task::spawn_blocking(move || {
        let age = path.metadata().ok()?.modified().ok()?.elapsed().ok()?;
        if age >= ttl {
            return None;
        }
        json_store::read(&path).ok().flatten()
    })
    .await
    .ok()
    .flatten()
}

pub(super) async fn save_json<T: Serialize>(path: &Path, val: &T) {
    let Ok(bytes) = serde_json::to_vec(val) else {
        return;
    };
    if let Err(e) = util::write_atomic(path, &bytes).await {
        tracing::warn!("saving GameDB cache {}: {e:#}", path.display());
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct MatchRecord {
    title: String,
    year: Option<u32>,
    id: Option<u64>,
}

fn match_file(dir: &Path, lookup: &Lookup) -> PathBuf {
    let name = if let Some(ref c) = lookup.chosen {
        format!(
            "{}-{}-id{}",
            lookup.runner.id(),
            irori_core::paths::sanitize(&lookup.app_name),
            irori_core::paths::sanitize(c)
        )
    } else if let Some(own) = lookup.own_store_id {
        own.cache_key()
    } else {
        format!(
            "{}-{}",
            lookup.runner.id(),
            irori_core::paths::sanitize(&lookup.app_name)
        )
    };
    dir.join("matches").join(format!("{name}.json"))
}

/// Forget the cached GameDB match and cached game record for `lookup`.
pub async fn forget(dir: &Path, lookup: &Lookup) {
    let mut game_ids: Vec<u64> = Vec::new();
    if let Some(chosen) = lookup.chosen.as_deref()
        && let Ok(id) = chosen.trim().parse::<u64>()
        && id > 0
    {
        game_ids.push(id);
    }
    let path = match_file(dir, lookup);
    if let Some(rec) = fresh_json::<MatchRecord>(&path, GAME_TTL).await
        && let Some(id) = rec.id
        && id > 0
        && !game_ids.contains(&id)
    {
        game_ids.push(id);
    }
    if let Err(e) = tokio::fs::remove_file(&path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("forgetting GameDB match {}: {e}", path.display());
    }
    for id in game_ids {
        let gpath = dir.join("games").join(format!("{id}.json"));
        if let Err(e) = tokio::fs::remove_file(&gpath).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("forgetting GameDB game {}: {e}", gpath.display());
        }
    }
}

/// Resolve a rating from an existing validated match without network I/O.
pub async fn cached_rating(dir: &Path, lookup: &Lookup) -> Option<u8> {
    let id = if let Some(chosen) = &lookup.chosen {
        chosen.parse::<u64>().ok().filter(|id| *id > 0)?
    } else {
        let hit = fresh_json::<MatchRecord>(&match_file(dir, lookup), GAME_TTL).await?;
        if hit.title != normalize_title(&lookup.title) || hit.year != lookup.release_year {
            return None;
        }
        hit.id?
    };
    let raw =
        fresh_json::<RawGame>(&dir.join("games").join(format!("{id}.json")), GAME_TTL).await?;
    if raw.id != id || raw.name.trim().is_empty() {
        return None;
    }
    GameDbGame::from(raw).critic_rating
}

/// Resolve a PC game in GameDB (pinned ID -> native Steam/GOG store
/// index -> title buckets), caching both positive hits and misses on disk.
pub async fn game_for(client: &Client, dir: &Path, lookup: &Lookup) -> Result<Option<GameDbGame>> {
    if lookup.chosen.as_deref() == Some(GAMEDB_NONE) {
        return Ok(None);
    }
    if let Some(chosen) = lookup.chosen.as_deref() {
        return match chosen.trim().parse::<u64>() {
            Ok(id) if id > 0 => client.game(dir, id).await,
            _ => Ok(None),
        };
    }

    let mpath = match_file(dir, lookup);
    let norm_title = normalize_title(&lookup.title);
    if let Some(rec) = fresh_json::<MatchRecord>(&mpath, GAME_TTL).await
        && rec.title == norm_title
        && rec.year == lookup.release_year
    {
        return match rec.id {
            Some(id) => client.game(dir, id).await,
            None => {
                if fresh_json::<MatchRecord>(&mpath, MISS_TTL).await.is_some() {
                    return Ok(None);
                }
                resolve_and_cache(client, dir, lookup, &mpath, norm_title).await
            }
        };
    }
    resolve_and_cache(client, dir, lookup, &mpath, norm_title).await
}

async fn resolve_and_cache(
    client: &Client,
    dir: &Path,
    lookup: &Lookup,
    mpath: &Path,
    norm_title: String,
) -> Result<Option<GameDbGame>> {
    let mut candidate_rows: Vec<RawGame> = Vec::new();
    let mut store_absent = false;
    let mut failed = None;

    if let Some(own) = lookup.own_store_id {
        match lookup_store_index(client, dir, own).await {
            Ok(Indexed::Ids(ids)) => {
                for id in ids.into_iter().take(MAX_CANDIDATES) {
                    match client.raw_game(dir, id).await {
                        Ok(Some(raw)) => candidate_rows.push(raw),
                        Ok(None) => {}
                        Err(e) => failed = Some(e),
                    }
                }
            }
            Ok(Indexed::Absent) => {
                store_absent = true;
            }
            Ok(Indexed::Unknown) => {}
            Err(e) => failed = Some(e),
        }
    }

    if candidate_rows.is_empty() && !store_absent && !norm_title.is_empty() {
        let mut ids: BTreeMap<u64, u8> = BTreeMap::new();
        for bkey in title_buckets(&lookup.title) {
            let bucket = client.bucket(dir, &bkey).await?;
            for (&id, hit) in bucket.iter() {
                if id == 0 {
                    continue;
                }
                let score = rank_hit(&norm_title, &hit.name);
                if score >= 80 {
                    ids.entry(id)
                        .and_modify(|s| *s = (*s).max(score))
                        .or_insert(score);
                }
            }
        }
        let mut ordered: Vec<(u8, u64)> = ids.into_iter().map(|(id, s)| (s, id)).collect();
        irori_core::util::sort_by(&mut ordered, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, id) in ordered.into_iter().take(MAX_CANDIDATES) {
            match client.raw_game(dir, id).await {
                Ok(Some(raw)) => candidate_rows.push(raw),
                Ok(None) => {}
                Err(e) => failed = Some(e),
            }
        }
    }

    let chosen = pick_best_raw(lookup, &candidate_rows);
    // An interrupted lookup is not a negative match valid for a week.
    if chosen.is_none()
        && let Some(e) = failed
    {
        return Err(e);
    }
    let rec = MatchRecord {
        title: norm_title,
        year: lookup.release_year,
        id: chosen.as_ref().map(|g| g.id),
    };
    save_json(mpath, &rec).await;
    Ok(chosen.map(GameDbGame::from))
}

fn pick_best_raw(lookup: &Lookup, rows: &[RawGame]) -> Option<RawGame> {
    if let Some(own) = lookup.own_store_id {
        let mut exact_ids = rows.iter().filter(|r| own.matches(r));
        if let Some(first) = exact_ids.next()
            && exact_ids.next().is_none()
        {
            return Some(first.clone());
        }
    }
    let not_conflicting = |r: &&RawGame| lookup.own_store_id.is_none_or(|own| !own.contradicts(r));
    let year_ok = |r: &&RawGame| match (lookup.release_year, r.year()) {
        (Some(a), Some(b)) => a.abs_diff(b) <= title_match::YEAR_SLACK,
        _ => true,
    };
    let wanted = normalize_title(&lookup.title);
    let wanted_num = normalize_romans(&wanted);

    let pc_only = lookup.runner != Runner::Emulation;
    let eligible: Vec<&RawGame> = rows
        .iter()
        .filter(not_conflicting)
        .filter(|r| !pc_only || r.is_pc())
        .filter(year_ok)
        .collect();

    let mut exact = eligible
        .iter()
        .filter(|r| normalize_title(&r.name) == wanted);
    if let Some(first) = exact.next()
        && exact.next().is_none()
    {
        return Some((*first).clone());
    }
    let mut by_numeral = eligible
        .iter()
        .filter(|r| normalize_romans(&normalize_title(&r.name)) == wanted_num);
    if let Some(first) = by_numeral.next()
        && by_numeral.next().is_none()
    {
        return Some((*first).clone());
    }
    eligible
        .into_iter()
        .find(|r| title_match::same_game(&lookup.title, lookup.release_year, &r.name, r.year()))
        .cloned()
}

fn normalize_title(title: &str) -> String {
    let words = title_match::fold_words(title);
    title_match::without_edition(&words).join(" ")
}

fn roman_to_arabic(word: &str) -> Option<&'static str> {
    Some(match word {
        "ii" => "2",
        "iii" => "3",
        "iv" => "4",
        "v" => "5",
        "vi" => "6",
        "vii" => "7",
        "viii" => "8",
        "ix" => "9",
        "x" => "10",
        "xi" => "11",
        "xii" => "12",
        "xiii" => "13",
        "xiv" => "14",
        "xv" => "15",
        "xvi" => "16",
        _ => return None,
    })
}

fn normalize_romans(s: &str) -> String {
    s.split_whitespace()
        .map(|w| roman_to_arabic(w).unwrap_or(w))
        .collect::<Vec<_>>()
        .join(" ")
}

fn bucket_key(title: &str) -> String {
    let chars: String = title
        .chars()
        .take(2)
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if !chars.is_empty() && chars.bytes().all(|b| b.is_ascii_alphanumeric()) {
        chars
    } else {
        "@".into()
    }
}

fn title_buckets(title: &str) -> BTreeSet<String> {
    let norm = normalize_title(title);
    let mut set = BTreeSet::from([bucket_key(title), bucket_key(&norm)]);
    let num = normalize_romans(&norm);
    set.insert(bucket_key(&num));
    set
}

fn rank_hit(wanted_norm: &str, candidate: &str) -> u8 {
    let got = normalize_title(candidate);
    if got.is_empty() {
        return 0;
    }
    if got == wanted_norm {
        return 100;
    }
    if normalize_romans(&got) == normalize_romans(wanted_norm) {
        return 95;
    }
    if got.starts_with(wanted_norm) || wanted_norm.starts_with(&got) {
        return 70;
    }
    if got.contains(wanted_norm) {
        return 50;
    }
    0
}

#[cfg(test)]
mod tests;
