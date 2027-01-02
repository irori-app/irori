//! IsThereAnyDeal (ITAD) v2 static regional feeds (`deals-feed` branch) and
//! optional user-supplied BYOK API v2 lookups for on-demand price history.
//!
//! Compliance: all store/affiliate URLs returned by ITAD are preserved verbatim
//! and only official authorized storefronts are queried (zero keyshops).
//! Security: personal `ITAD-API-Key` headers are never logged.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{
    CatalogPrice, CatalogProduct, DealStore, DealsRegion, FreeGame, FreeStore, Money, format_money,
    user_agent,
};
use crate::util;

const FEED_BASE_URL: &str = "https://raw.githubusercontent.com/irori-app/irori/deals-feed";
const ITAD_API_BASE: &str = "https://api.isthereanydeal.com";
pub(super) const OFFICIAL_SHOP_IDS_CSV: &str = "61,35,16,36,6,37,50,62,24,20,66,42,27,15";
const FEED_CACHE_TTL: Duration = Duration::from_secs(3600);
const MAX_FEED_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Single monthly minimum-price point in a 12-month price history chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceHistoryPoint {
    pub month: String,
    pub year: i32,
    pub price_cents: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItadOffer {
    pub shop_id: u32,
    pub store_key: String,
    pub shop_name: String,
    pub price_cents: u64,
    pub base_cents: u64,
    pub cut: u32,
    pub currency: String,
    #[serde(default)]
    pub voucher: Option<String>,
    #[serde(default)]
    pub drm: Option<String>,
    pub url: String,
    #[serde(default)]
    pub is_historical_low: bool,
    #[serde(default)]
    pub historical_low_cents: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItadDealEntry {
    pub id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub is_dlc: bool,
    #[serde(default)]
    pub steam_app_id: Option<String>,
    #[serde(default)]
    pub steam_review_pct: Option<u8>,
    #[serde(default)]
    pub steam_review_count: Option<u32>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub offers: Vec<ItadOffer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItadDealsFeed {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub deals: Vec<ItadDealEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItadHistoryFeed {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub series: HashMap<String, Vec<PriceHistoryPoint>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DealBundle {
    pub id: String,
    pub title: String,
    pub store: String,
    pub url: String,
    #[serde(default)]
    pub min_price_cents: Option<u64>,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub ends_at: Option<String>,
    #[serde(default)]
    pub games: Vec<String>,
    #[serde(default)]
    pub total_games: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct BundlesFeedEnvelope {
    #[serde(default)]
    bundles: Vec<DealBundle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItadGiveaway {
    pub id: String,
    pub title: String,
    pub store: String,
    pub claim_url: String,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub ends_at: Option<String>,
    #[serde(default)]
    pub count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GiveawaysFeedEnvelope {
    #[serde(default)]
    giveaways: Vec<ItadGiveaway>,
}

fn map_store_key(store_key: &str, shop_name: &str) -> (DealStore, Option<String>) {
    match store_key {
        "steam" => (DealStore::Steam, None),
        "gog" => (DealStore::Gog, None),
        "epic" => (DealStore::Epic, None),
        "gmg" => (DealStore::Gmg, None),
        "fanatical" => (DealStore::Fanatical, None),
        "humble" => (DealStore::Humble, None),
        _ => (DealStore::Other, Some(shop_name.to_string())),
    }
}

fn map_free_store(store: &str) -> Option<FreeStore> {
    match store.trim().to_ascii_lowercase().as_str() {
        "epic" => Some(FreeStore::Epic),
        "steam" => Some(FreeStore::Steam),
        "gog" => Some(FreeStore::Gog),
        "itch" => Some(FreeStore::Itch),
        "prime" => Some(FreeStore::Prime),
        _ => None,
    }
}

/// Convert an [`ItadDealsFeed`] into [`CatalogProduct`] entries (one per
/// `(game, store_offer)` so cross-store deduplication groups every offer).
pub fn itad_deals_to_catalog(feed: &ItadDealsFeed) -> Vec<CatalogProduct> {
    let mut out = Vec::new();
    for entry in &feed.deals {
        if entry.title.trim().is_empty() {
            continue;
        }
        for offer in &entry.offers {
            if !offer.url.starts_with("https://") {
                continue;
            }
            let (store, store_name) = map_store_key(&offer.store_key, &offer.shop_name);
            let currency = if offer.currency.trim().is_empty() {
                feed.currency.to_uppercase()
            } else {
                offer.currency.to_uppercase()
            };
            let final_amt = offer.price_cents as f64 / 100.0;
            let base_amt = offer.base_cents as f64 / 100.0;
            let discount = if offer.cut > 0 {
                format!("-{}%", offer.cut)
            } else {
                String::new()
            };
            let base_str = if offer.base_cents > offer.price_cents {
                format_money(base_amt, &currency)
            } else {
                String::new()
            };
            let cover = entry.image_url.clone().or_else(|| {
                entry.steam_app_id.as_deref().map(|id| {
                    format!(
                        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg"
                    )
                })
            });
            out.push(CatalogProduct {
                id: format!("itad-{}-{}", entry.id, offer.store_key),
                title: entry.title.clone(),
                store,
                store_name,
                steam_app_id: entry.steam_app_id.clone(),
                deal_rating: None,
                cover_horizontal: cover,
                cover_vertical: None,
                price: CatalogPrice {
                    r#final: format_money(final_amt, &currency),
                    base: base_str,
                    discount,
                    final_money: Some(Money {
                        amount: format!("{final_amt:.2}"),
                        currency: currency.clone(),
                    }),
                    base_money: (offer.base_cents > offer.price_cents).then(|| Money {
                        amount: format!("{base_amt:.2}"),
                        currency,
                    }),
                },
                product_type: if entry.is_dlc {
                    "dlc".into()
                } else {
                    "game".into()
                },
                store_link: offer.url.clone(),
                itad_id: Some(entry.id.clone()),
                steam_review_pct: entry.steam_review_pct,
                steam_review_count: entry.steam_review_count,
                is_dlc: entry.is_dlc,
                drm_label: offer.drm.clone(),
                voucher: offer.voucher.clone(),
                historical_low_cents: offer.historical_low_cents,
                is_historical_low: offer.is_historical_low && offer.cut > 0,
                ..Default::default()
            });
        }
    }
    out
}

/// Convert active ITAD giveaways (including Prime Gaming) into [`FreeGame`] rows.
pub fn itad_giveaways_to_free_games(items: &[ItadGiveaway]) -> Vec<FreeGame> {
    let now = OffsetDateTime::now_utc();
    let mut out = Vec::new();
    for item in items {
        let Some(store) = map_free_store(&item.store) else {
            continue;
        };
        if item.title.trim().is_empty() || !item.claim_url.starts_with("https://") {
            continue;
        }
        if let Some(raw_end) = item.ends_at.as_deref()
            && let Ok(end_dt) = OffsetDateTime::parse(raw_end.trim(), &Rfc3339)
            && end_dt <= now
        {
            continue;
        }
        let steam_app_id = extract_steam_id_from_url(&item.claim_url);
        let image_url = item
            .image_url
            .clone()
            .filter(|u| u.starts_with("https://"))
            .or_else(|| {
                steam_app_id.as_deref().map(|id| {
                    format!(
                        "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg"
                    )
                })
            });
        out.push(FreeGame {
            id: item.id.clone(),
            title: item.title.clone(),
            store,
            image_url,
            claim_url: item.claim_url.clone(),
            original_price: None,
            ends_at: item.ends_at.clone(),
            upcoming: false,
            steam_app_id,
            from_gamerpower: false,
        });
    }
    out
}

fn extract_steam_id_from_url(url: &str) -> Option<String> {
    let rest = url.split("store.steampowered.com/app/").nth(1)?;
    let digits: String = rest
        .split('/')
        .next()?
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    (!digits.is_empty()).then_some(digits)
}

async fn fetch_feed_bytes(filename: &str) -> Result<Vec<u8>> {
    let url = format!("{FEED_BASE_URL}/{filename}");
    let resp = irori_core_io::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_FEED_BYTES as u64)
    {
        bail!("ITAD feed {filename} exceeded {MAX_FEED_BYTES} bytes");
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_FEED_BYTES {
        bail!("ITAD feed {filename} exceeded {MAX_FEED_BYTES} bytes");
    }
    Ok(bytes.to_vec())
}

pub async fn itad_deals_feed(region: &DealsRegion) -> Result<ItadDealsFeed> {
    let filename = format!("deals-{}.v1.json", region.code);
    let cache = util::cache_dir("discounts").join(&filename);
    if let Some(hit) = util::cache_read::<ItadDealsFeed>(&cache, FEED_CACHE_TTL).await {
        return Ok(hit);
    }
    let bytes = fetch_feed_bytes(&filename).await?;
    let feed: ItadDealsFeed = serde_json::from_slice(&bytes).context("parsing ITAD deals feed")?;
    if let Err(e) = util::cache_write(&cache, &feed).await {
        tracing::debug!("caching ITAD deals feed: {e}");
    }
    Ok(feed)
}

pub async fn itad_history_feed(region: &DealsRegion) -> Result<ItadHistoryFeed> {
    let filename = format!("history-{}.v1.json", region.code);
    let cache = util::cache_dir("discounts").join(&filename);
    if let Some(hit) = util::cache_read::<ItadHistoryFeed>(&cache, FEED_CACHE_TTL).await {
        return Ok(hit);
    }
    let bytes = fetch_feed_bytes(&filename).await?;
    let feed: ItadHistoryFeed =
        serde_json::from_slice(&bytes).context("parsing ITAD history feed")?;
    if let Err(e) = util::cache_write(&cache, &feed).await {
        tracing::debug!("caching ITAD history feed: {e}");
    }
    Ok(feed)
}

pub async fn itad_bundles_feed() -> Result<Vec<DealBundle>> {
    let filename = "bundles.v1.json";
    let cache = util::cache_dir("discounts").join(filename);
    if let Some(hit) = util::cache_read::<Vec<DealBundle>>(&cache, FEED_CACHE_TTL).await {
        return Ok(hit);
    }
    let bytes = fetch_feed_bytes(filename).await?;
    let env: BundlesFeedEnvelope =
        serde_json::from_slice(&bytes).context("parsing ITAD bundles feed")?;
    if let Err(e) = util::cache_write(&cache, &env.bundles).await {
        tracing::debug!("caching ITAD bundles feed: {e}");
    }
    Ok(env.bundles)
}

pub async fn itad_giveaways_feed() -> Result<Vec<ItadGiveaway>> {
    let filename = "giveaways.v1.json";
    let cache = util::cache_dir("discounts").join(filename);
    if let Some(hit) = util::cache_read::<Vec<ItadGiveaway>>(&cache, FEED_CACHE_TTL).await {
        return Ok(hit);
    }
    let bytes = fetch_feed_bytes(filename).await?;
    let env: GiveawaysFeedEnvelope =
        serde_json::from_slice(&bytes).context("parsing ITAD giveaways feed")?;
    if let Err(e) = util::cache_write(&cache, &env.giveaways).await {
        tracing::debug!("caching ITAD giveaways feed: {e}");
    }
    Ok(env.giveaways)
}

/// Public browse URL for IsThereAnyDeal attribution.
pub fn itad_browse_url() -> &'static str {
    "https://isthereanydeal.com/"
}

/// Search URL on IsThereAnyDeal for a game title.
pub fn itad_search_url(title: &str) -> String {
    format!(
        "https://isthereanydeal.com/search/?q={}",
        util::encode_component(title.trim())
    )
}

#[derive(Deserialize)]
struct RawHistoryEntry {
    #[serde(default)]
    timestamp: String,
    deal: Option<RawHistoryDeal>,
}

#[derive(Deserialize)]
struct RawHistoryDeal {
    price: Option<RawHistoryPrice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHistoryPrice {
    amount_int: Option<u64>,
    amount: Option<f64>,
    currency: Option<String>,
}

const MONTH_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Aggregate raw ITAD `/games/history/v2` records into up to 12 monthly points.
/// When `target_currency` is provided, prefers entries denominated in that
/// currency so USD entries never skew non-USD regional charts.
pub fn parse_itad_history_series(
    bytes: &[u8],
    now: OffsetDateTime,
    target_currency: Option<&str>,
) -> Result<Vec<PriceHistoryPoint>> {
    let raw: Vec<RawHistoryEntry> =
        serde_json::from_slice(bytes).context("parsing ITAD history API")?;
    let mut parsed: Vec<((i32, u8), u64, Option<String>)> = Vec::new();
    for entry in raw {
        let Ok(ts) = OffsetDateTime::parse(entry.timestamp.trim(), &Rfc3339) else {
            continue;
        };
        let Some(price) = entry.deal.and_then(|d| d.price) else {
            continue;
        };
        let Some(cents) = price.amount_int.or_else(|| {
            price
                .amount
                .filter(|a| a.is_finite() && *a >= 0.0)
                .map(|a| (a * 100.0).round() as u64)
        }) else {
            continue;
        };
        let cur = price
            .currency
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());
        parsed.push(((ts.year(), u8::from(ts.month())), cents, cur));
    }

    let wanted = target_currency
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty());
    let has_match = wanted
        .as_deref()
        .is_some_and(|w| parsed.iter().any(|(_, _, cur)| cur.as_deref() == Some(w)));

    let mut buckets: HashMap<(i32, u8), u64> = HashMap::new();
    for (key, cents, cur) in parsed {
        if has_match && cur.as_deref() != wanted.as_deref() {
            continue;
        }
        buckets
            .entry(key)
            .and_modify(|v| *v = (*v).min(cents))
            .or_insert(cents);
    }

    let mut months: Vec<(i32, u8)> = Vec::with_capacity(12);
    let (mut y, mut m) = (now.year(), u8::from(now.month()));
    for _ in 0..12 {
        months.push((y, m));
        if m == 1 {
            m = 12;
            y -= 1;
        } else {
            m -= 1;
        }
    }
    months.reverse();

    let mut points = Vec::with_capacity(12);
    let mut last_known: Option<u64> = None;
    for (year, month) in months {
        if let Some(&cents) = buckets.get(&(year, month)) {
            last_known = Some(cents);
        }
        if let Some(cents) = last_known {
            let label = MONTH_ABBR
                .get(usize::from(month.saturating_sub(1)))
                .copied()
                .unwrap_or("?");
            points.push(PriceHistoryPoint {
                month: label.to_string(),
                year,
                price_cents: cents,
            });
        }
    }
    Ok(points)
}

/// Optional BYOK on-demand 12-month history lookup via ITAD API v2.
pub async fn itad_byok_history(
    itad_id: &str,
    region: &DealsRegion,
    api_key: &str,
) -> Result<Vec<PriceHistoryPoint>> {
    let key = api_key.trim();
    if key.is_empty() || itad_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    let cache = util::cache_dir("discounts").join(format!(
        "itad-hist-{}-{}.json",
        region.code,
        itad_id.trim()
    ));
    if let Some(hit) = util::cache_read::<Vec<PriceHistoryPoint>>(&cache, FEED_CACHE_TTL).await {
        return Ok(hit);
    }
    let now = OffsetDateTime::now_utc();
    let since = (now - time::Duration::days(365))
        .format(&Rfc3339)
        .unwrap_or_else(|_| "2025-01-01T00:00:00Z".into());
    let url = format!(
        "{ITAD_API_BASE}/games/history/v2?id={}&country={}&shops={OFFICIAL_SHOP_IDS_CSV}&since={}",
        util::encode_component(itad_id.trim()),
        util::encode_component(region.store_country),
        util::encode_component(&since),
    );
    let resp = irori_core_io::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .header("ITAD-API-Key", key)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("ITAD history request failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        bail!("ITAD history API returned HTTP {}", resp.status());
    }
    let bytes = resp.bytes().await?;
    let series = parse_itad_history_series(&bytes, now, Some(region.currency_code))?;
    if let Err(e) = util::cache_write(&cache, &series).await {
        tracing::debug!("caching ITAD BYOK history: {e}");
    }
    Ok(series)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_itad_deals_feed_preserving_urls_vouchers_and_historical_lows() {
        let feed = ItadDealsFeed {
            schema: 1,
            region: "BR".into(),
            currency: "BRL".into(),
            updated_at: "2026-12-14T18:00:00Z".into(),
            deals: vec![ItadDealEntry {
                id: "uuid-cp2077".into(),
                slug: "cyberpunk-2077".into(),
                title: "Cyberpunk 2077".into(),
                is_dlc: false,
                steam_app_id: Some("1091500".into()),
                steam_review_pct: Some(94),
                steam_review_count: Some(680_000),
                image_url: None,
                offers: vec![
                    ItadOffer {
                        shop_id: 35,
                        store_key: "gog".into(),
                        shop_name: "GOG".into(),
                        price_cents: 9990,
                        base_cents: 24990,
                        cut: 60,
                        currency: "BRL".into(),
                        voucher: None,
                        drm: Some("GOG · DRM-Free".into()),
                        url: "https://itad.link/gog-cp?aff=1".into(),
                        is_historical_low: true,
                        historical_low_cents: Some(9990),
                    },
                    ItadOffer {
                        shop_id: 36,
                        store_key: "gmg".into(),
                        shop_name: "GMG".into(),
                        price_cents: 10450,
                        base_cents: 24990,
                        cut: 58,
                        currency: "BRL".into(),
                        voucher: Some("CYBER10".into()),
                        drm: Some("Steam Key".into()),
                        url: "https://itad.link/gmg-cp?aff=1".into(),
                        is_historical_low: false,
                        historical_low_cents: Some(9990),
                    },
                ],
            }],
        };

        let products = itad_deals_to_catalog(&feed);
        assert_eq!(products.len(), 2);
        assert_eq!(products[0].store, DealStore::Gog);
        assert!(products[0].is_historical_low);
        assert_eq!(products[0].historical_low_cents, Some(9990));
        assert_eq!(products[0].store_link, "https://itad.link/gog-cp?aff=1");
        assert_eq!(products[1].voucher.as_deref(), Some("CYBER10"));
        assert_eq!(products[1].itad_id.as_deref(), Some("uuid-cp2077"));
    }

    #[test]
    fn parses_12_month_history_series() {
        let payload = br#"[
            {"timestamp":"2026-01-05T00:00:00Z","deal":{"price":{"amountInt":19990,"currency":"BRL"}}},
            {"timestamp":"2026-01-19T00:00:00Z","deal":{"price":{"amountInt":14990,"currency":"BRL"}}},
            {"timestamp":"2026-01-25T00:00:00Z","deal":{"price":{"amountInt":3599,"currency":"USD"}}},
            {"timestamp":"2026-12-10T00:00:00Z","deal":{"price":{"amountInt":9990,"currency":"BRL"}}}
        ]"#;
        let now = OffsetDateTime::parse("2026-12-14T18:00:00Z", &Rfc3339).expect("valid ts");
        let pts = parse_itad_history_series(payload, now, Some("BRL")).expect("parsed");
        assert_eq!(pts.len(), 12);
        assert_eq!(pts[0].month, "Jan");
        assert_eq!(pts[0].price_cents, 14990);
        assert_eq!(pts[11].month, "Dec");
        assert_eq!(pts[11].price_cents, 9990);
    }
}
