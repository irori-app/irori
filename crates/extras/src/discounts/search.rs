//! Steam Specials, Steam Store Search, GOG Search, Steam wishlist sync, and
//! regional price formatting.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Deserializer};

use super::{
    CatalogPrice, CatalogProduct, DealStore, DealsRegion, Money, dedupe, format_money,
    gog_catalog_url, user_agent,
};
use crate::util;

const STEAM_FEATURED_URL: &str = "https://store.steampowered.com/api/featuredcategories";
const STEAM_QUERY_URL: &str = "https://api.steampowered.com/IStoreQueryService/Query/v1/";
const STEAM_SUGGEST_URL: &str =
    "https://api.steampowered.com/IStoreQueryService/SearchSuggestions/v1/";
const STEAM_WISHLIST_URL: &str = "https://api.steampowered.com/IWishlistService/GetWishlist/v1/";
const STEAM_ASSETS_BASE: &str = "https://shared.fastly.steamstatic.com/store_item_assets";
const STEAM_SEARCH_URL: &str = "https://store.steampowered.com/api/storesearch/";
const STEAM_CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Deserialize)]
struct SteamFeatured {
    specials: Option<SteamCategory>,
    top_sellers: Option<SteamCategory>,
}

#[derive(Deserialize)]
struct SteamCategory {
    #[serde(default)]
    items: Vec<SteamFeaturedItem>,
}

#[derive(Deserialize)]
struct SteamFeaturedItem {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    discounted: bool,
    #[serde(default)]
    discount_percent: u32,
    #[serde(default)]
    original_price: Option<u64>,
    #[serde(default)]
    final_price: Option<u64>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    large_capsule_image: Option<String>,
    #[serde(default)]
    header_image: Option<String>,
    #[serde(default)]
    windows_available: bool,
    #[serde(default)]
    mac_available: bool,
    #[serde(default)]
    linux_available: bool,
}

fn steam_os_list(win: bool, mac: bool, linux: bool) -> Vec<String> {
    let mut os = Vec::new();
    if win {
        os.push("windows".into());
    }
    if mac {
        os.push("osx".into());
    }
    if linux {
        os.push("linux".into());
    }
    os
}

/// Parse Steam's `/api/featuredcategories` JSON payload into normalized deals,
/// combining `specials` with discounted `top_sellers`.
pub fn parse_steam_featured(bytes: &[u8], default_currency: &str) -> Result<Vec<CatalogProduct>> {
    let parsed: SteamFeatured =
        serde_json::from_slice(bytes).context("parsing Steam featuredcategories")?;
    let items = parsed
        .specials
        .into_iter()
        .chain(parsed.top_sellers)
        .flat_map(|c| c.items);
    let mut out = Vec::new();
    for item in items {
        if (!item.discounted && item.discount_percent == 0) || item.name.trim().is_empty() {
            continue;
        }
        let Some(final_cents) = item.final_price else {
            continue;
        };
        let orig_cents = item.original_price.unwrap_or(final_cents);
        let currency = item
            .currency
            .as_deref()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(default_currency)
            .to_uppercase();
        let final_amt = final_cents as f64 / 100.0;
        let base_amt = orig_cents as f64 / 100.0;
        let app_id = item.id.to_string();
        out.push(CatalogProduct {
            id: format!("steam-{app_id}"),
            title: item.name,
            store: DealStore::Steam,
            store_name: None,
            steam_app_id: Some(app_id.clone()),
            deal_rating: None,
            cover_horizontal: item.header_image.or(item.large_capsule_image),
            price: CatalogPrice {
                r#final: format_money(final_amt, &currency),
                base: if orig_cents > final_cents {
                    format_money(base_amt, &currency)
                } else {
                    String::new()
                },
                discount: if item.discount_percent > 0 {
                    format!("-{}%", item.discount_percent)
                } else {
                    String::new()
                },
                final_money: Some(Money {
                    amount: format!("{final_amt:.2}"),
                    currency: currency.clone(),
                }),
                base_money: (orig_cents > final_cents).then(|| Money {
                    amount: format!("{base_amt:.2}"),
                    currency,
                }),
            },
            product_type: "game".into(),
            store_link: format!("https://store.steampowered.com/app/{app_id}/"),
            operating_systems: steam_os_list(
                item.windows_available,
                item.mac_available,
                item.linux_available,
            ),
            ..Default::default()
        });
    }
    Ok(dedupe(out))
}

#[derive(Deserialize)]
struct SteamQueryResponse {
    response: Option<SteamQueryBody>,
}

#[derive(Deserialize)]
struct SteamQueryBody {
    #[serde(default)]
    store_items: Vec<SteamQueryItem>,
}

#[derive(Deserialize)]
struct SteamQueryItem {
    #[serde(default)]
    appid: u64,
    #[serde(rename = "type", default)]
    item_type: Option<u32>,
    #[serde(default)]
    name: String,
    best_purchase_option: Option<SteamQueryPurchaseOption>,
    assets: Option<SteamQueryAssets>,
    platforms: Option<SteamQueryPlatforms>,
    reviews: Option<SteamQueryReviews>,
}

#[derive(Deserialize)]
struct SteamQueryReviews {
    summary_filtered: Option<SteamQueryReviewSummary>,
}

#[derive(Deserialize)]
struct SteamQueryReviewSummary {
    #[serde(default)]
    percent_positive: Option<u32>,
    #[serde(default)]
    review_count: u64,
}

fn opt_u64_or_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

#[derive(Deserialize)]
struct SteamQueryPurchaseOption {
    #[serde(default, deserialize_with = "opt_u64_or_string")]
    final_price_in_cents: Option<u64>,
    #[serde(default, deserialize_with = "opt_u64_or_string")]
    original_price_in_cents: Option<u64>,
    #[serde(default)]
    discount_pct: u32,
}

#[derive(Deserialize)]
struct SteamQueryAssets {
    #[serde(default)]
    asset_url_format: String,
    #[serde(default)]
    header: String,
    #[serde(default)]
    main_capsule: String,
}

#[derive(Deserialize)]
struct SteamQueryPlatforms {
    #[serde(default)]
    windows: bool,
    #[serde(default)]
    mac: bool,
    #[serde(default)]
    steamos_linux: bool,
}

fn steam_query_cover(app_id: &str, assets: Option<&SteamQueryAssets>) -> String {
    if let Some(a) = assets
        && !a.asset_url_format.trim().is_empty()
    {
        let file = if !a.header.trim().is_empty() {
            a.header.trim()
        } else {
            a.main_capsule.trim()
        };
        if !file.is_empty() {
            let rel = a.asset_url_format.replace("${FILENAME}", file);
            return format!("{STEAM_ASSETS_BASE}/{}", rel.trim_start_matches('/'));
        }
    }
    format!("{STEAM_ASSETS_BASE}/steam/apps/{app_id}/header.jpg")
}

/// Parse Steam `IStoreQueryService/Query/v1/` JSON response into discounted games.
pub fn parse_steam_query_discounts(
    bytes: &[u8],
    default_currency: &str,
) -> Result<Vec<CatalogProduct>> {
    parse_steam_query_items(bytes, default_currency, true)
}

/// Parse Steam `IStoreQueryService/SearchSuggestions/v1/` JSON response into
/// catalog products, preserving hashed CDN header URLs and base-game vs DLC
/// types (`0` = base game, `1` = demo skipped, other non-zero = DLC).
pub fn parse_steam_search_suggestions(
    bytes: &[u8],
    default_currency: &str,
) -> Result<Vec<CatalogProduct>> {
    parse_steam_query_items(bytes, default_currency, false)
}

fn parse_steam_query_items(
    bytes: &[u8],
    default_currency: &str,
    discounts_only: bool,
) -> Result<Vec<CatalogProduct>> {
    let parsed: SteamQueryResponse =
        serde_json::from_slice(bytes).context("parsing Steam IStoreQueryService")?;
    let items = parsed.response.map(|r| r.store_items).unwrap_or_default();
    let currency = default_currency.to_uppercase();
    let mut out = Vec::new();
    for item in items {
        if item.appid == 0 || item.name.trim().is_empty() || item.item_type == Some(1) {
            continue;
        }
        let Some(opt) = item.best_purchase_option else {
            continue;
        };
        if discounts_only && opt.discount_pct == 0 {
            continue;
        }
        let Some(final_cents) = opt.final_price_in_cents else {
            continue;
        };
        let orig_cents = opt.original_price_in_cents.unwrap_or(final_cents);
        let final_amt = final_cents as f64 / 100.0;
        let base_amt = orig_cents as f64 / 100.0;
        let app_id = item.appid.to_string();
        let cover = steam_query_cover(&app_id, item.assets.as_ref());
        let os = item
            .platforms
            .as_ref()
            .map(|p| steam_os_list(p.windows, p.mac, p.steamos_linux))
            .unwrap_or_default();
        let summary = item
            .reviews
            .as_ref()
            .and_then(|r| r.summary_filtered.as_ref())
            .filter(|s| s.review_count > 0);
        let review_pct = summary
            .and_then(|s| s.percent_positive)
            .and_then(|p| u8::try_from(p.min(100)).ok());
        let review_count = summary.and_then(|s| u32::try_from(s.review_count).ok());
        let is_dlc = matches!(item.item_type, Some(t) if t != 0);
        let discount = if opt.discount_pct > 0 {
            format!("-{}%", opt.discount_pct)
        } else {
            String::new()
        };
        out.push(CatalogProduct {
            id: format!("steam-{app_id}"),
            title: item.name,
            store: DealStore::Steam,
            store_name: None,
            steam_app_id: Some(app_id.clone()),
            deal_rating: None,
            cover_horizontal: Some(cover),
            price: CatalogPrice {
                r#final: format_money(final_amt, &currency),
                base: if orig_cents > final_cents {
                    format_money(base_amt, &currency)
                } else {
                    String::new()
                },
                discount,
                final_money: Some(Money {
                    amount: format!("{final_amt:.2}"),
                    currency: currency.clone(),
                }),
                base_money: (orig_cents > final_cents).then(|| Money {
                    amount: format!("{base_amt:.2}"),
                    currency: currency.clone(),
                }),
            },
            product_type: if is_dlc { "dlc".into() } else { "game".into() },
            is_dlc,
            store_link: format!("https://store.steampowered.com/app/{app_id}/"),
            operating_systems: os,
            steam_review_pct: review_pct,
            steam_review_count: review_count,
            drm_label: Some(if is_dlc {
                "Steam · DLC".into()
            } else {
                "Steam · Direct".into()
            }),
            ..Default::default()
        });
    }
    Ok(dedupe(out))
}

async fn fetch_steam_query_discounts(region: &DealsRegion) -> Result<Vec<CatalogProduct>> {
    let input = serde_json::json!({
        "query": {
            "start": 0,
            "count": 100,
            "sort": 10,
            "filters": {
                "released_only": true,
                "type_filters": { "include_games": true },
                "price_filters": { "min_discount_percent": 1 }
            }
        },
        "context": {
            "language": "english",
            "country_code": region.store_country,
            "steam_realm": 1
        },
        "data_request": {
            "include_basic_info": true,
            "include_assets": true,
            "include_platforms": true,
            "include_reviews": true
        }
    });
    let url = format!(
        "{STEAM_QUERY_URL}?input_json={}",
        util::encode_component(&input.to_string())
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    parse_steam_query_discounts(&bytes, region.currency_code)
}

/// Steam featured regional specials (no API key required).
/// Uses `IStoreQueryService/Query/v1/` (~100 top-selling discounted games) and
/// falls back to `/api/featuredcategories` if the query API fails or is empty.
pub async fn steam_discounts(region: &DealsRegion) -> Result<Vec<CatalogProduct>> {
    let cache = util::cache_dir("discounts").join(format!("steam-query-{}.json", region.code));
    if let Some(hit) = util::cache_read::<Vec<CatalogProduct>>(&cache, STEAM_CACHE_TTL).await {
        return Ok(hit);
    }
    match fetch_steam_query_discounts(region).await {
        Ok(deals) if !deals.is_empty() => {
            if let Err(e) = util::cache_write(&cache, &deals).await {
                tracing::debug!("caching Steam deals: {e}");
            }
            return Ok(deals);
        }
        Ok(_) => {
            tracing::debug!("Steam IStoreQueryService returned empty; using featuredcategories");
        }
        Err(e) => {
            tracing::warn!(
                "Steam IStoreQueryService failed ({e:#}); falling back to featuredcategories"
            );
        }
    }
    let url = format!(
        "{STEAM_FEATURED_URL}?cc={}&l=english",
        util::encode_component(region.store_country)
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    parse_steam_featured(&bytes, region.currency_code)
}

#[derive(Deserialize)]
struct SteamSearchResponse {
    #[serde(default)]
    items: Vec<SteamSearchItem>,
}

#[derive(Deserialize)]
struct SteamSearchItem {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tiny_image: Option<String>,
    #[serde(default)]
    price: Option<SteamSearchPrice>,
    #[serde(default)]
    platforms: Option<SteamSearchPlatforms>,
}

#[derive(Deserialize)]
struct SteamSearchPrice {
    #[serde(default)]
    currency: String,
    #[serde(default)]
    initial: u64,
    #[serde(default)]
    final_price_alias: Option<u64>,
    #[serde(rename = "final", default)]
    r#final: u64,
    #[serde(default)]
    discount_percent: u32,
}

#[derive(Deserialize)]
struct SteamSearchPlatforms {
    #[serde(default)]
    windows: bool,
    #[serde(default)]
    mac: bool,
    #[serde(default)]
    linux: bool,
}

/// Parse Steam `/api/storesearch` response.
pub fn parse_steam_search(bytes: &[u8], default_currency: &str) -> Result<Vec<CatalogProduct>> {
    let parsed: SteamSearchResponse =
        serde_json::from_slice(bytes).context("parsing Steam storesearch")?;
    let mut out = Vec::new();
    for item in parsed.items {
        let Some(p) = item.price else {
            continue;
        };
        let final_cents = p.final_price_alias.unwrap_or(p.r#final);
        let currency = if p.currency.trim().is_empty() {
            default_currency.to_string()
        } else {
            p.currency.to_uppercase()
        };
        let final_amt = final_cents as f64 / 100.0;
        let base_amt = p.initial as f64 / 100.0;
        let discount_pct = if p.discount_percent > 0 {
            p.discount_percent
        } else if p.initial > final_cents && p.initial > 0 {
            ((1.0 - final_amt / base_amt) * 100.0).round() as u32
        } else {
            0
        };
        let app_id = item.id.to_string();
        // Newer Steam apps use hashed asset directories, so unhashed `header.jpg`
        // returns 404. Prefer `tiny_image` when it already carries a hash folder.
        let has_hashed_tiny = item.tiny_image.as_deref().is_some_and(|u| {
            let needle = format!("/steam/apps/{app_id}/");
            u.split_once(&needle)
                .and_then(|(_, rest)| rest.split('/').next())
                .is_some_and(|seg| seg.len() >= 32 && seg.bytes().all(|b| b.is_ascii_hexdigit()))
        });
        let cover = if has_hashed_tiny {
            item.tiny_image
        } else {
            Some(format!(
                "{STEAM_ASSETS_BASE}/steam/apps/{app_id}/header.jpg"
            ))
            .or(item.tiny_image)
        };
        let os = item
            .platforms
            .as_ref()
            .map(|pl| steam_os_list(pl.windows, pl.mac, pl.linux))
            .unwrap_or_default();
        out.push(CatalogProduct {
            id: format!("steam-{app_id}"),
            title: item.name,
            store: DealStore::Steam,
            store_name: None,
            steam_app_id: Some(app_id.clone()),
            deal_rating: None,
            cover_horizontal: cover,
            price: CatalogPrice {
                r#final: format_money(final_amt, &currency),
                base: if p.initial > final_cents {
                    format_money(base_amt, &currency)
                } else {
                    String::new()
                },
                discount: if discount_pct > 0 {
                    format!("-{discount_pct}%")
                } else {
                    String::new()
                },
                final_money: Some(Money {
                    amount: format!("{final_amt:.2}"),
                    currency: currency.clone(),
                }),
                base_money: (p.initial > final_cents).then(|| Money {
                    amount: format!("{base_amt:.2}"),
                    currency,
                }),
            },
            product_type: "game".into(),
            store_link: format!("https://store.steampowered.com/app/{app_id}/"),
            operating_systems: os,
            ..Default::default()
        });
    }
    Ok(dedupe(out))
}

async fn fetch_steam_search_suggestions(
    query: &str,
    region: &DealsRegion,
) -> Result<Vec<CatalogProduct>> {
    let input = serde_json::json!({
        "search_term": query.trim(),
        "max_results": 20,
        "context": {
            "language": "english",
            "country_code": region.store_country,
            "steam_realm": 1
        },
        "data_request": {
            "include_basic_info": true,
            "include_assets": true,
            "include_platforms": true,
            "include_reviews": true
        }
    });
    let url = format!(
        "{STEAM_SUGGEST_URL}?input_json={}",
        util::encode_component(&input.to_string())
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    parse_steam_search_suggestions(&bytes, region.currency_code)
}

/// Live regional search on Steam Store.
/// Prefers `IStoreQueryService/SearchSuggestions/v1/` (returns hashed CDN
/// header URLs and exact base-game vs DLC item types) and falls back to
/// `/api/storesearch/` on request failure.
pub async fn steam_search(query: &str, region: &DealsRegion) -> Result<Vec<CatalogProduct>> {
    match fetch_steam_search_suggestions(query, region).await {
        Ok(items) => return Ok(items),
        Err(e) => {
            tracing::warn!(
                "Steam SearchSuggestions failed ({e:#}); falling back to /api/storesearch"
            );
        }
    }
    let url = format!(
        "{STEAM_SEARCH_URL}?term={}&l=english&cc={}",
        util::encode_component(query.trim()),
        util::encode_component(region.store_country)
    );
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    parse_steam_search(&bytes, region.currency_code)
}

/// Live regional search on GOG's catalog.
pub async fn gog_search(query: &str, region: &DealsRegion) -> Result<Vec<CatalogProduct>> {
    let locale = super::CatalogLocale::from(region);
    let url = gog_catalog_url(&locale, 1, false, Some(query.trim()), 12);
    let page = super::fetch_page(&url, None).await?;
    Ok(dedupe(page.products))
}

/// Global live search across the cached regional ITAD feed, Steam (regional),
/// and GOG (regional) — 100% regional currency, zero CheapShark USD mixing.
pub async fn search_global(
    query: &str,
    region: &DealsRegion,
    cached_feeds: &[CatalogProduct],
) -> (Vec<CatalogProduct>, Vec<&'static str>) {
    let q = query.trim();
    if q.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let (steam, gog) = futures::join!(steam_search(q, region), gog_search(q, region));
    let mut results = Vec::new();
    let mut failed = Vec::new();
    let mut seen_store_title: HashSet<(DealStore, String, String)> = HashSet::new();

    let push_unique = |list: Vec<CatalogProduct>,
                       out: &mut Vec<CatalogProduct>,
                       seen: &mut HashSet<(DealStore, String, String)>| {
        for p in list {
            let store_label = p.store_name.clone().unwrap_or_default();
            let key = (p.store, store_label, irori_core::sort_key(&p.title));
            if seen.insert(key) {
                out.push(p);
            }
        }
    };

    // Prioritize cached regional ITAD offers first (preserve historical lows,
    // Steam review scores, coupons, and multi-store BRL/regional prices).
    let needle = q.to_lowercase();
    let local_matches: Vec<CatalogProduct> = cached_feeds
        .iter()
        .filter(|p| p.title.to_lowercase().contains(&needle))
        .cloned()
        .collect();
    push_unique(local_matches, &mut results, &mut seen_store_title);

    match steam {
        Ok(list) => push_unique(list, &mut results, &mut seen_store_title),
        Err(e) => {
            tracing::warn!("Steam search: {e:#}");
            failed.push("Steam");
        }
    }
    match gog {
        Ok(list) => push_unique(list, &mut results, &mut seen_store_title),
        Err(e) => {
            tracing::warn!("GOG search: {e:#}");
            failed.push("GOG");
        }
    }

    (results, failed)
}

#[derive(Deserialize)]
struct SteamWishlistEnvelope {
    response: Option<SteamWishlistBody>,
}

#[derive(Deserialize)]
struct SteamWishlistBody {
    #[serde(default)]
    items: Vec<SteamWishlistItem>,
}

#[derive(Deserialize)]
struct SteamWishlistItem {
    #[serde(default)]
    appid: u64,
}

/// Public Steam wishlist AppIDs for a connected Steam64 ID (works when the
/// user's Steam Game Details are public; returns an empty list otherwise).
pub async fn steam_user_wishlist(steam_id: u64) -> Result<Vec<String>> {
    if steam_id == 0 {
        return Ok(Vec::new());
    }
    let url = format!("{STEAM_WISHLIST_URL}?steamid={steam_id}");
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?;
    let env: SteamWishlistEnvelope = resp.json().await.context("parsing Steam wishlist")?;
    let mut ids: Vec<String> = env
        .response
        .map(|b| {
            b.items
                .into_iter()
                .filter(|i| i.appid > 0)
                .map(|i| i.appid.to_string())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    Ok(ids)
}
