//! HowLongToBeat times, from the HLTB game page (by PCGamingWiki's HLTB ID
//! or the one the user chose), for GOG games from the GOG store page's HLTB
//! box, and otherwise from HLTB's own title search.
//!
//! HLTB has no public API. Its site search asks `/api/search/site/init` for
//! a short-lived token (tied to the caller's address and user agent) and
//! posts the query with it; that is what [`search`] does, once per lookup.
//! A search result is only taken when its name is the game's title (folded),
//! never the nearest guess: a wrong match is worse than none, and the user
//! can pick one with "Change match".

use std::time::Duration;

use anyhow::Result;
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
    let resp = irori_core::http::client()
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
        irori_core::json_store::from_str(NEXT_DATA.captures(html)?.get(1)?.as_str()).ok()?;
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
/// Results asked for per search.
const RESULTS: usize = 30;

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
    title
        .chars()
        .for_each(|c| irori_core::text::fold_char(c, |f| plain.push(f)));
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
    let lower = title.to_ascii_lowercase();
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
            .and_then(|s| title.get(..s.len()))
    })
    .map(|s| s.trim_end_matches([' ', '-', '–', ':']))
    .filter(|s| !s.is_empty())
}

/// HLTB's site search for `query`, most popular first.
pub async fn search(query: &str) -> Result<Vec<HowLongToBeat>> {
    search_at(SITE, query).await
}

async fn search_at(site: &str, query: &str) -> Result<Vec<HowLongToBeat>> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let client = irori_core::http::client();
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
    let token = init
        .get("token")
        .and_then(|t| t.as_str())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| anyhow::anyhow!("HowLongToBeat gave no search token"))?;
    let hp_key = init
        .get("hpKey")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let hp_val = init
        .get("hpVal")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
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
    Ok(parse_search(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternate_edition_search_preserves_identity() {
        let title = "Hades - Deluxe Edition";
        assert_eq!(alternate_query(title), Some("Hades"));
        let items = parse_search(&serde_json::json!({"data":[{"game_id":1,"game_name":"Hades"}]}));
        assert!(best_match(&items, title, None).is_none());
    }

    #[test]
    fn partial_times_and_console_matches() {
        let items = parse_search(&serde_json::json!({"data":[
        {"game_id":1,"game_name":"Bleach","profile_platform":"PC"},
        {"game_id":2,"game_name":"Bleach","profile_platform":"Nintendo DS, Wii","comp_main":1200}]}));
        assert!(best_match(&items, "Bleach", None).is_none());
        let hit = match_platform(&items, "Bleach", Some(2008), Some("Nintendo DS")).unwrap();
        assert_eq!(hit.game_id, Some(2));
        assert_eq!(hit.durations(), [20. / 60., 0., 0.]);
        assert!(match_platform(&items, "Bleach", None, Some("Xbox")).is_none());
        let html = r#"<span class="howlongtobeat-box__time"> 0.5 h </span><span class="howlongtobeat-box__name">Main</span><a target="_blank" href="https://howlongtobeat.com/game/1">HowLongToBeat</a>"#;
        assert_eq!(
            parse_gog_store_page(html, "test").unwrap().durations(),
            [0.5, 0., 0.]
        );
    }

    #[test]
    fn hltb_page() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"game":{"data":{"game":[{"game_id":2127,"game_name":"Cyberpunk 2077","game_image":"x.jpg","comp_main":91800,"comp_plus":217000,"comp_100":0}]}}}}}</script></html>"#;
        let h = parse_hltb_page(html).unwrap();
        assert_eq!((h.main_story, h.main_extra, h.completionist), (26, 60, 0));
        assert_eq!(h.game_id, Some(2127));
        assert_eq!(
            h.game_image_url.as_deref(),
            Some("https://howlongtobeat.com/games/x.jpg")
        );
        assert_eq!(
            h.game_web_link.as_deref(),
            Some("https://howlongtobeat.com/game/2127")
        );
        assert!(parse_hltb_page("<html></html>").is_none());
    }

    #[test]
    fn gog_store_page() {
        let html = r#"<span class="howlongtobeat-box__time">25.5 h</span><span class="howlongtobeat-box__name">Main</span>
<span class="howlongtobeat-box__time"> 60 h </span><span class="howlongtobeat-box__name">Main + Sides</span>
<span class="howlongtobeat-box__time">104 h</span><span class="howlongtobeat-box__name">Completionist</span>
<a target="_blank" href="https://howlongtobeat.com/game/2127">HowLongToBeat</a>"#;
        let h = parse_gog_store_page(html, "Cyberpunk").unwrap();
        assert_eq!((h.main_story, h.main_extra, h.completionist), (26, 60, 104));
        assert_eq!(h.game_name.as_deref(), Some("Cyberpunk"));
        assert!(parse_gog_store_page("<span></span>", "x").is_none());
    }

    #[test]
    fn titles_match_across_accents_and_trademarks() {
        assert_eq!(
            fold("Pokémon™ Mystery Dungeon"),
            fold("Pokemon Mystery Dungeon")
        );
        assert_eq!(fold("Ōkami HD"), "okamihd");
        assert_eq!(fold("Ведьмак 3"), "ведьмак3");
        assert_eq!(fold("™"), "");
    }

    #[test]
    fn search_results_and_safe_matches() {
        let json = serde_json::json!({"data": [
            {"game_id": 62941, "game_name": "Hades", "game_image": "62941_Hades.jpg",
             "comp_main": 84888, "comp_plus": 175294, "comp_100": 343112, "release_world": 2020},
            {"game_id": 118218, "game_name": "Hades II", "comp_main": 0, "release_world": 2025},
            {"game_id": 1, "game_name": "DOOM", "release_world": 1993},
            {"game_id": 2, "game_name": "DOOM", "release_world": 2016},
            {"game_name": "no id"}
        ]});
        let results = parse_search(&json);
        assert_eq!(results.len(), 4);
        assert_eq!(results[0].main_story, 24);
        assert_eq!(results[0].release_year, Some(2020));
        assert_eq!(
            results[0].game_web_link.as_deref(),
            Some("https://howlongtobeat.com/game/62941")
        );
        let id = |r: Option<&HowLongToBeat>| r.and_then(|r| r.game_id);
        assert_eq!(id(best_match(&results, "Hades", None)), Some(62941));
        assert_eq!(id(best_match(&results, "HADES 2", None)), Some(118218));
        assert_eq!(id(best_match(&results, "Doom", Some(2016))), Some(2));
        assert_eq!(id(best_match(&results, "Doom", None)), None);
        // Near misses are no match.
        assert_eq!(
            id(best_match(&results, "Hades: Battle out of Hell", None)),
            None
        );
        assert_eq!(id(best_match(&results, "", None)), None);
        assert!(parse_search(&serde_json::json!({})).is_empty());
    }

    fn html_resp(html: &str) -> irori_depot::test_server::Resp {
        irori_depot::test_server::Resp {
            status: 200,
            headers: vec![("Content-Type".into(), "text/html".into())],
            body: html.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn fetch_by_id_rejects_client_challenge_and_parses_next_data() {
        use irori_depot::test_server::{Resp, TestServer};

        let server = TestServer::start(|req| match req.path.as_str() {
            "/game/2127" => html_resp(
                r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"game":{"data":{"game":[{"game_id":2127,"game_name":"Cyberpunk 2077","comp_main":91800,"comp_plus":217000,"comp_100":374400}]}}}}}</script></html>"#,
            ),
            "/game/9999" => html_resp(
                r#"<!DOCTYPE html><html><head><title>Client Challenge</title></head><body>JS challenge</body></html>"#,
            ),
            "/game/4040" => Resp::status(404),
            _ => Resp::status(404),
        });

        let ok = fetch_by_id_at(&server.base(), "2127")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ok.game_id, Some(2127));
        assert_eq!(
            (ok.main_story, ok.main_extra, ok.completionist),
            (26, 60, 104)
        );
        assert_eq!(ok.minutes, [1530, 3617, 6240]);

        let err = fetch_by_id_at(&server.base(), "9999").await.unwrap_err();
        assert!(
            format!("{err:#}").contains("__NEXT_DATA__"),
            "unexpected error: {err:#}"
        );

        assert_eq!(fetch_by_id_at(&server.base(), "4040").await.unwrap(), None);
    }

    #[tokio::test]
    async fn search_forwards_hp_key_and_hp_val_in_body_and_headers() {
        use irori_depot::test_server::{Resp, TestServer};

        let server = TestServer::start(|req| {
            if req.path.starts_with("/api/search/site/init") {
                return Resp::json(serde_json::json!({
                    "token": "tok-123",
                    "hpKey": "hpField",
                    "hpVal": "hpSecretValue"
                }));
            }
            if req.path == "/api/search/site" {
                assert_eq!(req.header("x-auth-token"), Some("tok-123"));
                assert_eq!(req.header("x-hp-key"), Some("hpField"));
                assert_eq!(req.header("x-hp-val"), Some("hpSecretValue"));
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(
                    body.get("hpField").and_then(|v| v.as_str()),
                    Some("hpSecretValue")
                );
                return Resp::json(serde_json::json!({
                    "data": [{
                        "game_id": 62941,
                        "game_name": "Hades",
                        "comp_main": 84888,
                        "comp_plus": 175294,
                        "comp_100": 343112
                    }]
                }));
            }
            Resp::status(404)
        });

        let results = search_at(&server.base(), "Hades").await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].game_id, Some(62941));
        assert_eq!(results[0].main_story, 24);
    }

    #[tokio::test]
    async fn search_works_without_hp_fields_and_errors_on_challenge_html() {
        use irori_depot::test_server::{Resp, TestServer};

        let server = TestServer::start(|req| {
            if req.path.starts_with("/api/search/site/init") {
                return Resp::json(serde_json::json!({"token": "tok-only"}));
            }
            if req.path == "/api/search/site" {
                assert_eq!(req.header("x-auth-token"), Some("tok-only"));
                assert_eq!(req.header("x-hp-key"), None);
                assert_eq!(req.header("x-hp-val"), None);
                return Resp::json(serde_json::json!({"data": []}));
            }
            Resp::status(404)
        });
        assert!(search_at(&server.base(), "Hades").await.unwrap().is_empty());

        let challenge = TestServer::start(|_| {
            html_resp("<html><head><title>Client Challenge</title></head></html>")
        });
        assert!(search_at(&challenge.base(), "Hades").await.is_err());
    }
}
