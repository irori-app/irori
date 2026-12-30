//! GameBanana public API v11 client (`https://gamebanana.com/apiv11`):
//! zero API key required, direct file downloads, bounded HTTP responses.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Public GameBanana API v11 base URL (overridable in tests).
pub const API_BASE: &str = "https://gamebanana.com/apiv11";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Edition suffixes commonly appended by storefronts (Steam, Epic, GOG) that
/// GameBanana omits from its canonical game title.
const EDITION_SUFFIXES: &[&str] = &[
    "intergrade",
    "definitive edition",
    "enhanced edition",
    "enhanced",
    "game of the year edition",
    "game of the year",
    "goty edition",
    "goty",
    "complete edition",
    "director's cut",
    "directors cut",
    "remastered",
    "windows edition",
    "special edition",
    "anniversary edition",
    "deluxe edition",
    "ultimate edition",
    "royal edition",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameBananaGame {
    pub id: u64,
    pub name: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBananaFile {
    pub id: u64,
    pub file_name: String,
    pub download_url: String,
    pub size: u64,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBananaModSummary {
    pub id: u64,
    pub game_id: u64,
    pub name: String,
    pub author: String,
    pub version: Option<String>,
    pub summary: String,
    pub icon_url: Option<String>,
    pub page_url: String,
    pub downloads: u64,
    pub likes: u64,
    pub updated_at: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct GameBananaPage {
    pub mods: Vec<GameBananaModSummary>,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBananaRequirement {
    pub name: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GameBananaModDetail {
    pub id: u64,
    pub name: String,
    pub version: Option<String>,
    pub author: String,
    pub description: String,
    pub body_html: String,
    pub page_url: String,
    pub category: Option<String>,
    pub license: Option<String>,
    pub published_at: Option<String>,
    pub updated_at: Option<String>,
    pub gallery_urls: Vec<String>,
    pub requirements: Vec<GameBananaRequirement>,
    pub files: Vec<GameBananaFile>,
}

async fn get_json(url: &str) -> Result<Value> {
    let resp = irori_core_io::http::client()
        .get(url)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("GameBanana request failed: {}", e.without_url()))?
        .error_for_status()
        .map_err(|e| anyhow::anyhow!("GameBanana returned an error: {}", e.without_url()))?;
    let json: Value =
        crate::net::read_json_bounded(resp, crate::net::MAX_API_BYTES, "GameBanana").await?;
    if let Some(code) = json.get("_sErrorCode").and_then(Value::as_str) {
        let msg = json
            .get("_sErrorMessage")
            .and_then(Value::as_str)
            .unwrap_or(code);
        bail!("GameBanana API error ({code}): {msg}");
    }
    Ok(json)
}

/// Clean trademark symbols and produce canonical search candidates (full clean
/// title, plus edition-stripped title when an edition suffix is present).
pub(crate) fn title_candidates(title: &str) -> Vec<String> {
    let cleaned: String = title
        .chars()
        .filter(|&c| !matches!(c, '™' | '®' | '©'))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Vec::new();
    }
    let mut out = vec![cleaned.clone()];
    let lower = cleaned.to_ascii_lowercase();
    for suffix in EDITION_SUFFIXES {
        if let Some(rest) = lower.strip_suffix(suffix) {
            let trimmed = rest.trim_end_matches(|c: char| {
                c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—')
            });
            if trimmed.len() >= 3
                && let Some(prefix) = cleaned.get(..trimmed.len())
            {
                let candidate = prefix.trim().to_string();
                if !candidate.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&candidate))
                {
                    out.push(candidate);
                }
            }
        }
    }
    out
}

static GAME_CACHE: OnceLock<RwLock<HashMap<String, Option<GameBananaGame>>>> = OnceLock::new();

fn game_cache() -> &'static RwLock<HashMap<String, Option<GameBananaGame>>> {
    GAME_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Match a game title to its GameBanana game id, trying `/Util/Game/NameMatch`
/// first and falling back to `/Util/Search/Results` with cleaned title variants.
pub async fn search_game(base: &str, title: &str) -> Result<Option<GameBananaGame>> {
    let candidates = title_candidates(title);
    if candidates.is_empty() {
        return Ok(None);
    }
    let base = base.trim_end_matches('/');
    let live = base == API_BASE;
    let cache_key = fold(title);
    if live
        && let Ok(guard) = game_cache().read()
        && let Some(hit) = guard.get(&cache_key)
    {
        return Ok(hit.clone());
    }

    let mut resolved = None;
    for cand in &candidates {
        let mut url = url::Url::parse(&format!("{base}/Util/Game/NameMatch"))?;
        url.query_pairs_mut()
            .append_pair("_sName", cand)
            .append_pair("_nPerpage", "10")
            .append_pair("_nPage", "1");
        if let Ok(json) = get_json(url.as_str()).await
            && let Some(found) = parse_game_match(&json, cand)
        {
            resolved = Some(found);
            break;
        }
    }

    if resolved.is_none() {
        for cand in &candidates {
            let mut url = url::Url::parse(&format!("{base}/Util/Search/Results"))?;
            url.query_pairs_mut()
                .append_pair("_nPage", "1")
                .append_pair("_nPerpage", "10")
                .append_pair("_sModelName", "Game")
                .append_pair("_sSearchString", cand);
            if let Ok(json) = get_json(url.as_str()).await
                && let Some(found) = parse_game_match(&json, cand)
            {
                resolved = Some(found);
                break;
            }
        }
    }

    if live && let Ok(mut guard) = game_cache().write() {
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(cache_key, resolved.clone());
    }
    Ok(resolved)
}

/// List or search mods for a GameBanana `game_id`.
///
/// Uses `/Game/{id}/Subfeed` with valid `_sSort` values (`default`, `new`,
/// `updated`) for browsing, and `/Util/Search/Results` for keyword searches.
pub async fn list_mods(
    base: &str,
    game_id: u64,
    query: &str,
    sort: crate::provider::ModSort,
    page: u32,
) -> Result<GameBananaPage> {
    let base = base.trim_end_matches('/');
    let page = page.max(1);
    let trimmed = query.trim();

    if !trimmed.is_empty() {
        let mut url = url::Url::parse(&format!("{base}/Util/Search/Results"))?;
        url.query_pairs_mut()
            .append_pair("_nPage", &page.to_string())
            .append_pair("_nPerpage", "15")
            .append_pair("_sModelName", "Mod")
            .append_pair("_idGameRow", &game_id.to_string())
            .append_pair("_sSearchString", trimmed);
        let json = get_json(url.as_str()).await?;
        return Ok(parse_subfeed(&json, game_id));
    }

    let sort_param = match sort {
        crate::provider::ModSort::Updated => "updated",
        crate::provider::ModSort::Popular
        | crate::provider::ModSort::Downloads
        | crate::provider::ModSort::Endorsements => "default",
    };
    let mut url = url::Url::parse(&format!("{base}/Game/{game_id}/Subfeed"))?;
    url.query_pairs_mut()
        .append_pair("_nPage", &page.to_string())
        .append_pair("_sSort", sort_param)
        .append_pair("_csvModelInclusions", "Mod");
    let json = get_json(url.as_str()).await?;
    Ok(parse_subfeed(&json, game_id))
}

/// Fetch full mod details and direct downloadable files via `/Mod/{id}/ProfilePage`.
pub async fn mod_details(base: &str, mod_id: u64) -> Result<GameBananaModDetail> {
    let url = format!("{}/Mod/{mod_id}/ProfilePage", base.trim_end_matches('/'));
    let json = get_json(&url).await?;
    parse_mod_detail(&json, mod_id)
}

fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn trailing_number(s: &str) -> Option<&str> {
    let trimmed = s.trim_end();
    let prefix = trimmed.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = trimmed.strip_prefix(prefix).unwrap_or_default();
    (!digits.is_empty()).then_some(digits)
}

pub(crate) fn parse_game_match(json: &Value, target_title: &str) -> Option<GameBananaGame> {
    let records = json
        .get("_aRecords")
        .and_then(Value::as_array)
        .or_else(|| json.as_array())?;
    let target_folded = fold(target_title);
    if target_folded.is_empty() {
        return None;
    }
    let target_num = trailing_number(&target_folded);
    let mut best: Option<(u32, GameBananaGame)> = None;
    for rec in records {
        let Some(id) = rec.get("_idRow").and_then(Value::as_u64) else {
            continue;
        };
        let Some(name) = rec.get("_sName").and_then(Value::as_str) else {
            continue;
        };
        let icon_url = rec
            .get("_sIconUrl")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let folded = fold(name);
        if folded.is_empty() {
            continue;
        }
        // Never match a sequel to its predecessor or another sequel (e.g. "Dead Island 2" != "Dead Island").
        if target_num != trailing_number(&folded) {
            continue;
        }
        let score = if folded == target_folded {
            300
        } else if folded.starts_with(&target_folded) || target_folded.starts_with(&folded) {
            // Only allow prefix match when lengths are reasonably close (avoids "Doom" matching "Doom Eternal").
            let min_len = folded.len().min(target_folded.len());
            let max_len = folded.len().max(target_folded.len());
            if min_len * 100 / max_len >= 70 {
                200
            } else {
                continue;
            }
        } else {
            continue;
        };
        let game = GameBananaGame {
            id,
            name: name.to_string(),
            icon_url,
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, game));
        }
    }
    best.map(|(_, g)| g)
}

fn first_nonempty_str<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| {
        obj.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

fn first_positive_i64(obj: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_i64).filter(|&ts| ts > 0))
}

fn extract_preview_images(rec: &Value) -> Vec<String> {
    let Some(images) = rec
        .get("_aPreviewMedia")
        .and_then(|m| m.get("_aImages"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for img in images.iter().take(12) {
        let Some(base) = img.get("_sBaseUrl").and_then(Value::as_str) else {
            continue;
        };
        let Some(file) =
            first_nonempty_str(img, &["_sFile800", "_sFile530", "_sFile", "_sFile220"])
        else {
            continue;
        };
        if base.starts_with("https://") {
            out.push(format!("{}/{}", base.trim_end_matches('/'), file));
        }
    }
    out
}

fn extract_preview_image(rec: &Value) -> Option<String> {
    let media = rec.get("_aPreviewMedia")?;
    let images = media.get("_aImages").and_then(Value::as_array)?;
    let first = images.first()?;
    let base = first.get("_sBaseUrl").and_then(Value::as_str)?;
    let file = first_nonempty_str(first, &["_sFile530", "_sFile220", "_sFile"])?;
    base.starts_with("https://")
        .then(|| format!("{}/{}", base.trim_end_matches('/'), file))
}

/// Format a positive Unix timestamp as `YYYY-MM-DD` (UTC).
pub fn format_unix_date(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    // Howard Hinnant civil-from-days conversion (UTC, pure std).
    let z = ts.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some(format!("{year:04}-{m:02}-{d:02}"))
}

/// Format a positive Unix timestamp as ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_unix_iso(ts: i64) -> Option<String> {
    let date = format_unix_date(ts)?;
    let sod = ts.rem_euclid(86_400);
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;
    Some(format!("{date}T{hour:02}:{min:02}:{sec:02}Z"))
}

pub(crate) fn parse_subfeed(json: &Value, game_id: u64) -> GameBananaPage {
    let records = json
        .get("_aRecords")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let meta = json.get("_aMetadata");
    let total = meta
        .and_then(|m| m.get("_nRecordCount"))
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or(records.len());
    let is_complete = meta
        .and_then(|m| m.get("_bIsComplete"))
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let mut mods = Vec::with_capacity(records.len());
    for rec in &records {
        let Some(id) = rec.get("_idRow").and_then(Value::as_u64) else {
            continue;
        };
        let Some(name) = rec.get("_sName").and_then(Value::as_str) else {
            continue;
        };
        let author = rec
            .get("_aSubmitter")
            .and_then(|s| s.get("_sName"))
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let version = rec
            .get("_sVersion")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let category = rec
            .get("_aRootCategory")
            .and_then(|c| c.get("_sName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let summary = first_nonempty_str(rec, &["_sDescription", "_sText"])
            .map(ToString::to_string)
            .or_else(|| category.clone())
            .unwrap_or_default();
        let page_url = rec
            .get("_sProfileUrl")
            .and_then(Value::as_str)
            .filter(|s| s.starts_with("https://"))
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("https://gamebanana.com/mods/{id}"));
        let downloads = ["_nDownloadCount", "_nViewCount"]
            .into_iter()
            .find_map(|k| rec.get(k).and_then(Value::as_u64))
            .unwrap_or(0);
        let likes = rec.get("_nLikeCount").and_then(Value::as_u64).unwrap_or(0);
        let updated_at =
            first_positive_i64(rec, &["_tsDateUpdated", "_tsDateModified", "_tsDateAdded"])
                .and_then(format_unix_iso);

        mods.push(GameBananaModSummary {
            id,
            game_id,
            name: name.to_string(),
            author,
            version,
            summary,
            icon_url: extract_preview_image(rec),
            page_url,
            downloads,
            likes,
            updated_at,
            category,
        });
    }

    GameBananaPage {
        mods,
        total,
        has_more: !is_complete,
    }
}

pub(crate) fn parse_mod_detail(json: &Value, mod_id: u64) -> Result<GameBananaModDetail> {
    let name = json
        .get("_sName")
        .and_then(Value::as_str)
        .unwrap_or("GameBanana Mod")
        .to_string();
    let version = json
        .get("_sVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let author = json
        .get("_aSubmitter")
        .and_then(|s| s.get("_sName"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let description = json
        .get("_sDescription")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let body_html = json
        .get("_sText")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&description)
        .to_string();
    let page_url = json
        .get("_sProfileUrl")
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("https://"))
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("https://gamebanana.com/mods/{mod_id}"));
    let category = ["_aCategory", "_aRootCategory"].into_iter().find_map(|k| {
        json.get(k)
            .and_then(|c| c.get("_sName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    });
    let license = json
        .get("_sLicense")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let published_at = first_positive_i64(json, &["_tsDateAdded"]).and_then(format_unix_date);
    let updated_at =
        first_positive_i64(json, &["_tsDateUpdated", "_tsDateModified"]).and_then(format_unix_date);
    let gallery_urls = extract_preview_images(json);
    let mut requirements = Vec::new();
    if let Some(arr) = json.get("_aRequirements").and_then(Value::as_array) {
        for item in arr {
            if let Some(pair) = item.as_array() {
                if let Some(req_name) = pair
                    .first()
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let req_url = pair
                        .get(1)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|u| u.starts_with("https://"))
                        .map(ToString::to_string);
                    requirements.push(GameBananaRequirement {
                        name: req_name.to_string(),
                        url: req_url,
                    });
                }
            } else if let Some(req_name) = item
                .get("_sName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let req_url = item
                    .get("_sUrl")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|u| u.starts_with("https://"))
                    .map(ToString::to_string);
                requirements.push(GameBananaRequirement {
                    name: req_name.to_string(),
                    url: req_url,
                });
            }
        }
    }

    let mut files = Vec::new();
    if let Some(arr) = json.get("_aFiles").and_then(Value::as_array) {
        for f in arr {
            let Some(id) = f.get("_idRow").and_then(Value::as_u64) else {
                continue;
            };
            let Some(download_url) = f
                .get("_sDownloadUrl")
                .and_then(Value::as_str)
                .filter(|u| u.starts_with("https://"))
            else {
                continue;
            };
            let file_name = f
                .get("_sFile")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("mod.zip")
                .to_string();
            let size = f.get("_nFilesize").and_then(Value::as_u64).unwrap_or(0);
            let description = f
                .get("_sDescription")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            files.push(GameBananaFile {
                id,
                file_name,
                download_url: download_url.to_string(),
                size,
                description,
            });
        }
    }

    Ok(GameBananaModDetail {
        id: mod_id,
        name,
        version,
        author,
        description,
        body_html,
        page_url,
        category,
        license,
        published_at,
        updated_at,
        gallery_urls,
        requirements,
        files,
    })
}

#[cfg(test)]
mod tests;
