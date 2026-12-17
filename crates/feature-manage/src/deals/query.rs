//! Pure filtering, sorting, cross-store deduplication, store naming, and price
//! parsing helpers for the Stores -> Deals catalog.

use std::collections::{HashMap, HashSet};

use irori_core::sort_key;
use irori_extras::discounts::{self, CatalogProduct, DealStore, DealsRegion};
use irori_extras::wiki::ProtonDbTier;
use irori_services::deals_wishlist::{WishlistEntry, wishlist_matches_product};

use super::{DealSort, DealsScopeTab};

/// Canonical order and display labels for official storefronts in the Filters popover.
/// Only storefronts present in the active catalog are shown as filter chips.
pub(super) const CANONICAL_DEAL_STORES: &[(&str, &str)] = &[
    ("steam", "Steam"),
    ("gog", "GOG"),
    ("epic", "Epic"),
    ("nuuvem", "Nuuvem"),
    ("gmg", "GMG"),
    ("fanatical", "Fanatical"),
    ("humble", "Humble"),
    ("gamesplanet", "Gamesplanet"),
    ("gamersgate", "GamersGate"),
    ("gamebillet", "GameBillet"),
    ("ubisoft", "Ubisoft Store"),
    ("indiegala", "IndieGala"),
    ("dreamgame", "DreamGame"),
    ("wingamestore", "WinGameStore"),
    ("allyouplay", "AllYouPlay"),
];

/// Discount percentage from `"-70%"`.
pub(crate) fn discount_percent(p: &CatalogProduct) -> u32 {
    p.price
        .discount
        .trim()
        .trim_start_matches('-')
        .trim_end_matches('%')
        .trim()
        .parse()
        .unwrap_or(0)
}

fn final_amount(p: &CatalogProduct) -> f64 {
    p.price
        .final_money
        .as_ref()
        .and_then(|m| m.amount.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(f64::INFINITY)
}

pub(crate) fn is_owned_base_game(title: &str, owned: &HashSet<String>) -> bool {
    owned.contains(&sort_key(title))
}

pub(crate) fn has_divergent_currency(
    product: &CatalogProduct,
    region: &DealsRegion,
) -> Option<String> {
    let cur = product
        .price
        .final_money
        .as_ref()
        .map(|m| m.currency.as_str())
        .filter(|c| !c.is_empty())?;
    (!cur.eq_ignore_ascii_case(region.currency_code)).then(|| cur.to_uppercase())
}

pub(crate) fn deal_store_key(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Steam => "steam".into(),
        DealStore::Gog => "gog".into(),
        DealStore::Epic => "epic".into(),
        DealStore::Gmg => "gmg".into(),
        DealStore::Fanatical => "fanatical".into(),
        DealStore::Humble => "humble".into(),
        DealStore::Other => match custom_name
            .map(|n| n.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("uplay" | "ubisoft" | "ubisoft store") => "ubisoft".into(),
            Some("epic" | "epic games" | "epic games store") => "epic".into(),
            Some("greenmangaming" | "green man gaming" | "gmg") => "gmg".into(),
            Some("humble" | "humble bundle" | "humble store") => "humble".into(),
            Some("nuuvem") => "nuuvem".into(),
            Some(s) if !s.is_empty() => s.to_string(),
            _ => "other".into(),
        },
    }
}

pub(crate) fn is_deal_store_hidden(
    store: DealStore,
    custom_name: Option<&str>,
    hidden: &[String],
) -> bool {
    !hidden.is_empty() && store_key_hidden(hidden, &deal_store_key(store, custom_name))
}

pub(super) fn store_key_hidden(hidden: &[String], key: &str) -> bool {
    hidden.iter().any(|h| h.trim().eq_ignore_ascii_case(key))
}

pub(crate) fn display_money(money: Option<&discounts::Money>, fallback: &str) -> String {
    if let Some(m) = money
        && !m.currency.trim().is_empty()
        && let Ok(val) = m.amount.trim().parse::<f64>()
        && val.is_finite()
        && val >= 0.0
    {
        return discounts::format_money(val, &m.currency.trim().to_uppercase());
    }
    fallback.to_string()
}

pub(super) fn deal_effective_steam_id<'a>(
    p: &'a CatalogProduct,
    resolved: &'a HashMap<String, String>,
) -> Option<&'a str> {
    p.steam_app_id
        .as_deref()
        .or_else(|| resolved.get(&p.id).map(String::as_str))
}

fn product_is_dlc(p: &CatalogProduct) -> bool {
    p.is_dlc
        || p.product_type.eq_ignore_ascii_case("dlc")
        || p.product_type.eq_ignore_ascii_case("pack")
}

/// SteamDB-style Bayesian review rating combining positive percentage and total
/// review volume so critically acclaimed hits outrank 5-review 100% outliers.
pub(crate) fn bayesian_review_score(pct: Option<u8>, count: Option<u32>) -> f64 {
    let Some(pct) = pct else {
        return -1.0;
    };
    let ratio = f64::from(pct.min(100)) / 100.0;
    let total = f64::from(count.unwrap_or(25).max(1));
    ratio - (ratio - 0.5) * 2.0_f64.powf(-(total + 1.0).log10())
}

pub(crate) struct DealQuery<'a> {
    pub scope_tab: DealsScopeTab,
    pub selected_stores: &'a HashSet<String>,
    pub hidden_stores: &'a [String],
    pub sort: DealSort,
    pub query: &'a str,
    pub global_search_active: bool,
    pub hide_owned: bool,
    pub base_only: bool,
    pub historical_lows_only: bool,
    pub proton_only: bool,
    pub max_price_major: Option<u64>,
    pub region: &'static DealsRegion,
    pub owned: &'a HashSet<String>,
    pub wishlist: &'a [WishlistEntry],
    pub resolved_steam_ids: &'a HashMap<String, String>,
    pub protondb: &'a HashMap<String, ProtonDbTier>,
}

pub(crate) fn filter_and_sort_deals(
    products: &[CatalogProduct],
    filter: &DealQuery<'_>,
) -> Vec<usize> {
    let q = filter.query.trim().to_lowercase();
    let mut ix: Vec<usize> = products
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !is_deal_store_hidden(p.store, p.store_name.as_deref(), filter.hidden_stores)
        })
        .filter(|(_, p)| {
            filter.selected_stores.is_empty()
                || filter
                    .selected_stores
                    .contains(&deal_store_key(p.store, p.store_name.as_deref()))
        })
        .filter(|(_, p)| match filter.scope_tab {
            DealsScopeTab::Wishlist => {
                let eff = deal_effective_steam_id(p, filter.resolved_steam_ids);
                filter
                    .wishlist
                    .iter()
                    .any(|w| wishlist_matches_product(w, p, eff))
            }
            _ => true,
        })
        .filter(|(_, p)| !filter.historical_lows_only || p.is_historical_low)
        .filter(|(_, p)| {
            filter.global_search_active
                || q.is_empty()
                || p.title.to_lowercase().contains(&q)
                || p.voucher
                    .as_deref()
                    .is_some_and(|v| v.to_lowercase().contains(&q))
        })
        .filter(|(_, p)| !filter.hide_owned || !is_owned_base_game(&p.title, filter.owned))
        .filter(|(_, p)| !filter.base_only || !product_is_dlc(p))
        .filter(|(_, p)| {
            if !filter.proton_only {
                return true;
            }
            let Some(sid) = deal_effective_steam_id(p, filter.resolved_steam_ids) else {
                return false;
            };
            filter.protondb.get(sid).is_some_and(|t| {
                matches!(
                    t,
                    ProtonDbTier::Native | ProtonDbTier::Platinum | ProtonDbTier::Gold
                )
            })
        })
        .filter(|(_, p)| {
            let Some(cap) = filter.max_price_major else {
                return true;
            };
            has_divergent_currency(p, filter.region).is_none() && final_amount(p) <= cap as f64
        })
        .map(|(i, _)| i)
        .collect();

    match filter.sort {
        DealSort::Featured => {}
        DealSort::Discount => {
            ix.sort_by_key(|&i| std::cmp::Reverse(discount_percent(&products[i])));
        }
        DealSort::LowestPrice => {
            ix.sort_by(|&a, &b| {
                final_amount(&products[a])
                    .partial_cmp(&final_amount(&products[b]))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        DealSort::HighestPrice => {
            ix.sort_by(|&a, &b| {
                final_amount(&products[b])
                    .partial_cmp(&final_amount(&products[a]))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        DealSort::TopRated => {
            ix.sort_by(|&a, &b| {
                let sa = bayesian_review_score(
                    products[a].steam_review_pct,
                    products[a].steam_review_count,
                );
                let sb = bayesian_review_score(
                    products[b].steam_review_pct,
                    products[b].steam_review_count,
                );
                sb.partial_cmp(&sa)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        discount_percent(&products[b]).cmp(&discount_percent(&products[a]))
                    })
            });
        }
    }
    ix
}

/// Deduplicate cross-store offers for the same game when viewing all stores,
/// returning the kept product indices and a map from each kept product ID to
/// all matching store offers sorted best-first.
pub(super) fn dedupe_cross_store(
    products: &[CatalogProduct],
    indices: &[usize],
    resolved_steam_ids: &HashMap<String, String>,
    region: &'static DealsRegion,
) -> (Vec<usize>, HashMap<String, Vec<CatalogProduct>>) {
    let mut order: Vec<String> = Vec::with_capacity(indices.len());
    let mut groups: HashMap<String, Vec<usize>> = HashMap::with_capacity(indices.len());

    for &idx in indices {
        let p = &products[idx];
        let key = deal_effective_steam_id(p, resolved_steam_ids)
            .map(|id| format!("s:{id}"))
            .or_else(|| p.itad_id.as_deref().map(|id| format!("i:{id}")))
            .unwrap_or_else(|| format!("t:{}", sort_key(&p.title)));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(idx);
    }

    let mut kept = Vec::with_capacity(order.len());
    let mut offers_by_id: HashMap<String, Vec<CatalogProduct>> = HashMap::new();

    for key in order {
        let Some(mut group) = groups.remove(&key) else {
            continue;
        };
        if group.len() == 1 {
            kept.push(group[0]);
            continue;
        }
        group.sort_by(|&a, &b| {
            let pa = &products[a];
            let pb = &products[b];
            let div_a = has_divergent_currency(pa, region).is_some();
            let div_b = has_divergent_currency(pb, region).is_some();
            div_a
                .cmp(&div_b)
                .then_with(|| {
                    final_amount(pa)
                        .partial_cmp(&final_amount(pb))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| discount_percent(pb).cmp(&discount_percent(pa)))
                .then_with(|| pb.itad_id.is_some().cmp(&pa.itad_id.is_some()))
                .then_with(|| {
                    pb.steam_review_pct
                        .is_some()
                        .cmp(&pa.steam_review_pct.is_some())
                })
        });

        let mut seen_stores: HashSet<String> = HashSet::new();
        let mut unique_offers: Vec<CatalogProduct> = Vec::new();
        let mut best_review: Option<u8> = None;
        let mut best_review_count: Option<u32> = None;
        let mut best_steam_id: Option<String> = None;
        let mut best_itad_id: Option<String> = None;
        let mut any_low = false;
        for &i in &group {
            let p = &products[i];
            if best_review.is_none() {
                best_review = p.steam_review_pct;
            }
            if best_review_count.is_none() {
                best_review_count = p.steam_review_count;
            }
            if best_steam_id.is_none() {
                best_steam_id = p.steam_app_id.clone();
            }
            if best_itad_id.is_none() {
                best_itad_id = p.itad_id.clone();
            }
            if p.is_historical_low {
                any_low = true;
            }
            let sk = deal_store_key(p.store, p.store_name.as_deref());
            if seen_stores.insert(sk) {
                unique_offers.push(p.clone());
            }
        }
        let low_amount = unique_offers
            .iter()
            .find(|o| o.is_historical_low)
            .map(final_amount);
        if let Some(first) = unique_offers.first_mut() {
            if first.steam_review_pct.is_none() {
                first.steam_review_pct = best_review;
            }
            if first.steam_review_count.is_none() {
                first.steam_review_count = best_review_count;
            }
            if first.steam_app_id.is_none() {
                first.steam_app_id = best_steam_id;
            }
            if first.itad_id.is_none() {
                first.itad_id = best_itad_id;
            }
            if any_low && !first.is_historical_low {
                first.is_historical_low =
                    low_amount.is_some_and(|low| final_amount(first) <= low + 0.01);
            }
        }

        let primary_idx = group[0];
        let primary_id = products[primary_idx].id.clone();
        offers_by_id.insert(primary_id, unique_offers);
        kept.push(primary_idx);
    }

    (kept, offers_by_id)
}

pub(super) fn store_label(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Steam => "Steam".into(),
        DealStore::Gog => "GOG".into(),
        DealStore::Epic => "Epic Games".into(),
        DealStore::Gmg => "GreenManGaming".into(),
        DealStore::Fanatical => "Fanatical".into(),
        DealStore::Humble => "Humble".into(),
        DealStore::Other => custom_name.unwrap_or("Store").to_string(),
    }
}

pub(super) fn store_short_label(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Steam => "Steam".into(),
        DealStore::Gog => "GOG".into(),
        DealStore::Epic => "Epic".into(),
        DealStore::Gmg => "GMG".into(),
        DealStore::Fanatical => "Fanatical".into(),
        DealStore::Humble => "Humble".into(),
        DealStore::Other => custom_name.unwrap_or("Store").to_string(),
    }
}

pub(super) fn store_display_for_key(key: &str) -> String {
    CANONICAL_DEAL_STORES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, l)| (*l).to_string())
        .unwrap_or_else(|| key.to_string())
}

#[cfg(test)]
pub(crate) fn is_at_historical_low(
    current_cents: Option<u64>,
    historical_cents: Option<u64>,
) -> bool {
    let (Some(cur), Some(low)) = (current_cents, historical_cents) else {
        return false;
    };
    low > 0 && cur <= low.saturating_add(1)
}
