//! Optional opt-in BYOK IsThereAnyDeal (ITAD) v2 live search across all 14
//! official authorized storefronts (zero grey-market keyshops).
//!
//! Uses the user's existing `<config>/itad.json` API key when saved. Skipped
//! cleanly when no key is configured. Never logs the API key and strips URLs
//! from transport errors.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_extras::discounts::{
    CatalogPrice, CatalogProduct, DealStore, DealsRegion, Money, format_money,
};
use serde::Deserialize;

const ITAD_API_BASE: &str = "https://api.isthereanydeal.com";
const OFFICIAL_SHOPS_CSV: &str = "61,35,16,36,6,37,50,62,24,20,66,42,27,15";
const MAX_ITAD_BYTES: usize = 4 * 1024 * 1024;
const ITAD_TIMEOUT: Duration = Duration::from_secs(12);

fn user_agent() -> String {
    format!("Irori/{}", env!("CARGO_PKG_VERSION"))
}

fn map_official_shop(shop_id: u32, shop_name: &str) -> Option<(DealStore, Option<String>)> {
    Some(match shop_id {
        61 => (DealStore::Steam, None),
        35 => (DealStore::Gog, None),
        16 => (DealStore::Epic, None),
        36 => (DealStore::Gmg, None),
        6 => (DealStore::Fanatical, None),
        37 => (DealStore::Humble, None),
        50 => (DealStore::Other, Some("Nuuvem".into())),
        62 => (DealStore::Other, Some("Ubisoft Store".into())),
        24 => (DealStore::Other, Some("GamersGate".into())),
        20 => (DealStore::Other, Some("GameBillet".into())),
        66 => (DealStore::Other, Some("WinGameStore".into())),
        42 => (DealStore::Other, Some("IndieGala".into())),
        27 => (DealStore::Other, Some("Gamesplanet".into())),
        15 => (DealStore::Other, Some("DreamGame".into())),
        _ => {
            let trimmed = shop_name.trim();
            if trimmed.is_empty() {
                return None;
            }
            (DealStore::Other, Some(trimmed.to_string()))
        }
    })
}

#[derive(Deserialize)]
struct SearchGameItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    assets: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct PriceGameEntry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    deals: Vec<PriceDeal>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PriceDeal {
    shop: Option<PriceShop>,
    price: Option<PriceAmount>,
    regular: Option<PriceAmount>,
    #[serde(default)]
    cut: u32,
    #[serde(default)]
    voucher: Option<String>,
    #[serde(default)]
    flag: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    drm: Vec<PriceDrm>,
    history_low: Option<PriceHistoryLow>,
}

#[derive(Deserialize)]
struct PriceShop {
    #[serde(default)]
    id: u32,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PriceAmount {
    amount_int: Option<u64>,
    amount: Option<f64>,
    #[serde(default)]
    currency: String,
}

impl PriceAmount {
    fn cents(&self) -> Option<u64> {
        self.amount_int.or_else(|| {
            self.amount
                .filter(|a| a.is_finite() && *a >= 0.0)
                .map(|a| (a * 100.0).round() as u64)
        })
    }
}

#[derive(Deserialize)]
struct PriceDrm {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct PriceHistoryLow {
    all: Option<PriceAmount>,
    y1: Option<PriceAmount>,
}

fn pick_cover(assets: Option<&HashMap<String, String>>, steam_id: Option<&str>) -> Option<String> {
    if let Some(map) = assets {
        for key in ["banner400", "banner600", "banner300", "boxart", "banner145"] {
            if let Some(url) = map.get(key)
                && url.starts_with("https://")
            {
                return Some(url.clone());
            }
        }
    }
    steam_id.map(|id| {
        format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg"
        )
    })
}

fn extract_steam_id_from_assets(assets: Option<&HashMap<String, String>>) -> Option<String> {
    let map = assets?;
    for url in map.values() {
        if let Some((_, rest)) = url.split_once("/steam/apps/") {
            let digits: String = rest
                .split('/')
                .next()
                .unwrap_or("")
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !digits.is_empty() {
                return Some(digits);
            }
        }
    }
    None
}

fn extract_steam_id_from_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("store.steampowered.com/app/")?;
    let digits: String = rest
        .split('/')
        .next()
        .unwrap_or("")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    (!digits.is_empty()).then_some(digits)
}

async fn read_capped_bytes(mut resp: reqwest::Response) -> Result<Vec<u8>> {
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_ITAD_BYTES as u64)
    {
        bail!("ITAD response exceeded {MAX_ITAD_BYTES} bytes");
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| anyhow::anyhow!("ITAD response truncated: {}", e.without_url()))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_ITAD_BYTES {
            bail!("ITAD response exceeded {MAX_ITAD_BYTES} bytes");
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Live multi-store search via ITAD API v2 using the user's opt-in BYOK key.
pub(crate) async fn itad_byok_search(
    query: &str,
    region: &DealsRegion,
    api_key: &str,
) -> Result<Vec<CatalogProduct>> {
    itad_byok_search_with_base(ITAD_API_BASE, query, region, api_key).await
}

/// Testable variant of [`itad_byok_search`] accepting a custom base URL.
pub(crate) async fn itad_byok_search_with_base(
    base: &str,
    query: &str,
    region: &DealsRegion,
    api_key: &str,
) -> Result<Vec<CatalogProduct>> {
    let key = api_key.trim();
    let q = query.trim();
    if key.is_empty() || q.is_empty() {
        return Ok(Vec::new());
    }
    let base = base.trim_end_matches('/');
    let encoded_q: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let search_url = format!("{base}/games/search/v1?title={encoded_q}&results=12");
    let client = irori_core_io::http::client();
    let search_resp = client
        .get(&search_url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .header("ITAD-API-Key", key)
        .timeout(ITAD_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("ITAD search failed: {}", e.without_url()))?;
    if !search_resp.status().is_success() {
        bail!(
            "ITAD search returned HTTP {}",
            search_resp.status().as_u16()
        );
    }
    let search_bytes = read_capped_bytes(search_resp).await?;
    let games: Vec<SearchGameItem> =
        serde_json::from_slice(&search_bytes).context("parsing ITAD search results")?;
    let mut by_id: HashMap<String, SearchGameItem> = HashMap::new();
    let mut ids = Vec::new();
    for g in games {
        if g.id.trim().is_empty() || g.title.trim().is_empty() {
            continue;
        }
        let id = g.id.clone();
        if let std::collections::hash_map::Entry::Vacant(slot) = by_id.entry(id.clone()) {
            ids.push(id);
            slot.insert(g);
        }
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let encoded_cc: String =
        url::form_urlencoded::byte_serialize(region.store_country.as_bytes()).collect();
    let prices_url = format!(
        "{base}/games/prices/v3?country={encoded_cc}&shops={OFFICIAL_SHOPS_CSV}&vouchers=true"
    );
    let prices_resp = client
        .post(&prices_url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .header("ITAD-API-Key", key)
        .json(&ids)
        .timeout(ITAD_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("ITAD prices failed: {}", e.without_url()))?;
    if !prices_resp.status().is_success() {
        bail!(
            "ITAD prices returned HTTP {}",
            prices_resp.status().as_u16()
        );
    }
    let prices_bytes = read_capped_bytes(prices_resp).await?;
    let priced: Vec<PriceGameEntry> =
        serde_json::from_slice(&prices_bytes).context("parsing ITAD prices results")?;

    let mut out = Vec::new();
    for entry in priced {
        let Some(meta) = by_id.get(&entry.id) else {
            continue;
        };
        let is_dlc = meta
            .kind
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("dlc"));
        let asset_steam = extract_steam_id_from_assets(meta.assets.as_ref());
        for deal in entry.deals {
            if !deal.url.starts_with("https://") {
                continue;
            }
            let Some(shop) = deal.shop else { continue };
            let Some((store, store_name)) = map_official_shop(shop.id, &shop.name) else {
                continue;
            };
            let Some(price_obj) = deal.price else {
                continue;
            };
            let Some(price_cents) = price_obj.cents() else {
                continue;
            };
            let base_cents = deal
                .regular
                .as_ref()
                .and_then(PriceAmount::cents)
                .unwrap_or(price_cents);
            let currency = if price_obj.currency.trim().is_empty() {
                region.currency_code.to_uppercase()
            } else {
                price_obj.currency.trim().to_ascii_uppercase()
            };
            let final_amt = price_cents as f64 / 100.0;
            let base_amt = base_cents as f64 / 100.0;
            let low_cents = deal
                .history_low
                .as_ref()
                .and_then(|l| l.all.as_ref().or(l.y1.as_ref()))
                .and_then(PriceAmount::cents);
            let is_low = deal
                .flag
                .as_deref()
                .is_some_and(|f| f.eq_ignore_ascii_case("H"))
                || low_cents.is_some_and(|l| l > 0 && price_cents <= l.saturating_add(1));
            let steam_app_id = asset_steam
                .clone()
                .or_else(|| extract_steam_id_from_url(&deal.url));
            let cover = pick_cover(meta.assets.as_ref(), steam_app_id.as_deref());
            let drm_label = deal
                .drm
                .first()
                .map(|d| d.name.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let voucher = deal
                .voucher
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let is_free = price_cents == 0;
            out.push(CatalogProduct {
                id: format!("itad-live-{}-{}", entry.id, shop.id),
                title: meta.title.clone(),
                store,
                store_name,
                steam_app_id,
                cover_horizontal: cover,
                price: CatalogPrice {
                    r#final: if is_free {
                        String::new()
                    } else {
                        format_money(final_amt, &currency)
                    },
                    base: if base_cents > price_cents {
                        format_money(base_amt, &currency)
                    } else {
                        String::new()
                    },
                    discount: if deal.cut > 0 {
                        format!("-{}%", deal.cut)
                    } else {
                        String::new()
                    },
                    final_money: Some(Money {
                        amount: format!("{final_amt:.2}"),
                        currency: currency.clone(),
                    }),
                    base_money: (base_cents > price_cents).then(|| Money {
                        amount: format!("{base_amt:.2}"),
                        currency,
                    }),
                },
                product_type: if is_dlc { "dlc".into() } else { "game".into() },
                store_link: deal.url,
                itad_id: Some(entry.id.clone()),
                is_dlc,
                drm_label,
                voucher,
                historical_low_cents: low_cents,
                is_historical_low: is_low,
                is_free,
                ..Default::default()
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_extras::discounts::resolve_region;
    use irori_test_server::{Resp, TestServer};
    use serde_json::json;

    #[tokio::test]
    async fn queries_itad_search_and_prices_with_byok_header() {
        let server = TestServer::start(|req| {
            if req.header("itad-api-key") != Some("MY-KEY") {
                return Resp::status(401);
            }
            if req.path.starts_with("/games/search/v1?title=Hades") {
                Resp::json(json!([{
                    "id": "uuid-hades",
                    "title": "Hades",
                    "type": "game",
                    "assets": {"banner400": "https://assets.isthereanydeal.com/hades/banner400.jpg"}
                }]))
            } else if req.method == "POST" && req.path.starts_with("/games/prices/v3?country=US") {
                Resp::json(json!([{
                    "id": "uuid-hades",
                    "deals": [
                        {
                            "shop": {"id": 16, "name": "Epic Game Store"},
                            "price": {"amountInt": 999, "currency": "USD"},
                            "regular": {"amountInt": 2499, "currency": "USD"},
                            "cut": 60,
                            "url": "https://itad.link/epic-hades",
                            "flag": "H",
                            "historyLow": {"all": {"amountInt": 999, "currency": "USD"}}
                        },
                        {
                            "shop": {"id": 50, "name": "Nuuvem"},
                            "price": {"amountInt": 1099, "currency": "USD"},
                            "regular": {"amountInt": 2499, "currency": "USD"},
                            "cut": 56,
                            "voucher": "NUUVEM10",
                            "url": "https://itad.link/nuuvem-hades"
                        }
                    ]
                }]))
            } else {
                Resp::status(404)
            }
        });
        let us = resolve_region("US", None);
        let hits = itad_byok_search_with_base(&server.base(), "Hades", us, "MY-KEY")
            .await
            .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].store, DealStore::Epic);
        assert!(hits[0].is_historical_low);
        assert_eq!(hits[0].price.r#final, "$9.99");
        assert_eq!(hits[1].store, DealStore::Other);
        assert_eq!(hits[1].store_name.as_deref(), Some("Nuuvem"));
        assert_eq!(hits[1].voucher.as_deref(), Some("NUUVEM10"));
    }
}
