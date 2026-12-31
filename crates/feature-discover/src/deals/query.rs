//! Pure filtering, sorting, cross-store deduplication, store naming, and URL
//! routing helpers for the Stores -> Deals catalog.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};

use gpui_kit::{App, Window};
use irori_core::sort_key;
use irori_extras::discounts::{self, CatalogProduct, DealStore, DealsRegion, FreeStore};
use irori_extras::wiki::ProtonDbTier;
use irori_services_discover::deals_wishlist::{WishlistEntry, wishlist_matches_product};

use super::{DealSort, DealsScopeTab};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OfficialDealStore {
    pub shop_id: u32,
    pub key: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
}

/// Fixed canonical list of official ITAD storefronts (mirrors
/// `scripts/build_deals_feed.py::OFFICIAL_SHOPS` and `itad.rs::OFFICIAL_SHOP_IDS_CSV` 1:1).
pub(super) const OFFICIAL_DEAL_STORES: &[OfficialDealStore] = &[
    OfficialDealStore {
        shop_id: 61,
        key: "steam",
        label: "Steam",
        short_label: "Steam",
    },
    OfficialDealStore {
        shop_id: 35,
        key: "gog",
        label: "GOG",
        short_label: "GOG",
    },
    OfficialDealStore {
        shop_id: 16,
        key: "epic",
        label: "Epic Games",
        short_label: "Epic",
    },
    OfficialDealStore {
        shop_id: 36,
        key: "gmg",
        label: "GreenManGaming",
        short_label: "GMG",
    },
    OfficialDealStore {
        shop_id: 6,
        key: "fanatical",
        label: "Fanatical",
        short_label: "Fanatical",
    },
    OfficialDealStore {
        shop_id: 37,
        key: "humble",
        label: "Humble Store",
        short_label: "Humble",
    },
    OfficialDealStore {
        shop_id: 50,
        key: "nuuvem",
        label: "Nuuvem",
        short_label: "Nuuvem",
    },
    OfficialDealStore {
        shop_id: 62,
        key: "ubisoft",
        label: "Ubisoft Store",
        short_label: "Ubisoft Store",
    },
    OfficialDealStore {
        shop_id: 24,
        key: "gamersgate",
        label: "GamersGate",
        short_label: "GamersGate",
    },
    OfficialDealStore {
        shop_id: 20,
        key: "gamebillet",
        label: "GameBillet",
        short_label: "GameBillet",
    },
    OfficialDealStore {
        shop_id: 66,
        key: "wingamestore",
        label: "WinGameStore",
        short_label: "WinGameStore",
    },
    OfficialDealStore {
        shop_id: 42,
        key: "indiegala",
        label: "IndieGala",
        short_label: "IndieGala",
    },
    OfficialDealStore {
        shop_id: 27,
        key: "gamesplanet",
        label: "Gamesplanet",
        short_label: "Gamesplanet",
    },
    OfficialDealStore {
        shop_id: 15,
        key: "dreamgame",
        label: "DreamGame",
        short_label: "DreamGame",
    },
];

pub(super) fn official_store_by_key(key: &str) -> Option<&'static OfficialDealStore> {
    OFFICIAL_DEAL_STORES
        .iter()
        .find(|s| s.key.eq_ignore_ascii_case(key.trim()))
}

pub(super) fn official_store_rank(key: &str) -> usize {
    OFFICIAL_DEAL_STORES
        .iter()
        .position(|s| s.key.eq_ignore_ascii_case(key.trim()))
        .unwrap_or(usize::MAX)
}

pub(super) fn normalize_official_store_key(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match compact.as_str() {
        "steam" => Some("steam"),
        "gog" | "gogcom" => Some("gog"),
        "epic" | "epicgames" | "epicgamesstore" => Some("epic"),
        "gmg" | "greenmangaming" => Some("gmg"),
        "fanatical" => Some("fanatical"),
        "humble" | "humblebundle" | "humblestore" => Some("humble"),
        "nuuvem" => Some("nuuvem"),
        "uplay" | "ubisoft" | "ubisoftstore" | "ubisoftconnect" => Some("ubisoft"),
        "gamersgate" => Some("gamersgate"),
        "gamebillet" => Some("gamebillet"),
        "wingamestore" => Some("wingamestore"),
        "indiegala" => Some("indiegala"),
        "gamesplanet" => Some("gamesplanet"),
        "dreamgame" => Some("dreamgame"),
        _ => None,
    }
}

/// Whether `p` is a priced offer with zero active discount (regular/full price).
/// Price-less test stubs (`final_money == None` and empty `final`) return `false`.
pub(crate) fn is_full_price_offer(p: &CatalogProduct) -> bool {
    discount_percent(p) == 0
        && (p.price.final_money.is_some() || !p.price.r#final.trim().is_empty())
}

pub(super) fn product_cover_url(p: &CatalogProduct) -> Option<&str> {
    p.cover_horizontal
        .as_deref()
        .or(p.cover_vertical.as_deref())
}

pub(super) fn product_gog_id(p: &CatalogProduct) -> Option<String> {
    (p.store == DealStore::Gog && !p.id.starts_with("cs-") && !p.id.starts_with("itad-"))
        .then(|| p.id.clone())
}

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

fn cmp_f64(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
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
        DealStore::Other => match custom_name {
            Some(name) => {
                if let Some(key) = normalize_official_store_key(name) {
                    key.into()
                } else {
                    let trimmed = name.trim().to_ascii_lowercase();
                    if trimmed.is_empty() {
                        "other".into()
                    } else {
                        trimmed
                    }
                }
            }
            None => "other".into(),
        },
    }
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

fn bayesian_review_score(pct: Option<u8>, count: Option<u32>) -> f64 {
    let Some(pct) = pct else { return -1.0 };
    let ratio = f64::from(pct.min(100)) / 100.0;
    let total = f64::from(count.unwrap_or(25).max(1));
    ratio - (ratio - 0.5) * 2.0_f64.powf(-(total + 1.0).log10())
}

pub(crate) fn is_deal_owned(p: &CatalogProduct, owned: &HashSet<String>) -> bool {
    owned.contains(&sort_key(&p.title))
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
    pub include_full_price: bool,
    pub proton_only: bool,
    pub max_price_major: Option<u64>,
    pub region: &'static DealsRegion,
    pub owned: &'a HashSet<String>,
    pub wishlist: &'a [WishlistEntry],
    pub resolved_steam_ids: &'a HashMap<String, String>,
    pub protondb: &'a HashMap<String, ProtonDbTier>,
}

impl DealQuery<'_> {
    fn matches(&self, p: &CatalogProduct, q: &str) -> bool {
        let store_key = deal_store_key(p.store, p.store_name.as_deref());
        if (!self.hidden_stores.is_empty() && store_key_hidden(self.hidden_stores, &store_key))
            || (!self.selected_stores.is_empty() && !self.selected_stores.contains(&store_key))
            || (self.scope_tab == DealsScopeTab::Sales
                && !self.global_search_active
                && !self.include_full_price
                && is_full_price_offer(p))
            || (self.historical_lows_only && !p.is_historical_low)
            || (self.hide_owned && is_deal_owned(p, self.owned))
            || (self.base_only
                && (p.is_dlc
                    || p.product_type.eq_ignore_ascii_case("dlc")
                    || p.product_type.eq_ignore_ascii_case("pack")))
        {
            return false;
        }
        let eff = deal_effective_steam_id(p, self.resolved_steam_ids);
        if self.scope_tab == DealsScopeTab::Wishlist
            && !self
                .wishlist
                .iter()
                .any(|w| wishlist_matches_product(w, p, eff))
        {
            return false;
        }
        if !self.global_search_active
            && !q.is_empty()
            && !p.title.to_lowercase().contains(q)
            && !p
                .voucher
                .as_deref()
                .is_some_and(|v| v.to_lowercase().contains(q))
        {
            return false;
        }
        if self.proton_only
            && !eff.and_then(|s| self.protondb.get(s)).is_some_and(|t| {
                matches!(
                    t,
                    ProtonDbTier::Native | ProtonDbTier::Platinum | ProtonDbTier::Gold
                )
            })
        {
            return false;
        }
        self.max_price_major.is_none_or(|cap| {
            has_divergent_currency(p, self.region).is_none() && final_amount(p) <= cap as f64
        })
    }
}

pub(crate) fn filter_and_sort_deals(
    products: &[CatalogProduct],
    filter: &DealQuery<'_>,
) -> Vec<usize> {
    let q = filter.query.trim().to_lowercase();
    let mut ix: Vec<usize> = products
        .iter()
        .enumerate()
        .filter_map(|(i, p)| filter.matches(p, &q).then_some(i))
        .collect();
    let amt = |i: usize| products.get(i).map_or(f64::INFINITY, final_amount);
    let disc = |i: usize| products.get(i).map_or(0, discount_percent);
    match filter.sort {
        DealSort::Featured => {}
        DealSort::Discount => ix.sort_by_key(|&i| Reverse(disc(i))),
        DealSort::LowestPrice => ix.sort_by(|&a, &b| cmp_f64(amt(a), amt(b))),
        DealSort::HighestPrice => ix.sort_by(|&a, &b| cmp_f64(amt(b), amt(a))),
        DealSort::TopRated => ix.sort_by(|&a, &b| {
            let score = |i: usize| {
                products.get(i).map_or(-1.0, |p| {
                    bayesian_review_score(p.steam_review_pct, p.steam_review_count)
                })
            };
            cmp_f64(score(b), score(a)).then_with(|| disc(b).cmp(&disc(a)))
        }),
    }
    ix
}

pub(super) fn game_group_key(
    p: &CatalogProduct,
    resolved_steam_ids: &HashMap<String, String>,
) -> String {
    deal_effective_steam_id(p, resolved_steam_ids)
        .map(|id| format!("s:{id}"))
        .or_else(|| p.itad_id.as_deref().map(|id| format!("i:{id}")))
        .unwrap_or_else(|| format!("t:{}", sort_key(&p.title)))
}

fn cmp_offers(pa: &CatalogProduct, pb: &CatalogProduct, region: &'static DealsRegion) -> Ordering {
    has_divergent_currency(pa, region)
        .is_some()
        .cmp(&has_divergent_currency(pb, region).is_some())
        .then_with(|| cmp_f64(final_amount(pa), final_amount(pb)))
        .then_with(|| discount_percent(pb).cmp(&discount_percent(pa)))
        .then_with(|| {
            let ka = deal_store_key(pa.store, pa.store_name.as_deref());
            let kb = deal_store_key(pb.store, pb.store_name.as_deref());
            official_store_rank(&ka).cmp(&official_store_rank(&kb))
        })
        .then_with(|| pb.itad_id.is_some().cmp(&pa.itad_id.is_some()))
        .then_with(|| {
            pb.steam_review_pct
                .is_some()
                .cmp(&pa.steam_review_pct.is_some())
        })
}

/// Keep only indices whose game has at least one discounted offer across
/// `products`, preventing 0%-discount-only entries from flooding the Sales tab.
pub(super) fn retain_games_with_discount(
    products: &[CatalogProduct],
    indices: &mut Vec<usize>,
    resolved_steam_ids: &HashMap<String, String>,
) {
    let discounted_games: HashSet<String> = products
        .iter()
        .filter(|p| !is_full_price_offer(p))
        .map(|p| game_group_key(p, resolved_steam_ids))
        .collect();
    indices.retain(|&idx| {
        products
            .get(idx)
            .is_some_and(|p| discounted_games.contains(&game_group_key(p, resolved_steam_ids)))
    });
}

/// Deduplicate cross-store offers for the same game, returning kept indices and
/// a map from each kept product ID to all allowed-store offers (discounted and
/// full-price) sorted best-first.
pub(super) fn dedupe_cross_store(
    products: &[CatalogProduct],
    indices: &[usize],
    resolved_steam_ids: &HashMap<String, String>,
    selected_stores: &HashSet<String>,
    hidden_stores: &[String],
    region: &'static DealsRegion,
) -> (Vec<usize>, HashMap<String, Vec<CatalogProduct>>) {
    let mut order = Vec::with_capacity(indices.len());
    let mut groups: HashMap<String, Vec<usize>> = HashMap::with_capacity(indices.len());
    for &idx in indices {
        let Some(p) = products.get(idx) else { continue };
        let key = game_group_key(p, resolved_steam_ids);
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(idx);
    }

    // Collect every allowed-store offer per surviving game (including full-price
    // and above-cap offers excluded from `indices` by max-price / historical-low).
    let mut full_groups: HashMap<String, Vec<usize>> = HashMap::with_capacity(groups.len());
    for (idx, p) in products.iter().enumerate() {
        let key = game_group_key(p, resolved_steam_ids);
        if !groups.contains_key(&key) {
            continue;
        }
        let store_key = deal_store_key(p.store, p.store_name.as_deref());
        if (!hidden_stores.is_empty() && store_key_hidden(hidden_stores, &store_key))
            || (!selected_stores.is_empty() && !selected_stores.contains(&store_key))
        {
            continue;
        }
        full_groups.entry(key).or_default().push(idx);
    }

    let mut kept = Vec::with_capacity(order.len());
    let mut offers_by_id = HashMap::new();
    for key in order {
        let Some(mut group) = groups.remove(&key) else {
            continue;
        };
        group.sort_by(|&a, &b| match (products.get(a), products.get(b)) {
            (Some(pa), Some(pb)) => cmp_offers(pa, pb, region),
            _ => Ordering::Equal,
        });
        let Some(&primary_idx) = group.first() else {
            continue;
        };
        let Some(primary) = products.get(primary_idx) else {
            continue;
        };

        let mut all_idx = full_groups.remove(&key).unwrap_or_else(|| group.clone());
        all_idx.sort_by(|&a, &b| {
            let a_primary = a == primary_idx;
            let b_primary = b == primary_idx;
            b_primary
                .cmp(&a_primary)
                .then_with(|| match (products.get(a), products.get(b)) {
                    (Some(pa), Some(pb)) => cmp_offers(pa, pb, region),
                    _ => Ordering::Equal,
                })
        });

        let (mut seen, mut unique_offers) = (HashSet::new(), Vec::new());
        let (mut rev, mut rev_n, mut sid, mut itad, mut any_low) = (None, None, None, None, false);
        for p in all_idx.iter().filter_map(|&i| products.get(i)) {
            rev = rev.or(p.steam_review_pct);
            rev_n = rev_n.or(p.steam_review_count);
            sid = sid.or_else(|| p.steam_app_id.clone());
            itad = itad.or_else(|| p.itad_id.clone());
            any_low |= p.is_historical_low;
            if seen.insert(deal_store_key(p.store, p.store_name.as_deref())) {
                unique_offers.push(p.clone());
            }
        }
        let low_amt = unique_offers
            .iter()
            .find(|o| o.is_historical_low)
            .map(final_amount);
        if let Some(first) = unique_offers.first_mut() {
            first.steam_review_pct = first.steam_review_pct.or(rev);
            first.steam_review_count = first.steam_review_count.or(rev_n);
            first.steam_app_id = first.steam_app_id.take().or(sid);
            first.itad_id = first.itad_id.take().or(itad);
            if any_low && !first.is_historical_low && !is_full_price_offer(first) {
                first.is_historical_low = low_amt.is_some_and(|l| final_amount(first) <= l + 0.01);
            }
        }
        if unique_offers.len() > 1 {
            offers_by_id.insert(primary.id.clone(), unique_offers);
        }
        kept.push(primary_idx);
    }
    (kept, offers_by_id)
}

/// Re-sort deduplicated game indices by their displayed primary offer so
/// full-price secondary offers never skew `HighestPrice` or store-filtered lists.
pub(super) fn sort_deduped_deals(
    products: &[CatalogProduct],
    deduped: &mut [usize],
    alt_offers: &HashMap<String, Vec<CatalogProduct>>,
    sort: DealSort,
    scope_tab: DealsScopeTab,
    prefer_discounted_first: bool,
) {
    let primary = |i: usize| -> Option<&CatalogProduct> {
        let raw = products.get(i)?;
        Some(
            alt_offers
                .get(&raw.id)
                .and_then(|v| v.first())
                .unwrap_or(raw),
        )
    };
    let amt = |i: usize| primary(i).map_or(f64::INFINITY, final_amount);
    let disc = |i: usize| primary(i).map_or(0, discount_percent);
    match sort {
        DealSort::Featured => {
            if prefer_discounted_first {
                deduped.sort_by_key(|&i| primary(i).is_some_and(is_full_price_offer));
            }
        }
        DealSort::Discount => deduped.sort_by_key(|&i| Reverse(disc(i))),
        DealSort::LowestPrice => deduped.sort_by(|&a, &b| cmp_f64(amt(a), amt(b))),
        DealSort::HighestPrice => deduped.sort_by(|&a, &b| cmp_f64(amt(b), amt(a))),
        DealSort::TopRated => deduped.sort_by(|&a, &b| {
            let score = |i: usize| {
                primary(i).map_or(-1.0, |p| {
                    bayesian_review_score(p.steam_review_pct, p.steam_review_count)
                })
            };
            cmp_f64(score(b), score(a)).then_with(|| disc(b).cmp(&disc(a)))
        }),
    }
    if scope_tab == DealsScopeTab::Wishlist {
        deduped.sort_by_key(|&i| match primary(i) {
            None => 2u8,
            Some(p) if p.product_type == "wishlist_upcoming" => 2u8,
            Some(p) if p.product_type == "wishlist_regular" || discount_percent(p) == 0 => 1u8,
            Some(_) => 0u8,
        });
    }
}

pub(super) fn store_label(store: DealStore, custom_name: Option<&str>) -> String {
    let key = deal_store_key(store, custom_name);
    if let Some(official) = official_store_by_key(&key) {
        return official.label.to_string();
    }
    store_short_label(store, custom_name)
}

pub(super) fn store_short_label(store: DealStore, custom_name: Option<&str>) -> String {
    let key = deal_store_key(store, custom_name);
    if let Some(official) = official_store_by_key(&key) {
        return official.short_label.to_string();
    }
    custom_name.unwrap_or("Store").to_string()
}

pub(super) fn store_display_for_key(key: &str) -> String {
    official_store_by_key(key).map_or_else(|| key.to_string(), |s| s.short_label.to_string())
}

#[cfg(test)]
pub(crate) fn is_at_historical_low(
    current_cents: Option<u64>,
    historical_cents: Option<u64>,
) -> bool {
    matches!((current_cents, historical_cents), (Some(cur), Some(low)) if low > 0 && cur <= low.saturating_add(1))
}

pub(super) fn open_external_url(url: &str, cx: &mut App) {
    if let Some(valid) = irori_ui::web_url(url) {
        cx.open_url(&valid);
    }
}

/// Open a deal URL in the host OS default browser.
pub(super) fn open_deal_url(
    _store: DealStore,
    url: &str,
    _steam_app_id: Option<&str>,
    _window: &mut Window,
    cx: &mut App,
) {
    open_external_url(url, cx);
}

/// Open a free-game claim URL in the host OS default browser.
pub(super) fn open_free_url(
    _store: FreeStore,
    url: &str,
    _steam_app_id: Option<&str>,
    _window: &mut Window,
    cx: &mut App,
) {
    open_external_url(url, cx);
}
