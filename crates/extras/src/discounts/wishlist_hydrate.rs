//! Hydrate Steam wishlist entries that are not currently present in the
//! regional ITAD top deals feed (regular price or upcoming releases) via
//! Steam's public `appdetails` endpoint with a 1-hour disk cache.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{
    CatalogPrice, CatalogProduct, DealStore, DealsRegion, Money, format_money, user_agent,
};
use crate::util;

const STEAM_APPDETAILS_URL: &str = "https://store.steampowered.com/api/appdetails";
const HYDRATE_CACHE_TTL: Duration = Duration::from_secs(3600);
const TIMEOUT: Duration = Duration::from_secs(12);
const BATCH_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HydratedSteamApp {
    pub app_id: String,
    pub title: String,
    pub image_url: Option<String>,
    pub coming_soon: bool,
    pub is_free: bool,
    pub currency: Option<String>,
    pub initial_cents: Option<u64>,
    pub final_cents: Option<u64>,
    pub discount_percent: u8,
    pub final_formatted: Option<String>,
    pub initial_formatted: Option<String>,
}

#[derive(Deserialize)]
struct AppDetailsEnvelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Option<AppDetailsData>,
}

#[derive(Deserialize)]
struct AppDetailsData {
    #[serde(default)]
    name: String,
    #[serde(default)]
    header_image: Option<String>,
    #[serde(default)]
    is_free: bool,
    #[serde(default)]
    release_date: Option<AppReleaseDate>,
    #[serde(default)]
    price_overview: Option<AppPriceOverview>,
}

#[derive(Deserialize)]
struct AppReleaseDate {
    #[serde(default)]
    coming_soon: bool,
}

#[derive(Deserialize)]
struct AppPriceOverview {
    #[serde(default)]
    currency: String,
    #[serde(default)]
    initial: u64,
    #[serde(default)]
    r#final: u64,
    #[serde(default)]
    discount_percent: u32,
    #[serde(default)]
    initial_formatted: String,
    #[serde(default)]
    final_formatted: String,
}

pub(crate) fn parse_single_appdetails(app_id: &str, bytes: &[u8]) -> Option<HydratedSteamApp> {
    let map: HashMap<String, AppDetailsEnvelope> = serde_json::from_slice(bytes).ok()?;
    let env = map.get(app_id)?;
    if !env.success {
        return None;
    }
    let data = env.data.as_ref()?;
    let title = data.name.trim();
    if title.is_empty() {
        return None;
    }
    let image_url = data
        .header_image
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .map(str::to_owned)
        .or_else(|| {
            Some(format!(
                "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg"
            ))
        });
    let coming_soon = data.release_date.as_ref().is_some_and(|r| r.coming_soon);
    let (
        currency,
        initial_cents,
        final_cents,
        discount_percent,
        initial_formatted,
        final_formatted,
    ) = match &data.price_overview {
        Some(p) => (
            (!p.currency.trim().is_empty()).then(|| p.currency.trim().to_uppercase()),
            (p.initial > 0).then_some(p.initial),
            Some(p.r#final),
            p.discount_percent.min(100) as u8,
            (!p.initial_formatted.trim().is_empty())
                .then(|| p.initial_formatted.trim().to_string()),
            (!p.final_formatted.trim().is_empty()).then(|| p.final_formatted.trim().to_string()),
        ),
        None => (None, None, None, 0, None, None),
    };
    Some(HydratedSteamApp {
        app_id: app_id.to_string(),
        title: title.to_string(),
        image_url,
        coming_soon,
        is_free: data.is_free,
        currency,
        initial_cents,
        final_cents,
        discount_percent,
        final_formatted,
        initial_formatted,
    })
}

/// Convert a hydrated Steam wishlist item into a [`CatalogProduct`] so it can
/// be rendered in the Deals Wishlist grid, inspected in the comparison panel,
/// and evaluated by background price alerts.
pub fn hydrated_steam_to_catalog(app: &HydratedSteamApp, region: &DealsRegion) -> CatalogProduct {
    let cur = app
        .currency
        .as_deref()
        .unwrap_or(region.currency_code)
        .to_string();
    let has_discount = app.discount_percent > 0
        && match (app.initial_cents, app.final_cents) {
            (Some(init), Some(fin)) => init > fin,
            _ => false,
        };
    let final_money = app.final_cents.map(|c| Money {
        amount: format!("{:.2}", c as f64 / 100.0),
        currency: cur.clone(),
    });
    let base_money = has_discount
        .then_some(app.initial_cents)
        .flatten()
        .map(|c| Money {
            amount: format!("{:.2}", c as f64 / 100.0),
            currency: cur.clone(),
        });
    let final_str = if let Some(f) = &app.final_formatted {
        f.clone()
    } else if let Some(c) = app.final_cents {
        format_money(c as f64 / 100.0, &cur)
    } else {
        String::new()
    };
    let base_str = if !has_discount {
        String::new()
    } else if let Some(b) = &app.initial_formatted {
        b.clone()
    } else if let Some(c) = app.initial_cents {
        format_money(c as f64 / 100.0, &cur)
    } else {
        String::new()
    };
    let discount = if app.discount_percent > 0 {
        format!("-{}%", app.discount_percent)
    } else {
        String::new()
    };
    // Tag the product_type so the Wishlist grid can display a subtle badge
    // ("Coming soon" / "Regular price") for items without an active ITAD deal.
    let product_type = if app.coming_soon && app.final_cents.is_none() {
        "wishlist_upcoming".to_string()
    } else if app.discount_percent == 0 {
        "wishlist_regular".to_string()
    } else {
        "game".to_string()
    };

    CatalogProduct {
        id: format!("steam-wl-{}", app.app_id),
        title: app.title.clone(),
        cover_horizontal: app.image_url.clone(),
        cover_vertical: app.image_url.clone(),
        store_link: format!("https://store.steampowered.com/app/{}/", app.app_id),
        price: CatalogPrice {
            r#final: final_str,
            base: base_str,
            discount,
            final_money,
            base_money,
        },
        product_type,
        store: DealStore::Steam,
        store_name: Some("Steam".to_string()),
        steam_app_id: Some(app.app_id.clone()),
        ..Default::default()
    }
}

async fn fetch_one_app(app_id: String, country: String) -> Option<HydratedSteamApp> {
    let url = format!(
        "{STEAM_APPDETAILS_URL}?appids={}&cc={}&l=english",
        util::encode_component(&app_id),
        util::encode_component(&country),
    );
    let resp = irori_core_io::http::client()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    parse_single_appdetails(&app_id, &bytes)
}

/// Fetch regional Steam metadata and prices for `app_ids` (cached per region
/// for 1 hour so repeated refreshes cost zero network).
pub async fn hydrate_steam_wishlist_apps(
    app_ids: &[String],
    region: &DealsRegion,
) -> Vec<CatalogProduct> {
    use futures::stream::{self, StreamExt as _};

    let mut unique: Vec<String> = app_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .collect();
    unique.sort();
    unique.dedup();
    if unique.is_empty() {
        return Vec::new();
    }

    let cache_path =
        util::cache_dir("discounts").join(format!("steam-wishlist-{}.json", region.code));
    let mut cached: BTreeMap<String, HydratedSteamApp> =
        util::cache_read(&cache_path, HYDRATE_CACHE_TTL)
            .await
            .unwrap_or_default();

    let missing: Vec<String> = unique
        .iter()
        .filter(|id| !cached.contains_key(*id))
        .cloned()
        .collect();

    if !missing.is_empty() {
        let country = region.store_country.to_string();
        let fetched: Vec<HydratedSteamApp> = stream::iter(missing.into_iter().map(|id| {
            let cc = country.clone();
            async move { fetch_one_app(id, cc).await }
        }))
        .buffer_unordered(BATCH_CONCURRENCY)
        .filter_map(|x| async move { x })
        .collect()
        .await;
        if !fetched.is_empty() {
            for app in fetched {
                cached.insert(app.app_id.clone(), app);
            }
            if let Err(e) = util::cache_write(&cache_path, &cached).await {
                tracing::debug!("caching hydrated Steam wishlist apps: {e}");
            }
        }
    }

    unique
        .iter()
        .filter_map(|id| cached.get(id))
        .filter(|app| has_displayable_price(app))
        .map(|app| hydrated_steam_to_catalog(app, region))
        .collect()
}

/// Only emit hydrated Steam wishlist entries that already carry a price;
/// unreleased "coming soon" games without a store price are hidden from Deals.
pub fn has_displayable_price(app: &HydratedSteamApp) -> bool {
    app.final_cents.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discounts::find_region;

    #[test]
    fn parses_regular_price_and_upcoming_steam_appdetails() {
        let br = find_region("BR").expect("BR region");
        let regular = br#"{
            "2358720": {
                "success": true,
                "data": {
                    "name": "Black Myth: Wukong",
                    "header_image": "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/2358720/header.jpg",
                    "is_free": false,
                    "release_date": { "coming_soon": false },
                    "price_overview": {
                        "currency": "BRL",
                        "initial": 22999,
                        "final": 22999,
                        "discount_percent": 0,
                        "initial_formatted": "",
                        "final_formatted": "R$ 229,99"
                    }
                }
            }
        }"#;
        let parsed = parse_single_appdetails("2358720", regular).expect("parsed");
        assert!(has_displayable_price(&parsed));
        let prod = hydrated_steam_to_catalog(&parsed, br);
        assert_eq!(prod.title, "Black Myth: Wukong");
        assert_eq!(prod.product_type, "wishlist_regular");
        assert_eq!(prod.price.r#final, "R$ 229,99");
        assert!(prod.price.base.is_empty());
        assert!(prod.price.base_money.is_none());
        assert_eq!(
            prod.price.final_money.as_ref().map(|m| m.amount.as_str()),
            Some("229.99")
        );

        let upcoming = br#"{
            "4115450": {
                "success": true,
                "data": {
                    "name": "Upcoming Game",
                    "is_free": false,
                    "release_date": { "coming_soon": true }
                }
            }
        }"#;
        let up = parse_single_appdetails("4115450", upcoming).expect("parsed upcoming");
        assert!(!has_displayable_price(&up));
        let up_prod = hydrated_steam_to_catalog(&up, br);
        assert_eq!(up_prod.product_type, "wishlist_upcoming");
        assert!(up_prod.price.final_money.is_none());
    }
}
