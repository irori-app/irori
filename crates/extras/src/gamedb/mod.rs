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
        if self
            .cooldown_until
            .lock()
            .is_some_and(|until| until > Instant::now())
        {
            bail!("GameDB is in cooldown");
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
        if status == 429 || status >= 500 {
            let wait = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|secs| Duration::from_secs(secs.clamp(30, 3600)))
                .unwrap_or(COOLDOWN_DEFAULT);
            *self.cooldown_until.lock() = Some(Instant::now() + wait);
            bail!("GameDB unavailable (HTTP {status})");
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

    async fn raw_game(&self, dir: &Path, id: u64) -> Result<Option<RawGame>> {
        let path = dir.join("games").join(format!("{id}.json"));
        if let Some(cached) = fresh_json::<RawGame>(&path, GAME_TTL)
            .await
            .filter(|g| g.id == id)
        {
            return Ok(Some(cached));
        }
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

    /// Fetch a single GameDB game by its exact IGDB/GameDB ID.
    pub async fn game(&self, dir: &Path, id: u64) -> Result<Option<GameDbGame>> {
        Ok(self.raw_game(dir, id).await?.map(GameDbGame::from))
    }

    /// Search GameDB title buckets for `query` and fetch top matching PC games.
    pub async fn search(&self, dir: &Path, query: &str) -> Result<Vec<GameDbGame>> {
        let wanted = normalize_title(query);
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut ranked: Vec<(u8, u64)> = Vec::new();
        for bkey in title_buckets(query) {
            let bucket = self.bucket(dir, &bkey).await?;
            for (&id, hit) in bucket.iter() {
                if id == 0 {
                    continue;
                }
                let score = rank_hit(&wanted, &hit.name);
                if score > 0 {
                    ranked.push((score, id));
                }
            }
        }
        irori_core::util::sort_by(&mut ranked, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        ranked.dedup_by_key(|(_, id)| *id);
        ranked.truncate(MAX_SEARCH);

        let mut out = Vec::new();
        for (_, id) in ranked {
            if let Ok(Some(raw)) = self.raw_game(dir, id).await
                && raw.is_pc()
            {
                out.push(GameDbGame::from(raw));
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

    if let Some(own) = lookup.own_store_id {
        match lookup_store_index(client, dir, own).await {
            Ok(Indexed::Ids(ids)) => {
                for id in ids.into_iter().take(MAX_CANDIDATES) {
                    if let Ok(Some(raw)) = client.raw_game(dir, id).await {
                        candidate_rows.push(raw);
                    }
                }
            }
            Ok(Indexed::Absent) => {
                store_absent = true;
            }
            Ok(Indexed::Unknown) | Err(_) => {}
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
            if let Ok(Some(raw)) = client.raw_game(dir, id).await {
                candidate_rows.push(raw);
            }
        }
    }

    let chosen = pick_best_raw(lookup, &candidate_rows);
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

    let eligible: Vec<&RawGame> = rows
        .iter()
        .filter(not_conflicting)
        .filter(|r| r.is_pc())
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
mod tests {
    use irori_depot::test_server::{Resp, TestServer};

    use super::*;
    use crate::igdb::ImageSize;

    #[tokio::test]
    async fn resolves_by_steam_store_index_shard_and_validates_igdb_urls() {
        let shard = store_index::shard_of("620");
        let shard_path = format!("/store-index/v1/steam/{shard}.json");
        let server = TestServer::start(move |req| match req.path.as_str() {
            "/store-index/v1/manifest.json" => Resp::json(serde_json::json!({
                "schema_version": 1,
                "shards_per_store": 256,
                "shard_algorithm": "uid-sha256-first-byte-hex",
                "partial": false
            })),
            p if p == shard_path => Resp::json(serde_json::json!({ "620": [72] })),
            "/games/72.json" => Resp::json(serde_json::json!({
                "id": 72,
                "name": "Portal 2",
                "summary": "A cooperative puzzle game.",
                "first_release_date": 1303171200,
                "aggregated_rating": 95.0,
                "platforms": [6, 3],
                "genres": [{"name": "Puzzle"}],
                "themes": [{"name": "Comedy"}, {"name": "Science fiction"}],
                "collection": {"name": "Portal"},
                "game_modes": [{"name": "Single player"}, {"name": "Co-operative"}],
                "involved_companies": [{"company": {"name": "Valve"}, "developer": true, "publisher": true}],
                "cover": {"url": "//images.igdb.com/igdb/image/upload/t_thumb/co1rs4.jpg"},
                "artworks": [{"url": "https://evil.example/payload.jpg"}, {"image_id": "ar99"}],
                "screenshots": [{"url": "https://images.igdb.com/igdb/image/upload/t_thumb/sc1.jpg"}],
                "external_games": [{"external_game_source": 1, "uid": "620"}]
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            base: server.url(""),
            pace: Duration::ZERO,
        });
        let lookup = Lookup {
            runner: Runner::Steam,
            app_name: "620".into(),
            title: "Portal 2".into(),
            release_year: Some(2011),
            own_store_id: Some(OwnStoreId::Steam(620)),
            chosen: None,
        };

        let game = game_for(&client, dir.path(), &lookup)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(game.id, 72);
        assert_eq!(game.series.as_deref(), Some("Portal"));
        assert_eq!(game.themes, ["Comedy", "Science fiction"]);
        assert_eq!(game.developers, ["Valve"]);
        assert_eq!(game.publishers, ["Valve"]);
        assert_eq!(
            game.cover_url(ImageSize::HD).as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_720p/co1rs4.jpg")
        );
        // Arbitrary non-IGDB URL must be rejected; only validated `ar99` survives.
        assert_eq!(game.artworks, ["ar99"]);

        let mut extra = irori_core::ExtraInfo::default();
        assert!(fill_extra(&mut extra, &game));
        assert_eq!(extra.series.as_deref(), Some("Portal"));
        assert_eq!(extra.themes, ["Comedy", "Science fiction"]);
        assert_eq!(extra.details_from.as_deref(), Some("GameDB"));
    }

    #[tokio::test]
    async fn resolves_by_title_bucket_with_roman_numeral_and_rejects_wrong_year() {
        let server = TestServer::start(|req| match req.path.as_str() {
            "/buckets/th.json" => Resp::json(serde_json::json!({
                "1942": {"name": "The Witcher III: Wild Hunt"}
            })),
            "/games/1942.json" => Resp::json(serde_json::json!({
                "id": 1942,
                "name": "The Witcher III: Wild Hunt",
                "first_release_date": 1431993600,
                "platforms": [6]
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            base: server.url(""),
            pace: Duration::ZERO,
        });

        let matched = game_for(
            &client,
            dir.path(),
            &Lookup {
                runner: Runner::Sideload,
                app_name: "w3".into(),
                title: "The Witcher 3: Wild Hunt - GOTY Edition".into(),
                release_year: Some(2015),
                own_store_id: None,
                chosen: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(matched.map(|g| g.id), Some(1942));

        let mismatched_year = game_for(
            &client,
            dir.path(),
            &Lookup {
                runner: Runner::Sideload,
                app_name: "w3-old".into(),
                title: "The Witcher 3: Wild Hunt".into(),
                release_year: Some(1999),
                own_store_id: None,
                chosen: None,
            },
        )
        .await
        .unwrap();
        assert!(mismatched_year.is_none());
    }

    #[tokio::test]
    async fn enters_cooldown_after_429() {
        let server = TestServer::start(|_| Resp::status(429));
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            base: server.url(""),
            pace: Duration::ZERO,
        });
        let err1 = client.game(dir.path(), 1).await.unwrap_err();
        assert!(format!("{err1:#}").contains("429"));
        let hits = server.requests().len();
        let err2 = client.game(dir.path(), 2).await.unwrap_err();
        assert!(format!("{err2:#}").contains("cooldown"));
        assert_eq!(server.requests().len(), hits);
    }

    #[tokio::test]
    async fn pinned_none_and_forget_clear_cached_game_json() {
        let server = TestServer::start(|req| match req.path.as_str() {
            "/games/72.json" => Resp::json(serde_json::json!({
                "id": 72,
                "name": "Portal 2",
                "summary": "Fresh summary",
                "platforms": [6]
            })),
            _ => Resp::status(404),
        });
        let dir = tempfile::tempdir().unwrap();
        let client = Client::with_endpoints(Endpoints {
            base: server.url(""),
            pace: Duration::ZERO,
        });
        let none_lookup = Lookup {
            runner: Runner::Sideload,
            app_name: "p2".into(),
            title: "Portal 2".into(),
            release_year: None,
            own_store_id: None,
            chosen: Some(GAMEDB_NONE.into()),
        };
        assert!(
            game_for(&client, dir.path(), &none_lookup)
                .await
                .unwrap()
                .is_none()
        );
        assert!(server.requests().is_empty());

        let pinned = Lookup {
            chosen: Some("72".into()),
            ..none_lookup
        };
        assert_eq!(
            game_for(&client, dir.path(), &pinned)
                .await
                .unwrap()
                .unwrap()
                .id,
            72
        );
        let hits = server.requests().len();
        // Second call hits disk cache (0 HTTP).
        assert_eq!(
            game_for(&client, dir.path(), &pinned)
                .await
                .unwrap()
                .unwrap()
                .id,
            72
        );
        assert_eq!(server.requests().len(), hits);

        // forget removes games/72.json so the next call re-fetches.
        forget(dir.path(), &pinned).await;
        assert_eq!(
            game_for(&client, dir.path(), &pinned)
                .await
                .unwrap()
                .unwrap()
                .id,
            72
        );
        assert!(server.requests().len() > hits);
    }
}
