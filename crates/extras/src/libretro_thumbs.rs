//! Keyless console and retro artwork lookup backed by the official
//! `libretro-thumbnails` GitHub repositories (`Named_Boxarts`, `Named_Snaps`,
//! `Named_Titles`, and `Named_Logos`).
//!
//! Each system's repository tree is fetched at most once per week (with
//! `If-None-Match` ETag revalidation and stale-cache fallback on errors),
//! stored compactly under `<cache>/libretro-thumbnails/<repo>.json`, and kept
//! in a bounded in-memory map so repeated searches require zero network or
//! disk I/O. Image URLs point directly at `raw.githubusercontent.com` using
//! exact paths from the fetched tree.

pub mod probe;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::util;

const DEFAULT_API_BASE: &str = "https://api.github.com";
const DEFAULT_RAW_BASE: &str = "https://raw.githubusercontent.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_TREE_BYTES: usize = 16 * 1024 * 1024;
const REFRESH_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_MEM_SYSTEMS: usize = 16;

const FLAG_BOXART: u8 = 1 << 0;
const FLAG_SNAP: u8 = 1 << 1;
const FLAG_TITLE: u8 = 1 << 2;
const FLAG_LOGO: u8 = 1 << 3;

/// Base URLs for the GitHub tree API and raw image host (overridden in offline tests).
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub api_base: String,
    pub raw_base: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api_base: DEFAULT_API_BASE.to_owned(),
            raw_base: DEFAULT_RAW_BASE.to_owned(),
        }
    }
}

/// One game file entry present in a system's `libretro-thumbnails` repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThumbEntry {
    pub stem: String,
    pub flags: u8,
}

impl ThumbEntry {
    pub fn has_boxart(&self) -> bool {
        self.flags & FLAG_BOXART != 0
    }

    pub fn has_snap(&self) -> bool {
        self.flags & FLAG_SNAP != 0
    }

    pub fn has_title(&self) -> bool {
        self.flags & FLAG_TITLE != 0
    }

    pub fn has_logo(&self) -> bool {
        self.flags & FLAG_LOGO != 0
    }

    fn asset_url(&self, raw_base: &str, repo: &str, folder: &str) -> Option<String> {
        let mut url = url::Url::parse(raw_base).ok()?;
        url.path_segments_mut()
            .ok()?
            .push("libretro-thumbnails")
            .push(repo)
            .push("master")
            .push(folder)
            .push(&format!("{}.png", self.stem));
        Some(url.to_string())
    }
}

/// Cached per-system index of available `libretro-thumbnails` artwork.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemThumbIndex {
    pub repo: String,
    pub etag: Option<String>,
    pub fetched_at: u64,
    pub entries: Vec<ThumbEntry>,
}

/// One ranked search result with resolved artwork URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbMatch {
    pub stem: String,
    pub display_title: String,
    pub region: Option<String>,
    pub boxart_url: Option<String>,
    pub banner_url: Option<String>,
    pub logo_url: Option<String>,
}

#[derive(Deserialize)]
struct GitTreeResponse {
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    tree: Vec<GitTreeItem>,
}

#[derive(Deserialize)]
struct GitTreeItem {
    path: String,
    #[serde(rename = "type", default)]
    kind: String,
}

/// Bounded in-memory cache of loaded system indexes, keyed by repo name.
static MEM_CACHE: Lazy<RwLock<HashMap<String, Arc<SystemThumbIndex>>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// Convert a catalog `system.libretro` display name (e.g. `"Nintendo - Game Boy"`)
/// into the `libretro-thumbnails` GitHub repository name (`"Nintendo_-_Game_Boy"`).
pub fn repo_name(libretro_system: &str) -> Option<String> {
    let trimmed = libretro_system.trim();
    if trimmed.is_empty() {
        return None;
    }
    let repo = trimmed.replace(' ', "_");
    let safe = repo != "."
        && repo != ".."
        && repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    safe.then_some(repo)
}

fn cache_path(cache_dir: &Path, repo: &str) -> PathBuf {
    cache_dir.join(format!("{repo}.json"))
}

fn is_fresh(index: &SystemThumbIndex, now: u64) -> bool {
    index.fetched_at > 0 && now.saturating_sub(index.fetched_at) < REFRESH_AFTER.as_secs()
}

fn mem_get(repo: &str) -> Option<Arc<SystemThumbIndex>> {
    MEM_CACHE.read().get(repo).cloned()
}

fn mem_put(index: Arc<SystemThumbIndex>) {
    let mut cache = MEM_CACHE.write();
    if cache.len() >= MAX_MEM_SYSTEMS
        && !cache.contains_key(&index.repo)
        && let Some(oldest_key) = cache
            .iter()
            .min_by_key(|(_, v)| v.fetched_at)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest_key);
    }
    cache.insert(index.repo.clone(), index);
}

fn parse_tree_entries(items: Vec<GitTreeItem>, default_flag: Option<u8>) -> Vec<ThumbEntry> {
    let mut by_stem: BTreeMap<String, u8> = BTreeMap::new();
    for item in items {
        if !item.kind.is_empty() && item.kind != "blob" {
            continue;
        }
        let Some(without_ext) = item
            .path
            .strip_suffix(".png")
            .or_else(|| item.path.strip_suffix(".PNG"))
        else {
            continue;
        };
        let (flag, stem) = if let Some(rest) = without_ext.strip_prefix("Named_Boxarts/") {
            (FLAG_BOXART, rest)
        } else if let Some(rest) = without_ext.strip_prefix("Named_Snaps/") {
            (FLAG_SNAP, rest)
        } else if let Some(rest) = without_ext.strip_prefix("Named_Titles/") {
            (FLAG_TITLE, rest)
        } else if let Some(rest) = without_ext.strip_prefix("Named_Logos/") {
            (FLAG_LOGO, rest)
        } else if let Some(flag) = default_flag
            && !without_ext.contains('/')
        {
            (flag, without_ext)
        } else {
            continue;
        };
        if stem.is_empty() || stem.contains('/') {
            continue;
        }
        *by_stem.entry(stem.to_owned()).or_insert(0) |= flag;
    }
    by_stem
        .into_iter()
        .map(|(stem, flags)| ThumbEntry { stem, flags })
        .collect()
}

async fn read_bounded(mut resp: reqwest::Response) -> Result<Vec<u8>> {
    if resp
        .content_length()
        .is_some_and(|n| n > MAX_TREE_BYTES as u64)
    {
        bail!("Libretro index exceeds {MAX_TREE_BYTES} bytes");
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| anyhow!("reading Libretro index: {}", e.without_url()))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_TREE_BYTES {
            bail!("Libretro index exceeds {MAX_TREE_BYTES} bytes");
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

enum FetchResult {
    NotModified,
    NotFound,
    Updated {
        etag: Option<String>,
        entries: Vec<ThumbEntry>,
    },
}

async fn fetch_tree(api_base: &str, repo: &str, etag: Option<&str>) -> Result<FetchResult> {
    let base = api_base.trim_end_matches('/');
    let url = format!("{base}/repos/libretro-thumbnails/{repo}/git/trees/master?recursive=1");
    let mut req = irori_core_io::http::client()
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "Irori")
        .timeout(REQUEST_TIMEOUT);
    if let Some(tag) = etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, tag);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| anyhow!("Could not reach Libretro Thumbnails: {}", e.without_url()))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(FetchResult::NotModified);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(FetchResult::NotFound);
    }
    if !status.is_success() {
        bail!("Libretro Thumbnails request failed (HTTP {status})");
    }
    let next_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = read_bounded(resp).await?;
    let parsed: GitTreeResponse =
        serde_json::from_slice(&body).context("Libretro Thumbnails returned unexpected JSON")?;
    if !parsed.truncated {
        return Ok(FetchResult::Updated {
            etag: next_etag,
            entries: parse_tree_entries(parsed.tree, None),
        });
    }
    // Very large repositories can hit GitHub's recursive tree truncation cap;
    // fall back to fetching `Named_Boxarts` directly so covers still resolve.
    let box_url = format!("{base}/repos/libretro-thumbnails/{repo}/git/trees/master:Named_Boxarts");
    let box_resp = irori_core_io::http::client()
        .get(&box_url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "Irori")
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow!("Could not reach Libretro boxarts: {}", e.without_url()))?;
    if !box_resp.status().is_success() {
        return Ok(FetchResult::Updated {
            etag: next_etag,
            entries: parse_tree_entries(parsed.tree, None),
        });
    }
    let box_body = read_bounded(box_resp).await?;
    let box_parsed: GitTreeResponse =
        serde_json::from_slice(&box_body).context("Libretro boxarts returned unexpected JSON")?;
    let mut entries = parse_tree_entries(parsed.tree, None);
    let mut merged: BTreeMap<String, u8> = entries.drain(..).map(|e| (e.stem, e.flags)).collect();
    for e in parse_tree_entries(box_parsed.tree, Some(FLAG_BOXART)) {
        *merged.entry(e.stem).or_insert(0) |= e.flags;
    }
    Ok(FetchResult::Updated {
        etag: next_etag,
        entries: merged
            .into_iter()
            .map(|(stem, flags)| ThumbEntry { stem, flags })
            .collect(),
    })
}

async fn load_or_fetch_index(
    endpoints: &Endpoints,
    cache_dir: &Path,
    repo: &str,
    use_mem_cache: bool,
) -> Result<Arc<SystemThumbIndex>> {
    let now = irori_core::util::unix_now();
    if use_mem_cache
        && let Some(cached) = mem_get(repo)
        && is_fresh(&cached, now)
    {
        return Ok(cached);
    }

    let disk_path = cache_path(cache_dir, repo);
    let disk: Option<SystemThumbIndex> = match tokio::fs::read(&disk_path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(_) => None,
    };
    if let Some(cached) = disk.as_ref()
        && is_fresh(cached, now)
    {
        let arc = Arc::new(cached.clone());
        if use_mem_cache {
            mem_put(arc.clone());
        }
        return Ok(arc);
    }

    let etag = disk.as_ref().and_then(|d| d.etag.as_deref());
    match fetch_tree(&endpoints.api_base, repo, etag).await {
        Ok(FetchResult::NotModified) => {
            let mut next = disk.unwrap_or_else(|| SystemThumbIndex {
                repo: repo.to_owned(),
                ..Default::default()
            });
            next.fetched_at = now;
            if let Ok(bytes) = serde_json::to_vec(&next)
                && let Err(e) = util::write_atomic(&disk_path, &bytes).await
            {
                tracing::warn!("saving refreshed Libretro cache for {repo}: {e:#}");
            }
            let arc = Arc::new(next);
            if use_mem_cache {
                mem_put(arc.clone());
            }
            Ok(arc)
        }
        Ok(FetchResult::NotFound) => {
            let empty = SystemThumbIndex {
                repo: repo.to_owned(),
                etag: None,
                fetched_at: now,
                entries: Vec::new(),
            };
            if let Ok(bytes) = serde_json::to_vec(&empty)
                && let Err(e) = util::write_atomic(&disk_path, &bytes).await
            {
                tracing::warn!("saving empty Libretro cache for {repo}: {e:#}");
            }
            let arc = Arc::new(empty);
            if use_mem_cache {
                mem_put(arc.clone());
            }
            Ok(arc)
        }
        Ok(FetchResult::Updated { etag, entries }) => {
            let next = SystemThumbIndex {
                repo: repo.to_owned(),
                etag,
                fetched_at: now,
                entries,
            };
            if let Ok(bytes) = serde_json::to_vec(&next)
                && let Err(e) = util::write_atomic(&disk_path, &bytes).await
            {
                tracing::warn!("saving Libretro cache for {repo}: {e:#}");
            }
            let arc = Arc::new(next);
            if use_mem_cache {
                mem_put(arc.clone());
            }
            Ok(arc)
        }
        Err(e) => {
            if let Some(stale) = disk {
                tracing::warn!("using stale Libretro cache for {repo}: {e:#}");
                let arc = Arc::new(stale);
                if use_mem_cache {
                    mem_put(arc.clone());
                }
                return Ok(arc);
            }
            Err(e)
        }
    }
}

/// Search `libretro-thumbnails` for `query` within `libretro_system` (for example
/// `"Nintendo - Game Boy"`), returning up to `limit` ranked matches.
pub async fn search(libretro_system: &str, query: &str, limit: usize) -> Result<Vec<ThumbMatch>> {
    if query.trim().is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let Some(repo) = repo_name(libretro_system) else {
        return Ok(Vec::new());
    };
    let cache_dir = util::cache_dir("libretro-thumbnails");
    let now = irori_core::util::unix_now();
    let needs_net = mem_get(&repo).is_none_or(|c| !is_fresh(&c, now));
    if needs_net {
        let disk_path = cache_path(&cache_dir, &repo);
        let fresh_on_disk = tokio::fs::read(&disk_path)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice::<SystemThumbIndex>(&b).ok())
            .is_some_and(|idx| is_fresh(&idx, now));
        if !fresh_on_disk {
            irori_core_io::net::ensure_online()?;
        }
    }
    let endpoints = Endpoints::default();
    let index = load_or_fetch_index(&endpoints, &cache_dir, &repo, true).await?;
    Ok(index.search(query, &endpoints.raw_base, limit))
}

/// [`search`] against custom endpoints and cache directory (for offline tests).
pub async fn search_with_endpoints(
    endpoints: &Endpoints,
    cache_dir: &Path,
    libretro_system: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<ThumbMatch>> {
    if query.trim().is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let Some(repo) = repo_name(libretro_system) else {
        return Ok(Vec::new());
    };
    let index = load_or_fetch_index(endpoints, cache_dir, &repo, false).await?;
    Ok(index.search(query, &endpoints.raw_base, limit))
}

fn fold_roman(word: &str) -> Option<&'static str> {
    match word {
        "ii" => Some("2"),
        "iii" => Some("3"),
        "iv" => Some("4"),
        "vi" => Some("6"),
        "vii" => Some("7"),
        "viii" => Some("8"),
        "ix" => Some("9"),
        "xi" => Some("11"),
        "xii" => Some("12"),
        "xiii" => Some("13"),
        _ => None,
    }
}

fn fold_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            let w = std::mem::take(word);
            let mapped = fold_roman(&w).map(str::to_owned).unwrap_or(w);
            words.push(mapped);
        }
    };
    for c in text.chars() {
        if c == '&' {
            flush(&mut word, &mut words);
            words.push("and".to_owned());
            continue;
        }
        if matches!(c, '\'' | '’' | '`') {
            continue;
        }
        irori_core::text::fold_char(c, |f| {
            if f.is_alphanumeric() {
                word.push(f);
            } else {
                flush(&mut word, &mut words);
            }
        });
    }
    flush(&mut word, &mut words);
    if words.len() > 1 && words.first().is_some_and(|w| w == "the") {
        words.remove(0);
    }
    words
}

/// Extract clean title, region tag, and whether the stem is an unofficial or
/// pre-release dump (Beta/Proto/Demo/Unl/Hack) from a No-Intro/Redump stem.
fn parse_stem(stem: &str) -> (String, Option<String>, bool) {
    let mut base = String::with_capacity(stem.len());
    let mut region: Option<String> = None;
    let mut prerelease = false;
    let mut chars = stem.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '(' | '[') {
            let close = if c == '(' { ')' } else { ']' };
            let mut inner = String::new();
            for ch in chars.by_ref() {
                if ch == close {
                    break;
                }
                inner.push(ch);
            }
            let tag = inner.trim();
            if is_prerelease_tag(tag) {
                prerelease = true;
            } else if region.is_none() && is_region_tag(tag) {
                region = Some(tag.to_owned());
            }
        } else {
            base.push(c);
        }
    }
    let clean = tidy_title(&base);
    (clean, region, prerelease)
}

fn is_region_tag(tag: &str) -> bool {
    const REGIONS: &[&str] = &[
        "world",
        "usa",
        "europe",
        "japan",
        "asia",
        "australia",
        "brazil",
        "canada",
        "china",
        "france",
        "germany",
        "hong kong",
        "italy",
        "korea",
        "netherlands",
        "russia",
        "spain",
        "sweden",
        "taiwan",
        "uk",
        "scandinavia",
        "latin america",
    ];
    tag.split(',')
        .map(str::trim)
        .any(|part| REGIONS.iter().any(|r| part.eq_ignore_ascii_case(r)))
}

fn is_prerelease_tag(tag: &str) -> bool {
    let lower = tag.to_ascii_lowercase();
    [
        "beta",
        "proto",
        "demo",
        "sample",
        "unl",
        "pirate",
        "hack",
        "aftermarket",
        "kiosk",
        "promo",
    ]
    .iter()
    .any(|kw| {
        lower == *kw || lower.starts_with(&format!("{kw} ")) || lower.ends_with(&format!(" {kw}"))
    })
}

fn region_rank(region: Option<&str>) -> u8 {
    let Some(r) = region else {
        return 3;
    };
    let lower = r.to_ascii_lowercase();
    if lower.contains("usa") || lower.contains("world") {
        0
    } else if lower.contains("europe") || lower.contains("uk") {
        1
    } else if lower.contains("japan") {
        2
    } else {
        3
    }
}

fn tidy_title(raw: &str) -> String {
    let title = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let (head, tail) = match title.split_once(" - ") {
        Some((h, t)) => (h.to_owned(), Some(t.to_owned())),
        None => (title, None),
    };
    let head = ["The", "A", "An"]
        .iter()
        .find_map(|article| {
            head.strip_suffix(&format!(", {article}"))
                .map(|rest| format!("{article} {rest}"))
        })
        .unwrap_or(head);
    match tail {
        Some(t) => format!("{head} - {t}"),
        None => head,
    }
}

fn word_matches(candidate: &str, query: &str, allow_prefix: bool) -> bool {
    candidate == query || (allow_prefix && candidate.starts_with(query))
}

fn match_tier(title_words: &[String], query_words: &[String], q_concat: &str) -> Option<u8> {
    if title_words.is_empty() || query_words.is_empty() {
        return None;
    }
    let t_concat = title_words.concat();
    if t_concat == q_concat {
        return Some(0);
    }
    if t_concat.starts_with(q_concat) {
        return Some(1);
    }
    if t_concat.contains(q_concat) {
        return Some(2);
    }
    let last_ix = query_words.len().saturating_sub(1);
    // In-order word match (e.g. "zelda link past" -> "The Legend of Zelda - A Link to the Past").
    let mut cursor = 0usize;
    let mut all_in_order = true;
    for (qi, qw) in query_words.iter().enumerate() {
        let allow_prefix = qi == last_ix && qw.len() >= 2;
        if let Some(rel) = title_words.get(cursor..).and_then(|slice| {
            slice
                .iter()
                .position(|tw| word_matches(tw, qw, allow_prefix))
        }) {
            cursor += rel + 1;
        } else {
            all_in_order = false;
            break;
        }
    }
    if all_in_order {
        return Some(3);
    }
    // Unordered word match.
    let all_present = query_words.iter().enumerate().all(|(qi, qw)| {
        let allow_prefix = qi == last_ix && qw.len() >= 2;
        title_words
            .iter()
            .any(|tw| word_matches(tw, qw, allow_prefix))
    });
    all_present.then_some(4)
}

impl SystemThumbIndex {
    /// Fuzzy-search entries in this system index, returning deduplicated ranked matches.
    pub fn search(&self, query: &str, raw_base: &str, limit: usize) -> Vec<ThumbMatch> {
        let query_words = fold_words(query);
        if query_words.is_empty() || limit == 0 {
            return Vec::new();
        }
        let q_concat = query_words.concat();
        type MatchRank = (u8, u8, u8, u8, usize, u8);
        type MatchKey = (String, Option<String>);
        // Best candidate per `(folded_title, region)` so revisions don't flood results.
        let mut best_by_key: HashMap<MatchKey, (MatchRank, ThumbMatch)> = HashMap::new();

        for entry in &self.entries {
            if !entry.has_boxart() && !entry.has_snap() && !entry.has_title() {
                continue;
            }
            let (display_title, region, prerelease) = parse_stem(&entry.stem);
            let title_words = fold_words(&display_title);
            let Some(tier) = match_tier(&title_words, &query_words, &q_concat) else {
                continue;
            };
            let asset_bonus =
                u8::from(!entry.has_snap() && !entry.has_title()) + u8::from(!entry.has_logo());
            let rank = (
                tier,
                u8::from(!entry.has_boxart()),
                u8::from(prerelease),
                region_rank(region.as_deref()),
                display_title.len(),
                asset_bonus,
            );
            let key = (title_words.concat(), region.clone());
            let should_replace = best_by_key
                .get(&key)
                .is_none_or(|(existing_rank, _)| rank < *existing_rank);
            if !should_replace {
                continue;
            }
            let boxart_url = entry
                .has_boxart()
                .then(|| entry.asset_url(raw_base, &self.repo, "Named_Boxarts"))
                .flatten();
            let banner_url = if entry.has_snap() {
                entry.asset_url(raw_base, &self.repo, "Named_Snaps")
            } else if entry.has_title() {
                entry.asset_url(raw_base, &self.repo, "Named_Titles")
            } else {
                None
            };
            let logo_url = entry
                .has_logo()
                .then(|| entry.asset_url(raw_base, &self.repo, "Named_Logos"))
                .flatten();
            best_by_key.insert(
                key,
                (
                    rank,
                    ThumbMatch {
                        stem: entry.stem.clone(),
                        display_title,
                        region,
                        boxart_url,
                        banner_url,
                        logo_url,
                    },
                ),
            );
        }

        let mut ranked: Vec<_> = best_by_key.into_values().collect();
        irori_core::util::sort_by(&mut ranked, |a, b| {
            a.0.cmp(&b.0).then_with(|| a.1.stem.cmp(&b.1.stem))
        });
        ranked.truncate(limit);
        ranked.into_iter().map(|(_, m)| m).collect()
    }
}

#[cfg(test)]
mod tests;
