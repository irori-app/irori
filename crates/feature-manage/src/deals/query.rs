//! Pure filtering, sorting, cross-store deduplication, store naming, and URL
//! routing helpers for the Stores -> Deals catalog.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};

use gpui_kit::{App, Window};
use irori_core::{Runner, sort_key};
use irori_extras::discounts::{self, CatalogProduct, DealStore, DealsRegion, FreeStore};
use irori_extras::wiki::ProtonDbTier;
use irori_services::deals_wishlist::{WishlistEntry, wishlist_matches_product};
use irori_ui::backend;

use crate::store_window::open_store_window;

use super::{DealSort, DealsScopeTab};

const AFFILIATE_REDIRECT_HOSTS: &[&str] = &[
    "dpbolvw.net",
    "anrdoezrs.net",
    "jdoqocy.com",
    "tkqlhce.com",
    "kqzyfj.com",
];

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

impl DealQuery<'_> {
    fn matches(&self, p: &CatalogProduct, q: &str) -> bool {
        let store_key = deal_store_key(p.store, p.store_name.as_deref());
        if (!self.hidden_stores.is_empty() && store_key_hidden(self.hidden_stores, &store_key))
            || (!self.selected_stores.is_empty() && !self.selected_stores.contains(&store_key))
            || (self.historical_lows_only && !p.is_historical_low)
            || (self.hide_owned && self.owned.contains(&sort_key(&p.title)))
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

/// Deduplicate cross-store offers for the same game, returning kept indices and
/// a map from each kept product ID to all store offers sorted best-first.
pub(super) fn dedupe_cross_store(
    products: &[CatalogProduct],
    indices: &[usize],
    resolved_steam_ids: &HashMap<String, String>,
    region: &'static DealsRegion,
) -> (Vec<usize>, HashMap<String, Vec<CatalogProduct>>) {
    let mut order = Vec::with_capacity(indices.len());
    let mut groups: HashMap<String, Vec<usize>> = HashMap::with_capacity(indices.len());
    for &idx in indices {
        let Some(p) = products.get(idx) else { continue };
        let key = deal_effective_steam_id(p, resolved_steam_ids)
            .map(|id| format!("s:{id}"))
            .or_else(|| p.itad_id.as_deref().map(|id| format!("i:{id}")))
            .unwrap_or_else(|| format!("t:{}", sort_key(&p.title)));
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(idx);
    }

    let mut kept = Vec::with_capacity(order.len());
    let mut offers_by_id = HashMap::new();
    for key in order {
        let Some(mut group) = groups.remove(&key) else {
            continue;
        };
        if let [only] = group.as_slice() {
            kept.push(*only);
            continue;
        }
        group.sort_by(|&a, &b| {
            let (Some(pa), Some(pb)) = (products.get(a), products.get(b)) else {
                return Ordering::Equal;
            };
            has_divergent_currency(pa, region)
                .is_some()
                .cmp(&has_divergent_currency(pb, region).is_some())
                .then_with(|| cmp_f64(final_amount(pa), final_amount(pb)))
                .then_with(|| discount_percent(pb).cmp(&discount_percent(pa)))
                .then_with(|| pb.itad_id.is_some().cmp(&pa.itad_id.is_some()))
                .then_with(|| {
                    pb.steam_review_pct
                        .is_some()
                        .cmp(&pa.steam_review_pct.is_some())
                })
        });

        let (mut seen, mut unique_offers) = (HashSet::new(), Vec::new());
        let (mut rev, mut rev_n, mut sid, mut itad, mut any_low) = (None, None, None, None, false);
        for p in group.iter().filter_map(|&i| products.get(i)) {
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
            if any_low && !first.is_historical_low {
                first.is_historical_low = low_amt.is_some_and(|l| final_amount(first) <= l + 0.01);
            }
        }
        if let Some(&primary_idx) = group.first()
            && let Some(primary) = products.get(primary_idx)
        {
            offers_by_id.insert(primary.id.clone(), unique_offers);
            kept.push(primary_idx);
        }
    }
    (kept, offers_by_id)
}

pub(super) fn store_label(store: DealStore, custom_name: Option<&str>) -> String {
    match store {
        DealStore::Epic => "Epic Games".into(),
        DealStore::Gmg => "GreenManGaming".into(),
        _ => store_short_label(store, custom_name),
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
        .map_or_else(|| key.to_string(), |(_, l)| (*l).to_string())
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

fn is_direct_host(url: &str, suffix: &str) -> bool {
    let t = url.trim();
    let rest = t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))
        .unwrap_or("");
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .and_then(|a| a.rsplit('@').next())
        .and_then(|h| h.split(':').next())
        .unwrap_or("")
        .to_ascii_lowercase();
    !host.is_empty() && (host == suffix || host.ends_with(&format!(".{suffix}")))
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(&hi), Some(&lo)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(h), Some(l)) = ((hi as char).to_digit(16), (lo as char).to_digit(16))
        {
            out.push(((h << 4) | l) as u8);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_affiliate_redirect_for(url: &str, store_suffix: &str) -> bool {
    if !AFFILIATE_REDIRECT_HOSTS
        .iter()
        .any(|h| is_direct_host(url, h))
    {
        return false;
    }
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    query
        .split('#')
        .next()
        .unwrap_or(query)
        .split('&')
        .any(|pair| {
            pair.split_once('=')
                .filter(|(k, _)| k.eq_ignore_ascii_case("url"))
                .is_some_and(|(_, v)| is_direct_host(&percent_decode(v), store_suffix))
        })
}

pub(super) fn is_store_window_url(url: &str, store_suffix: &str) -> bool {
    is_direct_host(url, store_suffix)
        || is_direct_host(url, "itad.link")
        || is_affiliate_redirect_for(url, store_suffix)
}

fn open_routed_url(
    url: &str,
    steam_app_id: Option<&str>,
    target: Option<(Runner, &'static str)>,
    is_steam: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(valid) = irori_ui::web_url(url) else {
        return;
    };
    if is_steam
        && is_direct_host(&valid, "steampowered.com")
        && let Some(sid) = steam_app_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        && backend(cx)
            .store(Runner::Steam)
            .and_then(|s| s.user())
            .is_some()
    {
        irori_ui::deals_steam_hooks::open_steam_url(&format!("steam://store/{sid}"), cx);
    } else if let Some((runner, host)) = target
        && is_store_window_url(&valid, host)
    {
        open_store_window(runner, Some(valid), window, cx);
    } else {
        cx.open_url(&valid);
    }
}

pub(super) fn open_deal_url(
    store: DealStore,
    url: &str,
    steam_app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let target = match store {
        DealStore::Gog => Some((Runner::Gog, "gog.com")),
        DealStore::Epic => Some((Runner::Legendary, "epicgames.com")),
        _ => None,
    };
    open_routed_url(
        url,
        steam_app_id,
        target,
        store == DealStore::Steam,
        window,
        cx,
    );
}

pub(super) fn open_free_url(
    store: FreeStore,
    url: &str,
    steam_app_id: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let target = match store {
        FreeStore::Epic => Some((Runner::Legendary, "epicgames.com")),
        FreeStore::Gog => Some((Runner::Gog, "gog.com")),
        FreeStore::Itch => Some((Runner::Itch, "itch.io")),
        _ => None,
    };
    open_routed_url(
        url,
        steam_app_id,
        target,
        store == FreeStore::Steam,
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_direct_itad_and_gog_affiliate_links_to_store_window() {
        assert!(is_store_window_url(
            "https://www.gog.com/en/game/chicken_shoot_xmas_edition",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://itad.link/0195dd24-f5d4-7166-ab95-9dca9d6693c0/?app=e2mfas",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://www.dpbolvw.net/click-6305441-15456889?url=https%3A%2F%2Fwww.gog.com%2Fen%2Fgame%2Fchicken_shoot_xmas_edition",
            "gog.com"
        ));
        assert!(is_store_window_url(
            "https://itad.link/018d959e-0873-7148-a8f7-ce80c8e18e09/?app=e2mfas",
            "epicgames.com"
        ));
        assert!(!is_store_window_url(
            "https://www.dpbolvw.net/click-6305441-15456889?url=https%3A%2F%2Fevil.example%2Fphish",
            "gog.com"
        ));
        assert!(!is_store_window_url(
            "https://untrusted.example/gog",
            "gog.com"
        ));
    }
}
