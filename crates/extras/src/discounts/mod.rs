//! Store deals across Steam, GOG, Epic, GreenManGaming, Humble, Fanatical,
//! CheapShark and IsThereAnyDeal (100% official storefronts, zero keyshops),
//! keyless free-to-claim giveaways (Epic + Steam + GOG + itch.io + Prime Gaming),
//! regional currency selection across all 12 regions, 12-month price history
//! feeds, bundles, and global live search.

mod cheapshark;
mod free;
mod free_direct;
mod itad;
mod regions;
mod search;

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context as _, Result};
use futures::future::join_all;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::Mutex;

pub use free::{
    FreeGame, FreeStore, epic_free_games, free_games, gamerpower_free_games, parse_epic_free_games,
    parse_epic_free_games_at, parse_gamerpower_free_games,
};
pub use free_direct::{
    gog_free_to_keep, parse_gog_free_catalog, parse_steam_free_search, steam_free_to_keep,
};
pub use itad::{
    DealBundle, ItadDealEntry, ItadDealsFeed, ItadGiveaway, ItadHistoryFeed, ItadOffer,
    PriceHistoryPoint, itad_browse_url, itad_bundles_feed, itad_byok_history, itad_deals_feed,
    itad_deals_to_catalog, itad_giveaways_feed, itad_giveaways_to_free_games, itad_history_feed,
    itad_search_url, parse_itad_history_series,
};
pub use regions::{
    DEALS_REGIONS, DealsRegion, find_region, protondb_app_url, protondb_search_url, resolve_region,
};
pub use search::{
    CHEAPSHARK_EXTRA_STORES, cheapshark_official_deals, cheapshark_search, gog_search,
    parse_cheapshark_deals, parse_steam_featured, parse_steam_query_discounts, parse_steam_search,
    search_global, steam_discounts, steam_search, steam_user_wishlist,
};

use crate::util;

const CATALOG_URL: &str = "https://catalog.gog.com/v1/catalog";
const WISHLIST_URL: &str = "https://embed.gog.com/user/wishlist.json";
const USER_DATA_URL: &str = "https://embed.gog.com/userData.json";
const PAGE_LIMIT: u32 = 48;
const MAX_PAGES: u32 = 10;
/// Lifetime of cached GMG/Humble feeds.
pub const FEED_TTL: Duration = Duration::from_secs(24 * 3600);

/// Which shop a deal is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DealStore {
    #[default]
    Gog,
    Steam,
    Epic,
    Gmg,
    Fanatical,
    Humble,
    Other,
}

/// An amount in a currency, as decimal text (`"2.40"`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

/// Prices of a deal; the strings are formatted for display.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogPrice {
    #[serde(deserialize_with = "string_or_null")]
    pub r#final: String,
    #[serde(deserialize_with = "string_or_null")]
    pub base: String,
    /// `"-70%"`.
    #[serde(deserialize_with = "string_or_null")]
    pub discount: String,
    pub final_money: Option<Money>,
    pub base_money: Option<Money>,
}

/// A name/slug pair (genre, feature).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tag {
    pub name: String,
    pub slug: String,
}

/// An age rating.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogRating {
    pub name: String,
    pub age_rating: String,
}

/// One discounted or searched store product.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogProduct {
    #[serde(deserialize_with = "string_or_number")]
    pub id: String,
    pub title: String,
    pub store: DealStore,
    /// Display name when `store` is [`DealStore::Other`] (e.g. `Fanatical`).
    pub store_name: Option<String>,
    /// Steam app ID when known (Steam directly, or CheapShark cross-reference).
    pub steam_app_id: Option<String>,
    /// Optional relevance/rating score (e.g. CheapShark deal rating).
    pub deal_rating: Option<f32>,
    pub cover_horizontal: Option<String>,
    pub cover_vertical: Option<String>,
    pub price: CatalogPrice,
    pub product_type: String,
    pub store_link: String,
    pub release_date: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub operating_systems: Vec<String>,
    pub genres: Vec<Tag>,
    pub features: Vec<Tag>,
    pub reviews_rating: Option<f64>,
    pub ratings: Vec<CatalogRating>,
    /// IsThereAnyDeal UUID when sourced from the ITAD feed.
    pub itad_id: Option<String>,
    /// Steam positive review percentage (`0..=100`) when known.
    pub steam_review_pct: Option<u8>,
    /// Whether this entry is a DLC or expansion rather than a base game.
    pub is_dlc: bool,
    /// Compact activation / DRM summary (e.g. `"GOG · DRM-Free"`, `"Steam Key"`).
    pub drm_label: Option<String>,
    /// Optional official store voucher / coupon code from ITAD.
    pub voucher: Option<String>,
    /// Official historical low price in currency minor units (cents).
    pub historical_low_cents: Option<u64>,
    /// Whether the current offer matches or beats the official historical low.
    pub is_historical_low: bool,
}

fn string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

fn string_or_null<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// Country, locale and currency for the GOG catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogLocale {
    pub country_code: String,
    pub locale: String,
    pub currency_code: String,
}

impl Default for CatalogLocale {
    /// `US` / `en-US` / `USD`.
    fn default() -> Self {
        Self {
            country_code: "US".into(),
            locale: "en-US".into(),
            currency_code: "USD".into(),
        }
    }
}

fn gog_catalog_locale(locale: &str) -> &'static str {
    match locale {
        "de-DE" => "de-DE",
        "fr-FR" => "fr-FR",
        "pl-PL" => "pl-PL",
        "ru-RU" => "ru-RU",
        "zh-Hans" => "zh-Hans",
        _ => "en-US",
    }
}

impl From<&DealsRegion> for CatalogLocale {
    fn from(r: &DealsRegion) -> Self {
        Self {
            country_code: r.store_country.to_string(),
            // GOG's catalog returns [] for locales it doesn't serve (e.g. pt-BR);
            // keep the user's country and currency while requesting a valid UI locale.
            locale: gog_catalog_locale(r.locale).to_string(),
            currency_code: r.currency_code.to_string(),
        }
    }
}

/// The GOG account's country and currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GogDealsRegion {
    pub country_code: String,
    pub currency_code: String,
}

pub(crate) fn user_agent() -> String {
    format!("Irori/{}", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn gog_catalog_url(
    locale: &CatalogLocale,
    page: u32,
    hide_owned: bool,
    query: Option<&str>,
    limit: u32,
) -> String {
    let mut url = format!(
        "{CATALOG_URL}?limit={limit}&order=desc%3Atrending&productType=in%3Agame%2Cpack%2Cdlc&page={page}&countryCode={}&locale={}&currencyCode={}",
        util::encode_component(&locale.country_code),
        util::encode_component(&locale.locale),
        util::encode_component(&locale.currency_code),
    );
    if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
        url.push_str("&query=like%3A");
        url.push_str(&util::encode_component(q));
    } else {
        url.push_str("&discounted=eq%3Atrue");
    }
    if hide_owned {
        url.push_str("&hideOwned=true");
    }
    url
}

#[derive(Deserialize)]
pub(crate) struct CatalogPage {
    #[serde(default)]
    pub(crate) pages: u32,
    #[serde(default)]
    pub(crate) products: Vec<CatalogProduct>,
}

pub(crate) async fn fetch_page(url: &str, token: Option<&str>) -> Result<CatalogPage> {
    let mut req = irori_core::http::client()
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(15));
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    Ok(req.send().await?.error_for_status()?.json().await?)
}

pub(crate) fn dedupe(products: Vec<CatalogProduct>) -> Vec<CatalogProduct> {
    let mut seen = HashSet::new();
    products
        .into_iter()
        .filter(|p| seen.insert(p.id.clone()))
        .collect()
}

async fn fetch_all(locale: &CatalogLocale, token: Option<&str>) -> Result<Vec<CatalogProduct>> {
    let hide_owned = token.is_some();
    let first = fetch_page(
        &gog_catalog_url(locale, 1, hide_owned, None, PAGE_LIMIT),
        token,
    )
    .await?;
    let total = first.pages.min(MAX_PAGES);
    let mut all = first.products;
    if total > 1 {
        let pages = join_all((2..=total).map(|n| async move {
            match fetch_page(
                &gog_catalog_url(locale, n, hide_owned, None, PAGE_LIMIT),
                token,
            )
            .await
            {
                Ok(p) => p.products,
                Err(e) => {
                    tracing::warn!("Failed to fetch discounts page {n}: {}", e);
                    Vec::new()
                }
            }
        }))
        .await;
        all.extend(pages.into_iter().flatten());
    }
    Ok(dedupe(all))
}

/// GOG's discounted catalog. With `access_token`, owned games are hidden.
/// An empty result retries with `en-US` in the user's country/currency first,
/// and only falls back to `US/en-US/USD` if still empty.
pub async fn gog_discounts(
    locale: &CatalogLocale,
    access_token: Option<&str>,
) -> Result<Vec<CatalogProduct>> {
    let mut products = fetch_all(locale, access_token)
        .await
        .context("Failed to fetch GOG discounts")?;
    if products.is_empty() && locale.locale != "en-US" {
        let same_region = CatalogLocale {
            country_code: locale.country_code.clone(),
            locale: "en-US".into(),
            currency_code: locale.currency_code.clone(),
        };
        products = fetch_all(&same_region, access_token)
            .await
            .context("Failed to fetch GOG discounts")?;
    }
    let fallback = CatalogLocale::default();
    if products.is_empty() && *locale != fallback {
        tracing::info!(
            "no GOG discounts for {}, retrying with US",
            locale.country_code
        );
        return fetch_all(&fallback, access_token)
            .await
            .context("Failed to fetch GOG discounts");
    }
    Ok(products)
}

/// Parse `userData.json` into a region.
pub fn parse_region(json: &serde_json::Value) -> Option<GogDealsRegion> {
    let country = json.get("country")?.as_str()?;
    let currency = json.pointer("/selectedCurrency/code")?.as_str()?;
    Some(GogDealsRegion {
        country_code: country.to_uppercase(),
        currency_code: currency.to_uppercase(),
    })
}

/// The GOG account's region (retried without the token if that fails).
pub async fn gog_deals_region(access_token: Option<&str>) -> Option<GogDealsRegion> {
    let attempt = |token: Option<&str>| {
        let mut req = irori_core::http::client()
            .get(USER_DATA_URL)
            .header(reqwest::header::USER_AGENT, user_agent())
            .timeout(Duration::from_secs(10));
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        async move {
            let json: serde_json::Value = req
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?;
            parse_region(&json)
        }
    };
    if let Some(r) = attempt(access_token).await {
        return Some(r);
    }
    if access_token.is_some() {
        return attempt(None).await;
    }
    None
}

/// Product IDs on the user's GOG wishlist.
pub async fn gog_wishlist(access_token: &str) -> Result<Vec<String>> {
    let json: serde_json::Value = irori_core::http::client()
        .get(WISHLIST_URL)
        .bearer_auth(access_token)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("reading the GOG wishlist")?;
    Ok(json
        .get("wishlist")
        .and_then(|w| w.as_object())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default())
}

/// Currencies GMG publishes feeds for.
pub const GMG_CURRENCIES: [&str; 9] = [
    "GBP", "USD", "EUR", "CAD", "AUD", "BRL", "CNY", "TRL", "KRW",
];

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct FeedItem {
    #[serde(deserialize_with = "opt_string_or_number")]
    catalog_item_id: Option<String>,
    #[serde(deserialize_with = "opt_string_or_number")]
    id: Option<String>,
    name: Option<String>,
    url: Option<String>,
    image_url: Option<String>,
    #[serde(deserialize_with = "opt_string_or_number")]
    current_price: Option<String>,
    #[serde(deserialize_with = "opt_string_or_number")]
    original_price: Option<String>,
    currency: Option<String>,
    text1: Option<String>,
}

fn opt_string_or_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Feed {
    items: Vec<FeedItem>,
}

static SKU_PLATFORM: Lazy<Regex> =
    Lazy::new(|| Regex::new(r" - ([A-Za-z0-9 +()]+)$").expect("static regex is valid"));

fn platform_from_sku(sku: &str) -> Vec<String> {
    let Some(c) = SKU_PLATFORM.captures(sku) else {
        return Vec::new();
    };
    let suffix = c[1].to_lowercase();
    let os = if suffix.starts_with("xbox") {
        "xbox"
    } else if suffix == "mac" {
        "osx"
    } else if suffix == "pc" || suffix.starts_with("windows") {
        "windows"
    } else {
        return Vec::new();
    };
    vec![os.to_string()]
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Format an amount for display.
pub fn format_money(amount: f64, currency: &str) -> String {
    let (symbol, decimals, thousand_sep, decimal_sep) = match currency {
        "USD" => ("$", 2, ',', '.'),
        "GBP" => ("£", 2, ',', '.'),
        "EUR" => ("€", 2, ',', '.'),
        "CAD" => ("CA$", 2, ',', '.'),
        "AUD" => ("A$", 2, ',', '.'),
        "BRL" => ("R$ ", 2, '.', ','),
        "CNY" => ("CN¥", 2, ',', '.'),
        "PLN" => ("zł ", 2, ',', '.'),
        "SEK" => ("kr ", 2, ',', '.'),
        "JPY" => ("¥", 0, ',', '.'),
        "KRW" => ("₩", 0, ',', '.'),
        other => return format!("{other} {amount:.2}"),
    };
    let text = format!("{amount:.decimals$}");
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(thousand_sep);
        }
        grouped.push(ch);
    }
    if frac.is_empty() {
        format!("{symbol}{grouped}")
    } else {
        format!("{symbol}{grouped}{decimal_sep}{frac}")
    }
}

fn normalize_feed(feed: Feed, store: DealStore) -> Vec<CatalogProduct> {
    let prefix = match store {
        DealStore::Gmg => "gmg-",
        DealStore::Humble => "humble-",
        DealStore::Gog
        | DealStore::Steam
        | DealStore::Epic
        | DealStore::Fanatical
        | DealStore::Other => "",
    };
    let items = feed.items.into_iter().filter_map(|item| {
        let id = item.catalog_item_id.clone().or(item.id)?;
        if store == DealStore::Humble
            && (id.eq_ignore_ascii_case("humble_choice")
                || id.eq_ignore_ascii_case("product_humble_choice"))
        {
            return None;
        }
        let title = item.name?;
        let link = item.url?;
        let current: f64 = item.current_price?.trim().parse().ok()?;
        if !current.is_finite() || current < 0.0 {
            return None;
        }
        let base = item
            .original_price
            .and_then(|p| p.trim().parse::<f64>().ok())
            .filter(|b| b.is_finite() && *b > 0.0)
            .unwrap_or(current);
        if base <= current {
            return None;
        }
        let pct = ((1.0 - current / base) * 100.0).round();
        let currency = item.currency.unwrap_or_else(|| "USD".into());
        let (operating_systems, features) = match store {
            DealStore::Humble => (vec!["windows".to_string()], Vec::new()),
            _ => (
                platform_from_sku(item.catalog_item_id.as_deref().unwrap_or("")),
                item.text1
                    .filter(|t| !t.is_empty())
                    .map(|t| {
                        vec![Tag {
                            name: capitalize(&t),
                            slug: t.to_lowercase(),
                        }]
                    })
                    .unwrap_or_default(),
            ),
        };
        if store == DealStore::Gmg && operating_systems.iter().any(|os| os == "xbox") {
            return None;
        }
        Some(CatalogProduct {
            id: format!("{prefix}{id}"),
            title,
            store,
            cover_horizontal: item.image_url,
            price: CatalogPrice {
                r#final: format_money(current, &currency),
                base: format_money(base, &currency),
                discount: format!("-{pct}%"),
                final_money: Some(Money {
                    amount: format!("{current:.2}"),
                    currency: currency.clone(),
                }),
                base_money: Some(Money {
                    amount: format!("{base:.2}"),
                    currency,
                }),
            },
            product_type: "game".into(),
            store_link: link,
            operating_systems,
            features,
            ..Default::default()
        })
    });
    dedupe(items.collect())
}

static GMG_LOCK: Mutex<()> = Mutex::const_new(());
static HUMBLE_LOCK: Mutex<()> = Mutex::const_new(());

async fn feed_deals(store: DealStore, currency: &str) -> Result<Vec<CatalogProduct>> {
    let (lock, url, name) = match store {
        DealStore::Gmg => (
            &GMG_LOCK,
            format!(
                "https://raw.githubusercontent.com/Heroic-Games-Launcher/deals-listing/gmg-feed/gmg-discounts-{currency}.json"
            ),
            "GMG",
        ),
        _ => (
            &HUMBLE_LOCK,
            format!(
                "https://raw.githubusercontent.com/Heroic-Games-Launcher/deals-listing/humble-feed/humble-discounts-{currency}.json"
            ),
            "Humble",
        ),
    };
    let _guard = lock.lock().await;
    let cache =
        util::cache_dir("discounts").join(format!("{}-{currency}.json", name.to_lowercase()));
    if let Some(deals) = util::cache_read::<Vec<CatalogProduct>>(&cache, FEED_TTL).await {
        return Ok(deals);
    }
    let resp = irori_core::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .with_context(|| format!("Failed to fetch {name} discounts ({currency})"))?;
    let feed: Feed = resp
        .json()
        .await
        .with_context(|| format!("Failed to read {name} discounts ({currency})"))?;
    let deals = normalize_feed(feed, store);
    if let Err(e) = util::cache_write(&cache, &deals).await {
        tracing::warn!("caching {name} deals: {e:#}");
    }
    Ok(deals)
}

fn deal_base_amount(p: &CatalogProduct) -> f64 {
    p.price
        .base_money
        .as_ref()
        .or(p.price.final_money.as_ref())
        .and_then(|m| m.amount.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
}

fn deal_discount_pct(p: &CatalogProduct) -> u32 {
    p.price
        .discount
        .trim()
        .trim_start_matches('-')
        .trim_end_matches('%')
        .trim()
        .parse()
        .unwrap_or(0)
}

fn featured_fallback_score(p: &CatalogProduct) -> f64 {
    let base = deal_base_amount(p);
    let pct = deal_discount_pct(p) as f64;
    let tier = if base >= 20.0 {
        3.0
    } else if base >= 15.0 {
        2.0
    } else if base >= 10.0 {
        1.0
    } else {
        0.0
    };
    let discount_bonus = if pct >= 20.0 { pct * 0.4 } else { pct * 0.05 };
    tier * 100.0 + base.min(120.0) + discount_bonus
}

fn curate_gmg_deals(
    deals: &mut [CatalogProduct],
    index: &std::collections::HashMap<String, search::CuratedEntry>,
) {
    for deal in deals.iter_mut() {
        let key = irori_core::sort_key(&deal.title);
        let matched = index.get(&key).or_else(|| {
            let stripped = crate::wiki::strip_edition_suffix(&deal.title);
            let skey = irori_core::sort_key(&stripped);
            (skey != key).then(|| index.get(&skey)).flatten()
        });
        if let Some(entry) = matched {
            if deal.steam_app_id.is_none() {
                deal.steam_app_id = entry.steam_app_id.clone();
            }
            deal.deal_rating = Some(entry.score);
        }
    }
    irori_core::util::sort_by(deals, |a, b| match (a.deal_rating, b.deal_rating) {
        (Some(sa), Some(sb)) => sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => featured_fallback_score(b)
            .partial_cmp(&featured_fallback_score(a))
            .unwrap_or(std::cmp::Ordering::Equal),
    });
}

fn rank_humble_featured(deals: &mut [CatalogProduct]) {
    irori_core::util::sort_by(deals, |a, b| {
        featured_fallback_score(b)
            .partial_cmp(&featured_fallback_score(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// GreenManGaming deals in a currency (unsupported currencies use USD).
pub async fn gmg_discounts(currency: Option<&str>) -> Result<Vec<CatalogProduct>> {
    let cur = currency.unwrap_or("USD").to_uppercase();
    let cur = if GMG_CURRENCIES.contains(&cur.as_str()) {
        cur
    } else {
        "USD".to_string()
    };
    let (deals_res, index) = futures::join!(
        feed_deals(DealStore::Gmg, &cur),
        search::gmg_curated_index()
    );
    let mut deals = deals_res?;
    curate_gmg_deals(&mut deals, &index);
    Ok(deals)
}

/// Delete cached discounts data so a manual reload fetches fresh store prices.
pub async fn clear_cache() {
    let dir = util::cache_dir("discounts");
    if let Err(e) = tokio::fs::remove_dir_all(&dir).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!("clearing discounts cache: {e}");
    }
}

/// Humble deals (USD only).
pub async fn humble_discounts() -> Result<Vec<CatalogProduct>> {
    let mut deals = feed_deals(DealStore::Humble, "USD").await?;
    rank_humble_featured(&mut deals);
    Ok(deals)
}

#[cfg(test)]
mod tests;
