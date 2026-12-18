//! Direct keyless 100%-off ("free to keep") queries against Steam and GOG
//! official store endpoints, complementing Epic `freeGamesPromotions`,
//! ITAD giveaways (incl. Prime Gaming), and GamerPower (itch.io).

use std::time::Duration;

use anyhow::{Context as _, Result};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Deserialize;

use super::{CatalogLocale, CatalogPage, DealsRegion, FreeGame, FreeStore, user_agent};
use crate::util;

const STEAM_FREE_SEARCH_URL: &str = "https://store.steampowered.com/search/results/";
const GOG_FREE_CATALOG_URL: &str = "https://catalog.gog.com/v1/catalog";
const CACHE_TTL: Duration = Duration::from_secs(3600);
const TIMEOUT: Duration = Duration::from_secs(12);

#[expect(clippy::expect_used, reason = "valid regex")]
static STEAM_APP_URL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"store\.steampowered\.com/app/(\d+)").expect("valid regex"));

#[derive(Deserialize)]
struct SteamFreeSearchResponse {
    #[serde(default)]
    items: Vec<SteamFreeSearchItem>,
}

#[derive(Deserialize)]
struct SteamFreeSearchItem {
    #[serde(default)]
    name: String,
    #[serde(default)]
    logo: String,
    #[serde(default)]
    url: String,
}

/// Parse Steam's `/search/results/?query&maxprice=free&category1=998&specials=1&json=1`
/// payload into active 100%-off free-to-keep giveaways.
pub fn parse_steam_free_search(bytes: &[u8]) -> Result<Vec<FreeGame>> {
    let parsed: SteamFreeSearchResponse =
        serde_json::from_slice(bytes).context("parsing Steam free-to-keep search")?;
    let mut out = Vec::new();
    for item in parsed.items {
        let title = item.name.trim();
        if title.is_empty() {
            continue;
        }
        let app_id = STEAM_APP_URL_RE
            .captures(&item.url)
            .or_else(|| STEAM_APP_URL_RE.captures(&item.logo))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let Some(app_id) = app_id else {
            continue;
        };
        let image_url = Some(format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg"
        ));
        out.push(FreeGame {
            id: format!("steam-free-{app_id}"),
            title: title.to_string(),
            store: FreeStore::Steam,
            image_url,
            claim_url: format!("https://store.steampowered.com/app/{app_id}/"),
            original_price: None,
            ends_at: None,
            upcoming: false,
            steam_app_id: Some(app_id),
            from_gamerpower: false,
        });
    }
    Ok(out)
}

/// Parse GOG's discounted `$0` catalog payload into active free-to-keep offers.
pub fn parse_gog_free_catalog(bytes: &[u8]) -> Result<Vec<FreeGame>> {
    let page: CatalogPage =
        serde_json::from_slice(bytes).context("parsing GOG free-to-keep catalog")?;
    let mut out = Vec::new();
    for p in page.products {
        let title = p.title.trim();
        let link = p.store_link.trim();
        if title.is_empty() || !link.starts_with("https://") {
            continue;
        }
        let base = (!p.price.base.trim().is_empty()).then(|| p.price.base.trim().to_string());
        out.push(FreeGame {
            id: format!("gog-free-{}", p.id),
            title: title.to_string(),
            store: FreeStore::Gog,
            image_url: p.cover_horizontal.or(p.cover_vertical),
            claim_url: link.to_string(),
            original_price: base,
            ends_at: None,
            upcoming: false,
            steam_app_id: p.steam_app_id,
            from_gamerpower: false,
        });
    }
    Ok(out)
}

pub async fn steam_free_to_keep(region: &DealsRegion) -> Result<Vec<FreeGame>> {
    let cache = util::cache_dir("discounts").join(format!("steam-free-{}.json", region.code));
    if let Some(hit) = util::cache_read::<Vec<FreeGame>>(&cache, CACHE_TTL).await {
        return Ok(hit);
    }
    let url = format!(
        "{STEAM_FREE_SEARCH_URL}?query&maxprice=free&category1=998&specials=1&cc={}&json=1",
        util::encode_component(region.store_country),
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    let games = parse_steam_free_search(&bytes)?;
    if let Err(e) = util::cache_write(&cache, &games).await {
        tracing::debug!("caching Steam free-to-keep games: {e}");
    }
    Ok(games)
}

pub async fn gog_free_to_keep(region: &DealsRegion) -> Result<Vec<FreeGame>> {
    let cache = util::cache_dir("discounts").join(format!("gog-free-{}.json", region.code));
    if let Some(hit) = util::cache_read::<Vec<FreeGame>>(&cache, CACHE_TTL).await {
        return Ok(hit);
    }
    let locale = CatalogLocale::from(region);
    let url = format!(
        "{GOG_FREE_CATALOG_URL}?limit=20&order=desc%3Atrending&productType=in%3Agame%2Cpack&discounted=true&price=between%3A0%2C0&countryCode={}&locale={}&currencyCode={}",
        util::encode_component(&locale.country_code),
        util::encode_component(&locale.locale),
        util::encode_component(&locale.currency_code),
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    let games = parse_gog_free_catalog(&bytes)?;
    if let Err(e) = util::cache_write(&cache, &games).await {
        tracing::debug!("caching GOG free-to-keep games: {e}");
    }
    Ok(games)
}

/// Normalize a free-game title for strict cross-source deduplication
/// (strips trailing `"free on ..."` / `"(itchio)"` noise and punctuation so
/// `"Skull and Bones Deluxe Edition"` and `"Skull and Bones: Deluxe Edition"`
/// collapse to the exact same key).
pub fn free_dedupe_key(title: &str) -> String {
    let mut s = title.trim().to_ascii_lowercase();
    for suffix in [
        "free on egs",
        "free on epic games store",
        "free on epic games",
        "free on epic",
        "free on steam",
        "free on gog",
        "free on itch.io",
        "free on prime gaming",
        "(itchio)",
        "(itch.io)",
        "(egs)",
        "(epic)",
        "(steam)",
        "(gog)",
    ] {
        if let Some(prefix) = s.strip_suffix(suffix) {
            s = prefix
                .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '-' | ':' | '|'))
                .to_string();
        }
    }
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Deduplicate free games by `(store, free_dedupe_key)`, preserving the entry
/// with cover art and inheriting `ends_at`/`steam_app_id`/`original_price` from
/// secondary sources when missing.
pub fn dedupe_free_games(items: Vec<FreeGame>) -> Vec<FreeGame> {
    let mut out: Vec<FreeGame> = Vec::with_capacity(items.len());
    let mut index_by_key: std::collections::HashMap<(FreeStore, String), usize> =
        std::collections::HashMap::with_capacity(items.len());
    for g in items {
        if g.upcoming {
            continue;
        }
        let key = (g.store, free_dedupe_key(&g.title));
        if let Some(&idx) = index_by_key.get(&key) {
            let existing = &mut out[idx];
            if existing.image_url.is_none() && g.image_url.is_some() {
                existing.image_url = g.image_url;
            }
            if existing.ends_at.is_none() && g.ends_at.is_some() {
                existing.ends_at = g.ends_at;
            }
            if existing.steam_app_id.is_none() && g.steam_app_id.is_some() {
                existing.steam_app_id = g.steam_app_id;
            }
            if existing.original_price.is_none() && g.original_price.is_some() {
                existing.original_price = g.original_price;
            }
        } else {
            index_by_key.insert(key, out.len());
            out.push(g);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_free_to_keep_search_results() {
        let payload = br#"{"items":[
            {"name":"Half-Life 2","url":"https://store.steampowered.com/app/220/HalfLife_2/","logo":"https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/220/capsule_sm_120.jpg"},
            {"name":"Ignored Bundle","url":"https://store.steampowered.com/sub/12345/","logo":""}
        ]}"#;
        let games = parse_steam_free_search(payload).expect("parsed");
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Half-Life 2");
        assert_eq!(games[0].store, FreeStore::Steam);
        assert_eq!(games[0].steam_app_id.as_deref(), Some("220"));
        assert!(!games[0].upcoming);
    }

    #[test]
    fn parses_gog_free_catalog_entries() {
        let payload = br#"{"pages":1,"products":[
            {"id":"1207658930","title":"Shadow Warrior Classic","storeLink":"https://www.gog.com/en/game/shadow_warrior",
             "coverHorizontal":"https://images.gog-statics.com/sw.jpg",
             "price":{"final":"$0.00","base":"$9.99","discount":"-100%"}}
        ]}"#;
        let games = parse_gog_free_catalog(payload).expect("parsed");
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].store, FreeStore::Gog);
        assert_eq!(games[0].original_price.as_deref(), Some("$9.99"));
    }
}
