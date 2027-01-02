//! HowLongToBeat times, from the HLTB game page (by PCGamingWiki's HLTB ID
//! or the one the user chose), for GOG games from the GOG store page's HLTB
//! box, and otherwise from HLTB's own title search.
//!
//! HLTB has no public API. Its site search asks `/api/search/site/init` for
//! a short-lived token (tied to the caller's address and user agent) and
//! posts the query with it; that is what [`search`] does, once per lookup.
//! A search result is only taken for an exact folded name or alias,
//! never the nearest guess: a wrong match is worse than none, and the user
//! can pick one with "Change match".

use std::time::Duration;

use anyhow::Result;
use irori_core::text::{fold_char, is_ignorable};
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, HeaderMap, HeaderValue, REFERER, USER_AGENT};
use serde::{Deserialize, Serialize};

/// Completion times in hours (rounded).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HowLongToBeat {
    pub minutes: [u32; 3],
    pub platforms: Vec<String>,
    pub main_story: u32,
    pub main_extra: u32,
    pub completionist: u32,
    pub game_id: Option<u64>,
    pub game_name: Option<String>,
    /// An alternate title supplied by HLTB. Never use a substring as a match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_alias: Option<String>,
    pub game_image_url: Option<String>,
    pub game_web_link: Option<String>,
    /// The year HLTB gives for the release, from a search result.
    pub release_year: Option<u32>,
}

impl HowLongToBeat {
    /// Read old caches with rounded hours as well as minute precision.
    pub fn durations(&self) -> [f32; 3] {
        let mut out = [self.main_story, self.main_extra, self.completionist].map(|h| h as f32);
        for (value, min) in out.iter_mut().zip(self.minutes) {
            if min > 0 {
                *value = min as f32 / 60.;
            }
        }
        out
    }
}

fn minutes(seconds: Option<f64>) -> u32 {
    seconds
        .filter(|s| *s > 0.)
        .map_or(0, |s| (s / 60.).round().max(1.) as u32)
}

const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

fn browser_headers(referer: Option<&'static str>) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
    h.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8",
        ),
    );
    h.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    h.insert("Upgrade-Insecure-Requests", HeaderValue::from_static("1"));
    if let Some(r) = referer {
        h.insert(REFERER, HeaderValue::from_static(r));
    }
    h
}

/// GET an HTML page. `Ok(None)` for 4xx responses (page missing or blocked).
async fn get_page(url: &str, referer: Option<&'static str>) -> Result<Option<String>> {
    let resp = irori_core_io::http::client()
        .get(url)
        .headers(browser_headers(referer))
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    let status = resp.status();
    if status.is_server_error() || matches!(status.as_u16(), 401 | 403 | 408 | 429) {
        anyhow::bail!("{url} returned {status}");
    }
    if !status.is_success() {
        return Ok(None);
    }
    Ok(Some(resp.text().await?))
}

static NEXT_DATA: Lazy<Regex> = lazy_regex::lazy_regex!(
    r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#
);

fn hours(seconds: Option<f64>) -> u32 {
    seconds
        .map(|s| (s / 3600.0).round().max(0.0) as u32)
        .unwrap_or(0)
}

/// Parse an HLTB game page (`__NEXT_DATA__` JSON).
pub fn parse_hltb_page(html: &str) -> Option<HowLongToBeat> {
    let json: serde_json::Value =
        irori_core_io::json_store::from_str(NEXT_DATA.captures(html)?.get(1)?.as_str()).ok()?;
    let game = json.pointer("/props/pageProps/game/data/game/0")?;
    let game_id = game.get("game_id")?.as_u64()?;
    let num = |k: &str| game.get(k).and_then(serde_json::Value::as_f64);
    let text = |k: &str| {
        game.get(k)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(HowLongToBeat {
        minutes: ["comp_main", "comp_plus", "comp_100"].map(|k| minutes(num(k))),
        platforms: game
            .get("profile_platform")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        main_story: hours(num("comp_main")),
        main_extra: hours(num("comp_plus")),
        completionist: hours(num("comp_100")),
        game_id: Some(game_id),
        game_name: text("game_name"),
        game_alias: text("game_alias"),
        game_image_url: text("game_image").map(|i| format!("https://howlongtobeat.com/games/{i}")),
        game_web_link: Some(format!("https://howlongtobeat.com/game/{game_id}")),
        release_year: None,
    })
}

#[expect(clippy::expect_used, reason = "static regex is valid")]
static GOG_TIME: Lazy<[Regex; 3]> = Lazy::new(|| {
    ["Main", r"Main \+ Sides", "Completionist"].map(|label| {
        Regex::new(&format!(
            r#"<span class="howlongtobeat-box__time"> ?([\d.]+) h ?</span><span class="howlongtobeat-box__name">{label}</span>"#
        ))
        .expect("static regex is valid")
    })
});
static GOG_ID: Lazy<Regex> = lazy_regex::lazy_regex!(
    r#"<a target="_blank" href="https://howlongtobeat.com/game/(\d+)">HowLongToBeat</a>"#
);

/// Accept partial estimates from the linked GOG product page.
pub fn parse_gog_store_page(html: &str, title: &str) -> Option<HowLongToBeat> {
    let time = |re: &Regex| -> Option<u32> {
        let v: f64 = re.captures(html)?.get(1)?.as_str().parse().ok()?;
        Some(minutes(Some(v * 3600.)))
    };
    let [main, extra, full] = &*GOG_TIME;
    let game_id = GOG_ID
        .captures(html)
        .and_then(|cap| cap.get(1)?.as_str().parse::<u64>().ok());
    let minutes = [main, extra, full].map(|r| time(r).unwrap_or(0));
    if minutes == [0; 3] {
        return None;
    }
    let [main_story, main_extra, completionist] = minutes.map(|m| m.saturating_add(30) / 60);
    Some(HowLongToBeat {
        minutes,
        platforms: vec![],
        main_story,
        main_extra,
        completionist,
        game_id,
        game_name: Some(title.to_string()),
        game_alias: None,
        game_image_url: None,
        game_web_link: game_id.map(|id| format!("{SITE}/game/{id}")),
        release_year: None,
    })
}

/// Build a [`HowLongToBeat`] from `[main, extra, completionist]` durations in
/// seconds (used by HLTB parsers and the IGDB `game_time_to_beats` fallback).
pub(crate) fn from_seconds(seconds: [Option<f64>; 3]) -> Option<HowLongToBeat> {
    let mins = seconds.map(minutes);
    if mins == [0; 3] {
        return None;
    }
    Some(HowLongToBeat {
        minutes: mins,
        platforms: Vec::new(),
        main_story: hours(seconds[0]),
        main_extra: hours(seconds[1]),
        completionist: hours(seconds[2]),
        game_id: None,
        game_name: None,
        game_alias: None,
        game_image_url: None,
        game_web_link: None,
        release_year: None,
    })
}

/// Times from HLTB by ID.
pub async fn fetch_by_id(hltb_id: &str) -> Result<Option<HowLongToBeat>> {
    fetch_by_id_at(SITE, hltb_id).await
}

async fn fetch_by_id_at(site: &str, hltb_id: &str) -> Result<Option<HowLongToBeat>> {
    let url = format!("{site}/game/{hltb_id}");
    let Some(html) = get_page(&url, Some("https://howlongtobeat.com")).await? else {
        return Ok(None);
    };
    if !NEXT_DATA.is_match(&html) {
        anyhow::bail!(
            "HowLongToBeat page for {hltb_id} is missing __NEXT_DATA__ (blocked or challenge page)"
        );
    }
    Ok(parse_hltb_page(&html))
}

/// Times from a GOG store page.
pub async fn fetch_from_gog_store(store_url: &str, title: &str) -> Result<Option<HowLongToBeat>> {
    Ok(get_page(store_url, None)
        .await?
        .and_then(|html| parse_gog_store_page(&html, title)))
}

const SITE: &str = "https://howlongtobeat.com";
/// Larger requests (e.g. 30) can return HTTP 200 with an empty object.
const RESULTS: usize = 10;

/// The games of a site search answer.
pub fn parse_search(json: &serde_json::Value) -> Vec<HowLongToBeat> {
    let Some(data) = json.get("data").and_then(|d| d.as_array()) else {
        return Vec::new();
    };
    data.iter()
        .filter_map(|game| {
            let game_id = game.get("game_id")?.as_u64()?;
            let num = |k: &str| game.get(k).and_then(serde_json::Value::as_f64);
            let text = |k: &str| {
                game.get(k)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            Some(HowLongToBeat {
                minutes: ["comp_main", "comp_plus", "comp_100"].map(|k| minutes(num(k))),
                platforms: game
                    .get("profile_platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                main_story: hours(num("comp_main")),
                main_extra: hours(num("comp_plus")),
                completionist: hours(num("comp_100")),
                game_id: Some(game_id),
                game_name: text("game_name"),
                game_alias: text("game_alias"),
                game_image_url: text("game_image").map(|i| format!("{SITE}/games/{i}")),
                game_web_link: Some(format!("{SITE}/game/{game_id}")),
                release_year: game
                    .get("release_world")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|y| u32::try_from(y).ok())
                    .filter(|y| *y > 0),
            })
        })
        .collect()
}

/// Letters and digits only, lower case, Latin and Greek accents dropped
/// (`irori_core::text`), Roman numerals II–X as digits, so "DOOM II: Hell on
/// Earth" and "Doom 2 - Hell on Earth" compare equal, and so do "Pokémon"
/// and "Pokemon".
pub(crate) fn fold(title: &str) -> String {
    let mut plain = String::with_capacity(title.len());
    title.chars().for_each(|c| fold_char(c, |f| plain.push(f)));
    let words: Vec<String> = plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let lower = w.to_lowercase();
            match lower.as_str() {
                "ii" => "2".into(),
                "iii" => "3".into(),
                "iv" => "4".into(),
                "v" => "5".into(),
                "vi" => "6".into(),
                "vii" => "7".into(),
                "viii" => "8".into(),
                "ix" => "9".into(),
                "x" => "10".into(),
                _ => lower,
            }
        })
        .collect();
    words.concat()
}

/// Never resolve a tie by popularity alone.
pub fn best_match<'a>(
    results: &'a [HowLongToBeat],
    title: &str,
    year: Option<u32>,
) -> Option<&'a HowLongToBeat> {
    match_platform(results, title, year, None)
}

pub(super) fn match_platform<'a>(
    results: &'a [HowLongToBeat],
    title: &str,
    year: Option<u32>,
    platform: Option<&str>,
) -> Option<&'a HowLongToBeat> {
    let wanted = fold(title);
    if wanted.is_empty() {
        return None;
    }
    let mut candidates = results
        .iter()
        .filter(|r| r.game_name.as_deref().is_some_and(|n| fold(n) == wanted))
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        candidates.extend(results.iter().filter(|r| {
            r.game_alias
                .as_deref()
                .is_some_and(|alias| fold(alias) == wanted)
        }));
    }
    if let Some(platform) = platform {
        let exact = |r: &&HowLongToBeat| r.platforms.iter().any(|p| fold(p) == fold(platform));
        if candidates.iter().any(exact) {
            candidates.retain(exact)
        } else {
            candidates.retain(|r| r.platforms.is_empty());
        }
    }
    if let Some(y) = year
        && candidates.iter().any(|r| r.release_year == Some(y))
    {
        candidates.retain(|r| r.release_year == Some(y));
    }
    match candidates.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// A shorter search query is only for discovery. The full edition must
/// still match before any result may be used automatically.
pub(super) fn alternate_query(title: &str) -> Option<&str> {
    let trimmed = title.trim_end_matches(|c: char| c.is_whitespace() || is_ignorable(c));
    let lower = trimmed.to_ascii_lowercase();
    [
        " game of the year edition",
        " deluxe edition",
        " ultimate edition",
        " definitive edition",
        " complete edition",
        " special edition",
        " enhanced edition",
    ]
    .into_iter()
    .find_map(|suffix| {
        lower
            .strip_suffix(suffix)
            .and_then(|s| trimmed.get(..s.len()))
    })
    .map(|s| s.trim_end_matches(|c: char| matches!(c, ' ' | '-' | '–' | ':') || is_ignorable(c)))
    .filter(|s| !s.is_empty())
}

/// A store rename can make the original game invisible in a title search.
/// Retry only with the wiki title of the same Steam app. A title-only wiki
/// hit or a guessed Steam link is not evidence of identity.
pub(super) async fn search_game(
    title: &str,
    ids: &super::StoreIds,
    wiki: Option<&super::PcGamingWikiInfo>,
) -> Result<Option<HowLongToBeat>> {
    search_game_at(SITE, title, ids, wiki).await
}

async fn search_game_at(
    site: &str,
    title: &str,
    ids: &super::StoreIds,
    wiki: Option<&super::PcGamingWikiInfo>,
) -> Result<Option<HowLongToBeat>> {
    let results = search_at(site, title).await?;
    let choose = |items: &[HowLongToBeat], name: &str| {
        match_platform(items, name, ids.release_year, ids.platform.as_deref()).cloned()
    };
    let wanted = fold(title);
    // Do not turn an ambiguous match or a platform mismatch into a different game.
    if results.iter().any(|r| {
        [r.game_name.as_deref(), r.game_alias.as_deref()]
            .into_iter()
            .flatten()
            .any(|name| fold(name) == wanted)
    }) {
        return Ok(choose(&results, title));
    }

    if let Some(page) = wiki
        && !page.steam_id.is_empty()
        && super::known_steam_id(ids).as_deref() == Some(page.steam_id.as_str())
        && let Some(name) = page.page_name.as_deref().map(str::trim)
        && !name.is_empty()
        && fold(name) != wanted
    {
        if let Some(hit) = choose(&results, name) {
            return Ok(Some(hit));
        }
        return Ok(choose(&search_at(site, name).await?, name));
    }
    if let Some(short) = alternate_query(title) {
        return Ok(choose(&search_at(site, short).await?, title));
    }
    Ok(None)
}

/// Drop trademark, copyright, and zero-width marks from an HLTB search query.
pub fn sanitize_query(query: &str) -> String {
    let clean: String = query.chars().filter(|&c| !is_ignorable(c)).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// HLTB's site search for `query`, most popular first.
pub async fn search(query: &str) -> Result<Vec<HowLongToBeat>> {
    search_at(SITE, query).await
}

async fn search_at(site: &str, query: &str) -> Result<Vec<HowLongToBeat>> {
    let clean = sanitize_query(query);
    let terms: Vec<&str> = clean.split_whitespace().collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let client = irori_core_io::http::client();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let init: serde_json::Value = client
        .get(format!("{site}/api/search/site/init?t={now}"))
        .headers(browser_headers(Some("https://howlongtobeat.com/")))
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let field = |k: &str| {
        init.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
    };
    let token =
        field("token").ok_or_else(|| anyhow::anyhow!("HowLongToBeat gave no search token"))?;
    let (hp_key, hp_val) = (field("hpKey"), field("hpVal"));
    let mut body = serde_json::json!({
        "searchType": "games",
        "searchTerms": terms,
        "searchPage": 1,
        "size": RESULTS,
        "searchOptions": {
            "games": {
                "userId": 0, "platform": "", "sortCategory": "popular",
                "rangeCategory": "main", "rangeTime": {"min": null, "max": null},
                "gameplay": {"perspective": "", "flow": "", "genre": "", "difficulty": ""},
                "rangeYear": {"min": "", "max": ""}, "modifier": ""
            },
            "users": {"sortCategory": "postcount"},
            "lists": {"sortCategory": "follows"},
            "filter": "", "sort": 0, "randomizer": 0
        },
        "useCache": true
    });
    let mut req = client
        .post(format!("{site}/api/search/site"))
        .headers(browser_headers(Some("https://howlongtobeat.com/")))
        .header("Origin", SITE)
        .header("x-auth-token", token);
    if let (Some(k), Some(v)) = (hp_key, hp_val) {
        if let Some(obj) = body.as_object_mut() {
            obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
        }
        req = req.header("x-hp-key", k).header("x-hp-val", v);
    }
    let answer: serde_json::Value = req
        .json(&body)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if !answer.get("data").is_some_and(serde_json::Value::is_array) {
        anyhow::bail!("HowLongToBeat search response is missing its results array");
    }
    Ok(parse_search(&answer))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod http_tests;
