//! CheapShark official storefronts, GMG curated index, and deal search.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use super::{CatalogPrice, CatalogProduct, DealStore, Money, dedupe, format_money, user_agent};
use crate::util;

const CHEAPSHARK_STORES_URL: &str = "https://www.cheapshark.com/api/1.0/stores";
const CHEAPSHARK_DEALS_URL: &str = "https://www.cheapshark.com/api/1.0/deals";
const STORES_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);
const GMG_CURATED_TTL: Duration = Duration::from_secs(6 * 3600);
const CHEAPSHARK_OFFICIAL_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheapSharkStoreInfo {
    #[serde(rename = "storeID", default)]
    store_id: String,
    #[serde(default)]
    store_name: String,
    #[serde(default)]
    is_active: u8,
}

async fn cheapshark_stores() -> Result<HashMap<String, String>> {
    let cache = util::cache_dir("discounts").join("cheapshark-stores.json");
    if let Some(hit) = util::cache_read::<HashMap<String, String>>(&cache, STORES_CACHE_TTL).await {
        return Ok(hit);
    }
    let list: Vec<CheapSharkStoreInfo> = irori_core::http::client()
        .get(CHEAPSHARK_STORES_URL)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let map: HashMap<String, String> = list
        .into_iter()
        .filter(|s| s.is_active == 1 && !s.store_id.is_empty() && !s.store_name.is_empty())
        .map(|s| (s.store_id, s.store_name))
        .collect();
    if let Err(e) = util::cache_write(&cache, &map).await {
        tracing::debug!("caching CheapShark stores: {e}");
    }
    Ok(map)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheapSharkDeal {
    #[serde(default)]
    title: String,
    #[serde(rename = "dealID", default)]
    deal_id: String,
    #[serde(rename = "storeID", default)]
    store_id: String,
    #[serde(default)]
    sale_price: String,
    #[serde(default)]
    normal_price: String,
    #[serde(default)]
    savings: String,
    #[serde(rename = "steamAppID", default)]
    steam_app_id: Option<String>,
    #[serde(default)]
    deal_rating: Option<String>,
    #[serde(default)]
    thumb: Option<String>,
}

fn map_cheapshark_store(
    store_id: &str,
    stores: &HashMap<String, String>,
) -> (DealStore, Option<String>) {
    match store_id {
        "1" => (DealStore::Steam, None),
        "3" => (DealStore::Gmg, None),
        "7" => (DealStore::Gog, None),
        "11" => (DealStore::Humble, None),
        "13" => (DealStore::Other, Some("Ubisoft Store".to_string())),
        "15" => (DealStore::Fanatical, None),
        "25" => (DealStore::Epic, None),
        other => (
            DealStore::Other,
            Some(
                stores
                    .get(other)
                    .cloned()
                    .unwrap_or_else(|| "Official store".to_string()),
            ),
        ),
    }
}

/// Parse CheapShark `/api/1.0/deals` response into `CatalogProduct` items.
pub fn parse_cheapshark_deals(
    bytes: &[u8],
    stores: &HashMap<String, String>,
) -> Result<Vec<CatalogProduct>> {
    let items: Vec<CheapSharkDeal> =
        serde_json::from_slice(bytes).context("parsing CheapShark deals")?;
    let mut out = Vec::new();
    for item in items {
        if item.title.trim().is_empty() || item.deal_id.trim().is_empty() {
            continue;
        }
        let Ok(sale) = item.sale_price.trim().parse::<f64>() else {
            continue;
        };
        let normal = item.normal_price.trim().parse::<f64>().unwrap_or(sale);
        let pct = item
            .savings
            .trim()
            .parse::<f64>()
            .map(|v| v.round().clamp(0.0, 100.0) as u32)
            .unwrap_or(0);
        let (store, store_name) = map_cheapshark_store(&item.store_id, stores);
        let steam_app_id = item
            .steam_app_id
            .filter(|id| !id.trim().is_empty() && id.chars().all(|c| c.is_ascii_digit()));
        let cover = steam_app_id
            .as_ref()
            .map(|id| {
                format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg")
            })
            .or(item.thumb);
        out.push(CatalogProduct {
            id: format!("cs-{}", item.deal_id),
            title: item.title,
            store,
            store_name,
            steam_app_id,
            deal_rating: item.deal_rating.and_then(|r| r.trim().parse::<f32>().ok()),
            cover_horizontal: cover,
            price: CatalogPrice {
                r#final: format_money(sale, "USD"),
                base: if normal > sale {
                    format_money(normal, "USD")
                } else {
                    String::new()
                },
                discount: if pct > 0 {
                    format!("-{pct}%")
                } else {
                    String::new()
                },
                final_money: Some(Money {
                    amount: format!("{sale:.2}"),
                    currency: "USD".into(),
                }),
                base_money: (normal > sale).then(|| Money {
                    amount: format!("{normal:.2}"),
                    currency: "USD".into(),
                }),
            },
            product_type: "game".into(),
            store_link: format!(
                "https://www.cheapshark.com/redirect?dealID={}",
                util::encode_component(&item.deal_id)
            ),
            ..Default::default()
        });
    }
    Ok(dedupe(out))
}

/// Curated store entry derived from CheapShark rankings for a title.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CuratedEntry {
    pub score: f32,
    pub steam_app_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheapSharkCuratedDeal {
    #[serde(default)]
    title: String,
    #[serde(rename = "steamAppID", default)]
    steam_app_id: Option<String>,
    #[serde(default)]
    metacritic_score: serde_json::Value,
    #[serde(default)]
    steam_rating_percent: serde_json::Value,
    #[serde(default)]
    steam_rating_count: serde_json::Value,
    #[serde(default)]
    deal_rating: serde_json::Value,
}

fn json_as_f32(v: &serde_json::Value) -> f32 {
    match v {
        serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0) as f32,
        serde_json::Value::String(s) => s.trim().parse::<f32>().unwrap_or(0.0),
        _ => 0.0,
    }
}

async fn fetch_gmg_curated_sort(sort_by: &str) -> Result<Vec<CheapSharkCuratedDeal>> {
    let url = format!(
        "{CHEAPSHARK_DEALS_URL}?storeID=3&onSale=1&steamRating=70&pageSize=60&sortBy={sort_by}"
    );
    let resp = irori_core::http::client()
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.json().await?)
}

/// Curated index of popular/highly-rated GMG deals from CheapShark (`storeID=3`),
/// cached on disk and resilient to upstream errors.
pub(crate) async fn gmg_curated_index() -> HashMap<String, CuratedEntry> {
    let cache = util::cache_dir("discounts").join("gmg-curated-index.json");
    if let Some(hit) =
        util::cache_read::<HashMap<String, CuratedEntry>>(&cache, GMG_CURATED_TTL).await
    {
        return hit;
    }
    let (mc, rev, dr) = futures::join!(
        fetch_gmg_curated_sort("Metacritic"),
        fetch_gmg_curated_sort("Reviews"),
        fetch_gmg_curated_sort("DealRating"),
    );
    let mut index: HashMap<String, CuratedEntry> = HashMap::new();
    for res in [mc, rev, dr] {
        let Ok(list) = res else { continue };
        for item in list {
            let key = irori_core::sort_key(&item.title);
            if key.is_empty() {
                continue;
            }
            let metacritic = json_as_f32(&item.metacritic_score).max(0.0);
            let steam_pct = json_as_f32(&item.steam_rating_percent).max(0.0);
            let steam_cnt = json_as_f32(&item.steam_rating_count).max(0.0);
            let deal_rating = json_as_f32(&item.deal_rating).max(0.0);
            let score = metacritic * 3.0
                + steam_pct * 1.5
                + (steam_cnt + 1.0).ln() * 25.0
                + deal_rating * 10.0;
            let steam_id = item
                .steam_app_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "0" && s.chars().all(|c| c.is_ascii_digit()));
            index
                .entry(key)
                .and_modify(|e| {
                    if score > e.score {
                        e.score = score;
                    }
                    if e.steam_app_id.is_none() && steam_id.is_some() {
                        e.steam_app_id = steam_id.clone();
                    }
                })
                .or_insert(CuratedEntry {
                    score,
                    steam_app_id: steam_id,
                });
        }
    }
    if !index.is_empty()
        && let Err(e) = util::cache_write(&cache, &index).await
    {
        tracing::debug!("caching GMG curated index: {e}");
    }
    index
}

async fn fetch_cheapshark_store_batch(
    store_ids: &[&str],
    page_size: usize,
    stores: &HashMap<String, String>,
) -> Result<Vec<CatalogProduct>> {
    if store_ids.is_empty() {
        return Ok(Vec::new());
    }
    let joined = store_ids.join(",");
    let cache = util::cache_dir("discounts").join(format!(
        "cheapshark-official-{}.json",
        irori_core::paths::sanitize(&joined)
    ));
    if let Some(hit) =
        util::cache_read::<Vec<CatalogProduct>>(&cache, CHEAPSHARK_OFFICIAL_TTL).await
    {
        return Ok(hit);
    }
    let url = format!(
        "{CHEAPSHARK_DEALS_URL}?storeID={joined}&onSale=1&lowerPrice=2&pageSize={page_size}&sortBy=Metacritic"
    );
    let bytes = irori_core::http::client()
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    // Skip $0.00 giveaways (already shown on Free to claim) and entries without cover art.
    let deals: Vec<CatalogProduct> = parse_cheapshark_deals(&bytes, stores)?
        .into_iter()
        .filter(|p| {
            p.cover_horizontal
                .as_deref()
                .is_some_and(|u| !u.trim().is_empty())
                && p.price
                    .final_money
                    .as_ref()
                    .is_none_or(|m| m.amount.trim() != "0.00")
        })
        .collect();
    if let Err(e) = util::cache_write(&cache, &deals).await {
        tracing::debug!("caching CheapShark official deals ({joined}): {e}");
    }
    Ok(deals)
}

/// Curated official-storefront deals from CheapShark (USD) for the given
/// CheapShark `storeID`s, cached per store group on disk.
///
/// Epic (`25`) and Fanatical (`15`) are fetched in dedicated batches so they
/// always have rich catalogs; secondary official stores are batched together.
pub async fn cheapshark_official_deals(store_ids: &[&str]) -> Result<Vec<CatalogProduct>> {
    if store_ids.is_empty() {
        return Ok(Vec::new());
    }
    let stores = cheapshark_stores().await.unwrap_or_default();
    let mut secondary: Vec<&str> = store_ids
        .iter()
        .copied()
        .filter(|&id| id != "25" && id != "15")
        .collect();
    secondary.sort_unstable();
    secondary.dedup();
    let (epic_res, fanatical_res, sec_res) = futures::join!(
        fetch_cheapshark_store_batch(
            if store_ids.contains(&"25") {
                &["25"]
            } else {
                &[]
            },
            36,
            &stores
        ),
        fetch_cheapshark_store_batch(
            if store_ids.contains(&"15") {
                &["15"]
            } else {
                &[]
            },
            36,
            &stores
        ),
        fetch_cheapshark_store_batch(&secondary, 48, &stores),
    );
    let mut out = Vec::new();
    let mut first_err = None;
    for res in [epic_res, fanatical_res, sec_res] {
        match res {
            Ok(list) => out.extend(list),
            Err(e) => {
                tracing::warn!("CheapShark official deals batch failed: {e:#}");
                first_err.get_or_insert(e);
            }
        }
    }
    if out.is_empty()
        && let Some(err) = first_err
    {
        return Err(err);
    }
    Ok(dedupe(out))
}

/// Live search across ~30 official storefronts on CheapShark (USD).
pub async fn cheapshark_search(query: &str) -> Result<Vec<CatalogProduct>> {
    let (stores, resp) = futures::join!(
        cheapshark_stores(),
        irori_core::http::client()
            .get(format!(
                "{CHEAPSHARK_DEALS_URL}?title={}&pageSize=24&sortBy=Deal%20Rating",
                util::encode_component(query.trim())
            ))
            .header(reqwest::header::USER_AGENT, user_agent())
            .timeout(Duration::from_secs(12))
            .send()
    );
    let stores = stores.unwrap_or_default();
    let bytes = resp?.error_for_status()?.bytes().await?;
    parse_cheapshark_deals(&bytes, &stores)
}
