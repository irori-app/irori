//! Direct `thumbnails.libretro.com` prober with PNG `IHDR` dimension reading,
//! `Named_Logos`, `Named_Snaps`, and `Named_Titles` discovery, disk caching,
//! and GitHub tree fuzzy fallback when direct probes miss.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Result;
use irori_core::ExtraInfo;
use irori_core_io::json_store;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::time::Instant as TokioInstant;

use super::{Endpoints as GithubEndpoints, search_with_endpoints};
use crate::util;

pub const DEFAULT_THUMBNAILS_BASE: &str = "https://thumbnails.libretro.com";
pub const SOURCE_NAME: &str = "Libretro";

/// Maximum boxart URL probes per ROM before falling back to the GitHub tree index.
pub const MAX_PROBES: usize = 8;
const PROBE_TIMEOUT: Duration = Duration::from_secs(12);
const PROBE_PACE: Duration = Duration::from_millis(100);
const HIT_TTL_SECS: u64 = 30 * 24 * 3600;
const MISS_TTL_SECS: u64 = 7 * 24 * 3600;
const MISSING_MEM_TTL: Duration = Duration::from_secs(3600);
const MISSING_MEM_CAP: usize = 10_000;
const MAX_PROBE_BYTES: usize = 4096;

/// Endpoints for direct probing and GitHub fuzzy fallback (overridable in tests).
#[derive(Debug, Clone)]
pub struct ProbeEndpoints {
    pub thumbnails_base: String,
    pub github: GithubEndpoints,
    pub pace: Duration,
}

impl Default for ProbeEndpoints {
    fn default() -> Self {
        Self {
            thumbnails_base: DEFAULT_THUMBNAILS_BASE.to_owned(),
            github: GithubEndpoints::default(),
            pace: PROBE_PACE,
        }
    }
}

/// Cached direct-probe or fuzzy-fallback artwork and screenshots for one ROM.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbedMedia {
    pub stem: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boxart_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boxart_size: Option<(u32, u32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    pub fetched_at: u64,
}

impl ProbedMedia {
    pub fn has_any(&self) -> bool {
        self.boxart_url.is_some() || self.logo_url.is_some() || !self.screenshots.is_empty()
    }
}

static PACE_NEXT: Lazy<tokio::sync::Mutex<Option<TokioInstant>>> =
    Lazy::new(|| tokio::sync::Mutex::new(None));
static MISSING_URLS: Lazy<Mutex<HashMap<String, Instant>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Disk cache folder for Libretro direct-probed ROM media.
pub fn cache_dir() -> PathBuf {
    util::cache_dir("libretro-media")
}

fn cache_key_file(dir: &Path, libretro_system: &str, rom_stem: &str) -> PathBuf {
    let hash = format!("{libretro_system}\0{rom_stem}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    dir.join(format!("{hash:016x}.json"))
}

fn is_fresh(media: &ProbedMedia, now: u64) -> bool {
    let ttl = if media.has_any() {
        HIT_TTL_SECS
    } else {
        MISS_TTL_SECS
    };
    media.fetched_at > 0 && now.saturating_sub(media.fetched_at) < ttl
}

/// Read cached Libretro media from disk without touching the network.
pub fn cached_media(dir: &Path, libretro_system: &str, rom_stem: &str) -> Option<ProbedMedia> {
    let path = cache_key_file(dir, libretro_system, rom_stem);
    json_store::read::<ProbedMedia>(&path).ok().flatten()
}

/// Sanitize a file stem according to libretro-thumbnails naming rules.
pub fn sanitize_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| match c {
            '&' | '*' | '/' | ':' | '`' | '<' | '>' | '?' | '\\' | '|' | '"' => '_',
            other => other,
        })
        .collect()
}

/// Strip bracketed dump flags (`[!]`, `[b1]`) and revision tags (`(Rev A)`).
fn strip_revision_tags(stem: &str) -> String {
    let mut out = String::with_capacity(stem.len());
    let mut chars = stem.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            for inner in chars.by_ref() {
                if inner == ']' {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    let trimmed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut kept_parts = Vec::new();
    let mut rest = trimmed.as_str();
    while let Some(open) = rest.find('(') {
        let Some(rel_close) = rest.get(open + 1..).and_then(|s| s.find(')')) else {
            break;
        };
        let close = open + 1 + rel_close;
        if let Some(before) = rest.get(..open) {
            kept_parts.push(before);
        }
        let inner = rest.get(open + 1..close).unwrap_or("");
        let lower = inner.to_ascii_lowercase();
        let is_rev = lower.starts_with("rev")
            || lower.starts_with("v1")
            || lower.starts_with("v2")
            || lower.starts_with("proto")
            || lower.starts_with("beta");
        if !is_rev && let Some(tag) = rest.get(open..=close) {
            kept_parts.push(tag);
        }
        rest = rest.get(close + 1..).unwrap_or("");
    }
    kept_parts.push(rest);
    kept_parts
        .concat()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn move_leading_article(title: &str) -> Option<String> {
    let trimmed = title.trim();
    for prefix in ["The ", "A ", "An "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let art = prefix.trim();
            if !rest.trim().is_empty() {
                return Some(format!("{}, {art}", rest.trim()));
            }
        }
    }
    None
}

/// Build ordered, deduplicated Libretro candidate stems (capped at [`MAX_PROBES`]).
pub fn candidate_stems(rom_stem: &str, title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |raw: String| {
        let cleaned = sanitize_name(&raw);
        if !cleaned.is_empty() && !out.contains(&cleaned) && out.len() < MAX_PROBES {
            out.push(cleaned);
        }
    };

    push(rom_stem.to_owned());
    let no_rev = strip_revision_tags(rom_stem);
    if !no_rev.is_empty() {
        push(no_rev);
    }

    let clean_title = title.trim();
    if !clean_title.is_empty() {
        let article_moved = move_leading_article(clean_title);
        for region in ["USA", "World", "Europe", "Japan", "USA, Europe"] {
            push(format!("{clean_title} ({region})"));
            if let Some(ref moved) = article_moved {
                push(format!("{moved} ({region})"));
            }
        }
        push(clean_title.to_owned());
    }
    out
}

fn asset_url(base: &str, system: &str, folder: &str, stem: &str) -> Option<String> {
    let mut url = url::Url::parse(base).ok()?;
    url.path_segments_mut()
        .ok()?
        .push(system)
        .push(folder)
        .push(&format!("{stem}.png"));
    Some(url.to_string())
}

/// Parse PNG dimensions directly from its first 24 bytes (or fall back to `image_size`).
pub fn png_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if head.len() >= 24 && head.get(..8) == Some(&SIG) && head.get(12..16) == Some(b"IHDR") {
        let w = u32::from_be_bytes([head[16], head[17], head[18], head[19]]);
        let h = u32::from_be_bytes([head[20], head[21], head[22], head[23]]);
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    crate::image_size::from_header(head)
}

fn known_missing(url: &str) -> bool {
    MISSING_URLS
        .lock()
        .get(url)
        .is_some_and(|at| at.elapsed() < MISSING_MEM_TTL)
}

fn remember_missing(url: &str) {
    let mut map = MISSING_URLS.lock();
    if map.len() >= MISSING_MEM_CAP {
        map.clear();
    }
    map.insert(url.to_owned(), Instant::now());
}

/// Remove the cached probed media for one ROM and clear any in-memory 404 flags
/// for its candidate thumbnail URLs.
pub async fn forget(dir: &Path, libretro_system: &str, rom_stem: &str, title: &str) {
    let path = cache_key_file(dir, libretro_system, rom_stem);
    if let Err(e) = tokio::fs::remove_file(&path).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("forgetting Libretro probe cache {}: {e}", path.display());
    }
    let endpoints = ProbeEndpoints::default();
    let mut map = MISSING_URLS.lock();
    for cand in candidate_stems(rom_stem, title) {
        for folder in [
            "Named_Boxarts",
            "Named_Logos",
            "Named_Snaps",
            "Named_Titles",
        ] {
            if let Some(url) = asset_url(&endpoints.thumbnails_base, libretro_system, folder, &cand)
            {
                map.remove(&url);
            }
        }
    }
}

async fn pace_probe(pace: Duration) {
    if pace.is_zero() {
        return;
    }
    let mut next = PACE_NEXT.lock().await;
    let now = TokioInstant::now();
    let start = next.map_or(now, |n| n.max(now));
    tokio::time::sleep_until(start).await;
    *next = Some(start + pace);
}

enum ProbeResult {
    Hit(Option<(u32, u32)>),
    Missing,
    Unreachable,
}

async fn probe_url(url: &str, pace: Duration) -> ProbeResult {
    if known_missing(url) {
        return ProbeResult::Missing;
    }
    pace_probe(pace).await;
    let resp = irori_core_io::http::client()
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-31")
        .timeout(PROBE_TIMEOUT)
        .send()
        .await;
    let mut resp = match resp {
        Ok(r) => r,
        Err(_) => return ProbeResult::Unreachable,
    };
    let status = resp.status().as_u16();
    if status == 404 || status == 403 || status == 410 {
        remember_missing(url);
        return ProbeResult::Missing;
    }
    if status != 200 && status != 206 {
        return ProbeResult::Unreachable;
    }
    let mut head = Vec::with_capacity(64);
    while head.len() < 32 {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let take = chunk.len().min(MAX_PROBE_BYTES.saturating_sub(head.len()));
                if let Some(slice) = chunk.get(..take) {
                    head.extend_from_slice(slice);
                }
                if head.len() >= 32 {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    ProbeResult::Hit(png_dimensions(&head))
}

/// Probe `thumbnails.libretro.com` for boxart, PNG dimensions, logo, snaps, and
/// title screens, falling back to the GitHub tree fuzzy index only when direct
/// probing finds no boxart. Caches both hits and misses on disk.
pub async fn resolve_media(
    dir: &Path,
    endpoints: &ProbeEndpoints,
    libretro_system: &str,
    rom_stem: &str,
    title: &str,
) -> Result<ProbedMedia> {
    if libretro_system.trim().is_empty() {
        return Ok(ProbedMedia::default());
    }
    let now = irori_core::util::unix_now();
    let cache_dir_owned = dir.to_path_buf();
    let sys_owned = libretro_system.to_owned();
    let stem_owned = rom_stem.to_owned();
    let cached = irori_core::task::spawn_blocking(move || {
        cached_media(&cache_dir_owned, &sys_owned, &stem_owned)
    })
    .await
    .ok()
    .flatten();
    if let Some(cached) = cached
        && is_fresh(&cached, now)
    {
        return Ok(cached);
    }

    irori_core_io::net::ensure_online()?;

    let mut media = ProbedMedia {
        fetched_at: now,
        ..Default::default()
    };
    let mut unreachable = false;

    for cand in candidate_stems(rom_stem, title) {
        let Some(box_url) = asset_url(
            &endpoints.thumbnails_base,
            libretro_system,
            "Named_Boxarts",
            &cand,
        ) else {
            continue;
        };
        match probe_url(&box_url, endpoints.pace).await {
            ProbeResult::Hit(size) => {
                media.stem = cand.clone();
                media.boxart_url = Some(box_url);
                media.boxart_size = size;
                if let Some(logo) = asset_url(
                    &endpoints.thumbnails_base,
                    libretro_system,
                    "Named_Logos",
                    &cand,
                ) && matches!(probe_url(&logo, endpoints.pace).await, ProbeResult::Hit(_))
                {
                    media.logo_url = Some(logo);
                }
                for folder in ["Named_Snaps", "Named_Titles"] {
                    if let Some(shot) =
                        asset_url(&endpoints.thumbnails_base, libretro_system, folder, &cand)
                        && matches!(probe_url(&shot, endpoints.pace).await, ProbeResult::Hit(_))
                    {
                        media.screenshots.push(shot);
                    }
                }
                break;
            }
            ProbeResult::Missing => {}
            ProbeResult::Unreachable => {
                unreachable = true;
                break;
            }
        }
    }

    // Fallback to the cached GitHub tree fuzzy matcher only on a direct probe miss.
    if !media.has_any() && !unreachable && !title.trim().is_empty() {
        let gh_cache = dir.join("github-tree");
        if let Ok(hits) =
            search_with_endpoints(&endpoints.github, &gh_cache, libretro_system, title, 1).await
            && let Some(hit) = hits.into_iter().next()
        {
            media.stem = hit.stem;
            media.boxart_url = hit.boxart_url;
            media.logo_url = hit.logo_url;
            if let Some(banner) = hit.banner_url {
                media.screenshots.push(banner);
            }
        }
    }

    if !unreachable {
        let path = cache_key_file(dir, libretro_system, rom_stem);
        let to_save = media.clone();
        match irori_core::task::spawn_blocking(move || json_store::write(&path, &to_save)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::debug!("saving Libretro probe cache: {e:#}"),
            Err(e) => tracing::debug!("saving Libretro probe cache task stopped: {e:#}"),
        }
    }

    Ok(media)
}

/// Fill missing artwork and screenshots on `info` from probed Libretro media.
pub fn fill_extra(info: &mut ExtraInfo, media: &ProbedMedia) -> bool {
    let mut filled = false;
    if info.screenshots.is_empty() && !media.screenshots.is_empty() {
        info.screenshots = media.screenshots.clone();
        filled = true;
    }
    if info.art_logo.is_none()
        && let Some(logo) = &media.logo_url
    {
        info.art_logo = Some(logo.clone());
        filled = true;
    }
    if info.art_cover.is_none()
        && let Some(boxart) = &media.boxart_url
    {
        info.art_cover = Some(boxart.clone());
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

    fn fake_png_header(w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    #[test]
    fn candidate_stems_include_clean_and_article_moved_forms() {
        let cands = candidate_stems("The Legend of Zelda (Rev A) [!]", "The Legend of Zelda");
        assert!(cands.len() <= MAX_PROBES);
        assert_eq!(cands[0], "The Legend of Zelda (Rev A) [!]");
        assert_eq!(cands[1], "The Legend of Zelda");
        assert!(cands.iter().any(|c| c == "Legend of Zelda, The (USA)"));
    }

    #[test]
    fn png_dimensions_decodes_ihdr() {
        let head = fake_png_header(640, 460);
        assert_eq!(png_dimensions(&head), Some((640, 460)));
    }

    #[tokio::test]
    async fn direct_probe_finds_boxart_size_logo_and_screenshots_and_caches() {
        let png = fake_png_header(640, 460);
        let server = TestServer::start(move |req| {
            if req
                .path
                .contains("/Named_Boxarts/Super%20Metroid%20(USA).png")
                || req
                    .path
                    .contains("/Named_Logos/Super%20Metroid%20(USA).png")
                || req
                    .path
                    .contains("/Named_Snaps/Super%20Metroid%20(USA).png")
                || req
                    .path
                    .contains("/Named_Titles/Super%20Metroid%20(USA).png")
            {
                Resp {
                    status: 206,
                    body: png.clone(),
                    ..Default::default()
                }
            } else {
                Resp::status(404)
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let endpoints = ProbeEndpoints {
            thumbnails_base: server.url(""),
            github: GithubEndpoints {
                api_base: server.url("/gh-api"),
                raw_base: server.url("/gh-raw"),
            },
            pace: Duration::ZERO,
        };

        let found = resolve_media(
            dir.path(),
            &endpoints,
            "Nintendo - Super Nintendo Entertainment System",
            "Super Metroid (USA)",
            "Super Metroid",
        )
        .await
        .unwrap();

        assert_eq!(found.boxart_size, Some((640, 460)));
        assert!(
            found
                .boxart_url
                .as_deref()
                .unwrap()
                .contains("Named_Boxarts")
        );
        assert!(found.logo_url.as_deref().unwrap().contains("Named_Logos"));
        assert_eq!(found.screenshots.len(), 2);

        let hits_before = server.requests().len();
        let cached = resolve_media(
            dir.path(),
            &endpoints,
            "Nintendo - Super Nintendo Entertainment System",
            "Super Metroid (USA)",
            "Super Metroid",
        )
        .await
        .unwrap();
        assert_eq!(cached, found);
        assert_eq!(
            server.requests().len(),
            hits_before,
            "second call uses disk cache"
        );
    }

    #[tokio::test]
    async fn direct_probe_miss_falls_back_to_github_tree_fuzzy_index() {
        let tree_json = serde_json::json!({
            "truncated": false,
            "tree": [
                {"path": "Named_Boxarts/Chrono Trigger (USA).png", "type": "blob"},
                {"path": "Named_Snaps/Chrono Trigger (USA).png", "type": "blob"},
                {"path": "Named_Logos/Chrono Trigger (USA).png", "type": "blob"}
            ]
        })
        .to_string();
        let server = TestServer::start(move |req| {
            if req.path.contains("/git/trees/") {
                Resp {
                    status: 200,
                    body: tree_json.as_bytes().to_vec(),
                    ..Default::default()
                }
            } else {
                Resp::status(404)
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let endpoints = ProbeEndpoints {
            thumbnails_base: server.url("/thumbs"),
            github: GithubEndpoints {
                api_base: server.url("/gh-api"),
                raw_base: server.url("/gh-raw"),
            },
            pace: Duration::ZERO,
        };

        let found = resolve_media(
            dir.path(),
            &endpoints,
            "Nintendo - Super Nintendo Entertainment System",
            "ct_hack_english",
            "Chrono Trigger",
        )
        .await
        .unwrap();

        assert!(
            found
                .boxart_url
                .as_deref()
                .unwrap()
                .contains("Chrono%20Trigger")
        );
        assert!(found.logo_url.is_some());
        assert_eq!(found.screenshots.len(), 1);
    }
}
