//! Stores -> Deals tab: 100% official PC game deals across 12 regional
//! currencies, powered by IsThereAnyDeal static feeds with seamless local
//! fallbacks, active Free to claim giveaways (zero "Coming soon"), official
//! Bundles, unified Steam/GOG/Local Wishlist with Price Alerts, and a
//! contextual right-hand Price Comparison panel with a 12-month GPUI chart.

mod bundles_view;
mod catalog_list;
mod comparison_panel;
mod controls;
mod filters_popover;
mod free_grid;
mod links;
mod price_chart;
mod sections;

use links::{open_deal_url, open_external_url, open_free_url};
use sections::owned_titles;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonCustomVariant};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Global, Hsla, InteractiveElement as _,
    IntoElement, ListAlignment, ListState, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, black, div, px, rems,
};
use irori_core::sort_key;
use irori_extras::discounts::{
    self, CatalogLocale, CatalogProduct, DEALS_REGIONS, DealBundle, DealStore, DealsRegion,
    FreeGame, PriceHistoryPoint,
};
use irori_extras::wiki::{self, ProtonDbLookup, ProtonDbTier};
use irori_services::deals_wishlist::{
    PriceAlert, WishlistEntry, WishlistSource, wishlist_key_for_product, wishlist_matches_product,
};
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::{backend, models};

use crate::common::{
    backend_op, capsule_input, card_grid_columns, notify_info, tonal_pill_surface,
};

/// Canonical order and display labels for official storefronts in the Filters popover.
/// Only storefronts present in the active catalog are shown as filter chips.
const CANONICAL_DEAL_STORES: &[(&str, &str)] = &[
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

/// Deals rendered per "Show more" step.
const PAGE: usize = 40;
/// Cap on lazy per-batch ProtonDB lookups per page.
const ENRICH_BATCH: usize = 48;
/// Bundled monochrome ProtonDB atom SVG mark (`currentColor`), shared from `irori-ui`.
pub(super) const PROTONDB_SVG: &[u8] = irori_ui::components::PROTONDB_SVG;
/// Discrete steps for the regional max-price slider (`0` = Any, `1..=30` = cap).
pub(super) const PRICE_SLIDER_STEPS: u32 = 30;

pub(super) fn price_step_unit(region: &'static DealsRegion) -> u64 {
    (region.price_caps[0] / 5).max(1)
}

pub(super) fn price_step_to_major(step: u32, region: &'static DealsRegion) -> Option<u64> {
    (step > 0).then(|| u64::from(step) * price_step_unit(region))
}
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);
/// Minimum viewport width inside Deals for a pinned side-by-side comparison panel.
const SIDE_PANEL_MIN_PX: f32 = 1040.0;

pub(crate) use controls::{DealSort, DealsScopeTab};

#[derive(Debug, Clone, PartialEq)]
struct SelectChoice {
    value: SharedString,
    title: SharedString,
}

impl SelectItem for SelectChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

#[derive(Clone, Default)]
pub(crate) enum DealsState {
    #[default]
    Idle,
    Loading,
    Loaded {
        free_games: Arc<Vec<FreeGame>>,
        products: Arc<Vec<CatalogProduct>>,
        wishlist_extra: Arc<Vec<CatalogProduct>>,
        bundles: Arc<Vec<DealBundle>>,
        failed: Vec<&'static str>,
    },
    Failed(SharedString),
    Unavailable,
}

#[derive(Clone, Default)]
enum SearchState {
    #[default]
    Idle,
    Loading(String),
    Loaded {
        results: Arc<Vec<CatalogProduct>>,
        failed: Vec<&'static str>,
    },
}

/// Session cache of deals, bundles, 12-month history, and ProtonDB
/// compatibility. Cleared to 0 MB when hiding to the tray.
#[derive(Default)]
pub(crate) struct DealsCache {
    pub region_code: String,
    pub state: DealsState,
    search_state: SearchState,
    loaded_hidden: Vec<String>,
    resolved_steam_ids: HashMap<String, String>,
    protondb: HashMap<String, ProtonDbTier>,
    enrichment_requested: HashSet<String>,
    history: HashMap<String, Vec<PriceHistoryPoint>>,
    history_requested: HashSet<String>,
    itad_key_saved: bool,
    wishlist: Vec<WishlistEntry>,
    wishlist_synced: bool,
    displayable_wishlist_counts: (usize, usize, usize, usize),
}

impl DealsCache {
    /// Recompute cached `(total, steam, gog, local)` displayable wishlist
    /// counts in O(|products| + |wishlist|) using hash sets.
    fn recompute_displayable_wishlist_counts(&mut self) {
        let mut counts = (0usize, 0usize, 0usize, 0usize);
        let add = |c: &mut (usize, usize, usize, usize), src: WishlistSource| {
            c.0 += 1;
            match src {
                WishlistSource::Steam => c.1 += 1,
                WishlistSource::Gog => c.2 += 1,
                WishlistSource::Local => c.3 += 1,
            }
        };
        let DealsState::Loaded {
            products,
            wishlist_extra,
            ..
        } = &self.state
        else {
            for w in &self.wishlist {
                add(&mut counts, w.source);
            }
            self.displayable_wishlist_counts = counts;
            return;
        };
        let (mut steam_ids, mut gog_ids, mut itad_ids, mut title_keys) = (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        );
        for p in products.iter().chain(wishlist_extra.iter()) {
            if let Some(s) = p
                .steam_app_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                steam_ids.insert(s);
            }
            if p.store == DealStore::Gog {
                gog_ids.insert(p.id.trim());
            }
            if let Some(id) = p.itad_id.as_deref().filter(|s| !s.is_empty()) {
                itad_ids.insert(id);
            }
            title_keys.insert(irori_core::sort_key(&p.title));
        }
        for w in &self.wishlist {
            let matched = w
                .steam_app_id
                .as_deref()
                .is_some_and(|s| steam_ids.contains(s))
                || w.gog_id.as_deref().is_some_and(|g| gog_ids.contains(g))
                || w.itad_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|id| itad_ids.contains(id))
                || (!w.title.trim().is_empty()
                    && title_keys.contains(&irori_core::sort_key(&w.title)));
            if matched {
                add(&mut counts, w.source);
            }
        }
        self.displayable_wishlist_counts = counts;
    }
}

struct DealsCacheHandle(Entity<DealsCache>);
impl Global for DealsCacheHandle {}

fn cache(cx: &mut App) -> Entity<DealsCache> {
    if let Some(h) = cx.try_global::<DealsCacheHandle>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| DealsCache::default());
    cx.set_global(DealsCacheHandle(entity.clone()));
    entity
}

/// Drop the cached deals catalog and enrichment lookups (e.g. when hiding to
/// the tray) without instantiating the cache if it was never used.
pub fn clear_deals_cache(cx: &mut App) {
    if let Some(entity) = cx.try_global::<DealsCacheHandle>().map(|h| h.0.clone()) {
        entity.update(cx, |c, _| *c = DealsCache::default());
    }
}

#[cfg(test)]
pub(crate) fn seed_deals_cache_for_test(
    free_games: Vec<FreeGame>,
    products: Vec<CatalogProduct>,
    cx: &mut App,
) {
    let region_code = active_region(cx).code.to_string();
    let entity = cache(cx);
    entity.update(cx, |c, cx| {
        c.region_code = region_code;
        c.enrichment_requested.clear();
        for g in &free_games {
            c.enrichment_requested.insert(format!("free:{}", g.id));
        }
        for p in &products {
            c.enrichment_requested.insert(p.id.clone());
        }
        c.wishlist_synced = true;
        c.state = DealsState::Loaded {
            free_games: Arc::new(free_games),
            products: Arc::new(products),
            wishlist_extra: Arc::new(Vec::new()),
            bundles: Arc::new(Vec::new()),
            failed: Vec::new(),
        };
        c.recompute_displayable_wishlist_counts();
        cx.notify();
    });
}

fn active_region(cx: &App) -> &'static DealsRegion {
    let setting = &models(cx).settings.read(cx).app.deals_region;
    discounts::resolve_region(setting, irori_ui::age_rating::system_locale())
}

/// Interleave featured feeds round-robin so the first screen shows a mix of
/// official stores rather than hundreds from one store first.
pub(crate) fn interleave_featured(groups: Vec<Vec<CatalogProduct>>) -> Vec<CatalogProduct> {
    let max_len = groups.iter().map(Vec::len).max().unwrap_or(0);
    let total: usize = groups.iter().map(Vec::len).sum();
    let mut out = Vec::with_capacity(total);
    let mut seen: HashSet<(String, String)> = HashSet::with_capacity(total);
    let mut iters: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
    for _ in 0..max_len {
        for it in &mut iters {
            if let Some(item) = it.next() {
                let key = (
                    deal_store_key(item.store, item.store_name.as_deref()),
                    sort_key(&item.title),
                );
                if seen.insert(key) {
                    out.push(item);
                }
            }
        }
    }
    out
}

fn load(
    entity: Entity<DealsCache>,
    region: &'static DealsRegion,
    force_refresh: bool,
    cx: &mut App,
) {
    let is_same_region = entity.read(cx).region_code == region.code;
    if is_same_region && matches!(entity.read(cx).state, DealsState::Loading) {
        return;
    }
    let hidden_stores = models(cx).settings.read(cx).app.deals_hidden_stores.clone();
    let need_wishlist_sync = !entity.read(cx).wishlist_synced || force_refresh;
    entity.update(cx, |c, cx| {
        if c.region_code != region.code {
            c.search_state = SearchState::Idle;
            c.history.clear();
            c.history_requested.clear();
        }
        c.region_code = region.code.to_string();
        c.loaded_hidden = hidden_stores.clone();
        c.state = DealsState::Loading;
        c.recompute_displayable_wishlist_counts();
        cx.notify();
    });
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        if force_refresh {
            discounts::clear_cache().await;
        }
        let locale = CatalogLocale::from(region);
        let show = |k: &str| !store_key_hidden(&hidden_stores, k);
        async fn opt_feed<F>(on: bool, f: F) -> anyhow::Result<Vec<CatalogProduct>>
        where
            F: std::future::Future<Output = anyhow::Result<Vec<CatalogProduct>>>,
        {
            if on { f.await } else { Ok(Vec::new()) }
        }

        let wishlist_sync_fut = async {
            if need_wishlist_sync {
                let _ = b.sync_deals_wishlist().await;
            }
            b.deals_wishlist()
        };

        let (itad_deals, itad_hist, itad_bundles, free_res, itad_key_saved, wishlist) = futures::join!(
            discounts::itad_deals_feed(region),
            discounts::itad_history_feed(region),
            discounts::itad_bundles_feed(),
            discounts::free_games(region),
            b.itad_key_saved(),
            wishlist_sync_fut,
        );

        let mut failed = free_res.1;
        let itad_products = match itad_deals {
            Ok(feed) => discounts::itad_deals_to_catalog(&feed),
            Err(e) => {
                tracing::warn!("ITAD deals feed unavailable ({}): {e:#}", region.code);
                Vec::new()
            }
        };

        let products = if !itad_products.is_empty() {
            // Primary path: regional ITAD feed is the sole source of truth for
            // paid deals (100% regional currency, official shops, Steam review
            // counts, DLC flags, coupons, and historical lows).
            itad_products
        } else {
            // Offline / outage fallback: query regional Steam, GOG, and GMG directly.
            let (steam, gog, gmg) = futures::join!(
                opt_feed(show("steam"), discounts::steam_discounts(region)),
                opt_feed(show("gog"), discounts::gog_discounts(&locale, None)),
                opt_feed(
                    show("gmg"),
                    discounts::gmg_discounts(Some(region.currency_code))
                ),
            );
            let mut groups = Vec::new();
            for (name, feed) in [("Steam", steam), ("GOG", gog), ("GreenManGaming", gmg)] {
                match feed {
                    Ok(list) if !list.is_empty() => groups.push(list),
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!("deals from {name}: {e:#}");
                        failed.push(name);
                    }
                }
            }
            interleave_featured(groups)
        };
        let missing_wishlist_steam: Vec<String> = wishlist
            .iter()
            .filter(|w| {
                !products
                    .iter()
                    .any(|p| wishlist_matches_product(w, p, None))
            })
            .filter_map(|w| w.steam_app_id.clone())
            .collect();
        let hydrated_wishlist = if missing_wishlist_steam.is_empty() {
            Vec::new()
        } else {
            discounts::hydrate_steam_wishlist_apps(&missing_wishlist_steam, region).await
        };
        if !hydrated_wishlist.is_empty() {
            b.fill_wishlist_metadata(&hydrated_wishlist);
        }
        b.fill_wishlist_metadata(&products);
        let mut alert_pool = products.clone();
        alert_pool.extend(hydrated_wishlist.iter().cloned());
        let _ = b.evaluate_deals_alerts(&alert_pool, region);
        let refreshed_wishlist = b.deals_wishlist();
        let history = itad_hist.map(|h| h.series).unwrap_or_default();
        let bundles = itad_bundles.unwrap_or_default();

        Ok((
            free_res.0,
            products,
            hydrated_wishlist,
            bundles,
            history,
            failed,
            itad_key_saved,
            if refreshed_wishlist.is_empty() {
                wishlist
            } else {
                refreshed_wishlist
            },
        ))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        entity.update(cx, |c, cx| {
            if c.region_code != region.code {
                return;
            }
            match result {
                Err(e) => c.state = DealsState::Failed(format!("{e:#}").into()),
                Ok((
                    free_list,
                    products,
                    wishlist_extra,
                    bundles,
                    history,
                    failed,
                    itad_key_saved,
                    wishlist,
                )) => {
                    c.itad_key_saved = itad_key_saved;
                    c.history = history;
                    c.wishlist = wishlist;
                    c.wishlist_synced = true;
                    c.state = if products.is_empty() && free_list.is_empty() && failed.len() >= 4 {
                        DealsState::Unavailable
                    } else {
                        DealsState::Loaded {
                            free_games: Arc::new(free_list),
                            products: Arc::new(products),
                            wishlist_extra: Arc::new(wishlist_extra),
                            bundles: Arc::new(bundles),
                            failed,
                        }
                    };
                }
            }
            c.recompute_displayable_wishlist_counts();
            cx.notify();
        });
    })
    .detach();
}

fn run_global_search(
    entity: Entity<DealsCache>,
    query: String,
    region: &'static DealsRegion,
    cx: &mut App,
) {
    let trimmed = query.trim().to_string();
    if trimmed.len() < 2 {
        entity.update(cx, |c, cx| {
            if !matches!(c.search_state, SearchState::Idle) {
                c.search_state = SearchState::Idle;
                cx.notify();
            }
        });
        return;
    }
    let cached_products = match &entity.read(cx).state {
        DealsState::Loaded { products, .. } => products.clone(),
        _ => Arc::default(),
    };
    entity.update(cx, |c, cx| {
        c.search_state = SearchState::Loading(trimmed.clone());
        cx.notify();
    });
    let q = trimmed.clone();
    let task = irori_ui::run(cx, async move {
        Ok(discounts::search_global(&q, region, &cached_products).await)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        entity.update(cx, |c, cx| {
            let still_current = match &c.search_state {
                SearchState::Loading(current) => current == &trimmed,
                _ => false,
            };
            if !still_current || c.region_code != region.code {
                return;
            }
            match res {
                Ok((results, failed)) => {
                    c.search_state = SearchState::Loaded {
                        results: Arc::new(results),
                        failed,
                    };
                }
                Err(e) => {
                    tracing::warn!("global deals search failed: {e:#}");
                    c.search_state = SearchState::Loaded {
                        results: Arc::default(),
                        failed: vec!["Search"],
                    };
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn enrich_visible(entity: Entity<DealsCache>, lookups: Vec<ProtonDbLookup>, cx: &mut App) {
    let missing_lookups = entity.update(cx, |c, _| {
        let mut req_lookups = Vec::new();
        for item in lookups {
            if req_lookups.len() < ENRICH_BATCH && c.enrichment_requested.insert(item.key.clone()) {
                req_lookups.push(item);
            }
        }
        req_lookups
    });

    if !missing_lookups.is_empty() {
        let target = entity;
        let task = irori_ui::run(cx, async move {
            Ok(wiki::resolve_protondb_batch(missing_lookups).await)
        });
        cx.spawn(async move |cx| {
            if let Ok(res) = task.await
                && (!res.resolved_steam_ids.is_empty()
                    || !res.tiers.is_empty()
                    || !res.retry_keys.is_empty())
            {
                target.update(cx, |c, cx| {
                    for key in res.retry_keys {
                        c.enrichment_requested.remove(&key);
                    }
                    let changed = !res.resolved_steam_ids.is_empty() || !res.tiers.is_empty();
                    c.resolved_steam_ids.extend(res.resolved_steam_ids);
                    c.protondb.extend(res.tiers);
                    if changed {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

/// Show or hide the Stores page's deals (`iroriDeals`).
pub fn set_deals_shown(shown: bool, window: &mut Window, cx: &mut App) {
    crate::common::backend_op(cx, move |b| b.settings.update_app(|s| s.deals = shown));
    let message = if shown {
        t("manage.deals.shown_notice")
    } else {
        t("manage.deals.hidden_notice")
    };
    notify_info(message, window, cx);
}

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

fn deal_effective_steam_id<'a>(
    p: &'a CatalogProduct,
    resolved: &'a HashMap<String, String>,
) -> Option<&'a str> {
    p.steam_app_id
        .as_deref()
        .or_else(|| resolved.get(&p.id).map(String::as_str))
}

fn product_is_dlc(p: &CatalogProduct) -> bool {
    p.is_dlc || p.product_type.eq_ignore_ascii_case("dlc")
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
fn dedupe_cross_store(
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

fn store_label(store: DealStore, custom_name: Option<&str>) -> String {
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

fn store_short_label(store: DealStore, custom_name: Option<&str>) -> String {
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

fn store_display_for_key(key: &str) -> String {
    CANONICAL_DEAL_STORES
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, l)| (*l).to_string())
        .unwrap_or_else(|| key.to_string())
}

pub(super) fn tonal_button_variant(tone: Hsla, cx: &App) -> ButtonCustomVariant {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary, theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    ButtonCustomVariant::new(cx)
        .color(tone.opacity(0.16))
        .foreground(fg)
        .hover(tone.opacity(0.24))
        .active(tone.opacity(0.30))
        .shadow(false)
}

pub(super) fn tonal_badge(tone: Hsla, cx: &App) -> Div {
    let theme = cx.theme();
    let fg = legible(
        tone,
        &[theme.background, theme.secondary, theme.popover],
        TEXT_CONTRAST,
        cx,
    );
    h_flex()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(tone.opacity(0.15))
        .border_1()
        .border_color(tone.opacity(0.45))
        .text_xs()
        .font_semibold()
        .text_color(fg)
}

pub(super) fn neutral_badge(cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.muted.opacity(0.55))
        .border_1()
        .border_color(hairline_color(cx))
        .text_xs()
        .font_medium()
        .text_color(theme.muted_foreground)
}

pub(super) fn render_steam_review_badge(pct: u8, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = if pct >= 70 {
        theme.success
    } else if pct >= 40 {
        theme.warning
    } else {
        theme.danger
    };
    h_flex()
        .gap_1()
        .items_center()
        .flex_shrink_0()
        .text_xs()
        .font_semibold()
        .text_color(color)
        .child(StoreLogo::Steam.icon().size(rems(0.75)))
        .child(format!("{pct}%"))
        .into_any_element()
}

pub(super) fn render_proton_badge(tier: ProtonDbTier, cx: &App) -> Option<AnyElement> {
    if matches!(tier, ProtonDbTier::Unknown | ProtonDbTier::Pending) {
        return None;
    }
    let theme = cx.theme();
    let color = match tier {
        ProtonDbTier::Native => theme.info,
        ProtonDbTier::Platinum => theme.success,
        ProtonDbTier::Gold => theme.warning,
        ProtonDbTier::Silver | ProtonDbTier::Bronze => theme.muted_foreground,
        ProtonDbTier::Borked => theme.danger,
        ProtonDbTier::Pending | ProtonDbTier::Unknown => return None,
    };
    Some(
        h_flex()
            .gap_1()
            .items_center()
            .flex_shrink_0()
            .text_xs()
            .font_semibold()
            .text_color(color)
            .child(Icon::empty().data(PROTONDB_SVG).size(rems(0.75)))
            .child(tier.label())
            .into_any_element(),
    )
}

pub(super) fn discount_pill(percent: u32, at_low: bool, over_art: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let tone = if at_low { theme.warning } else { theme.success };
    let label = format!("-{percent}%");
    if over_art {
        h_flex()
            .gap_1()
            .items_center()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(black().opacity(if at_low { 0.86 } else { 0.84 }))
            .border_1()
            .border_color(tone.opacity(if at_low { 0.78 } else { 0.52 }))
            .font_family(theme.mono_font_family.clone())
            .text_xs()
            .font_bold()
            .text_color(tone)
            .when(at_low, |r| {
                r.child(Icon::new(IconName::TrendingDown).xsmall())
            })
            .child(label)
    } else {
        tonal_badge(tone, cx)
            .font_family(theme.mono_font_family.clone())
            .font_bold()
            .when(at_low, |r| {
                r.child(Icon::new(IconName::TrendingDown).xsmall())
            })
            .child(label)
    }
}

fn region_items(system_locale: Option<&str>) -> Vec<SelectChoice> {
    let auto_region = discounts::resolve_region("", system_locale);
    let mut items = vec![SelectChoice {
        value: "".into(),
        title: t_args("manage.deals.region.auto", &[("code", auto_region.code)]),
    }];
    items.extend(DEALS_REGIONS.iter().map(|r| SelectChoice {
        value: r.code.into(),
        title: r.label.into(),
    }));
    items
}

fn region_selected_index(setting: &str) -> IndexPath {
    let norm = setting.trim();
    let row = if norm.is_empty() || norm.eq_ignore_ascii_case("auto") {
        0
    } else {
        discounts::find_region(norm)
            .and_then(|target| DEALS_REGIONS.iter().position(|r| r.code == target.code))
            .map(|i| i + 1)
            .unwrap_or(0)
    };
    IndexPath::default().row(row)
}

/// The Deals tab of the Stores page.
pub(crate) struct DealsSection {
    embedded: bool,
    cache: Entity<DealsCache>,
    search: Entity<InputState>,
    alert_input: Entity<InputState>,
    region_select: Entity<SelectState<Vec<SelectChoice>>>,
    price_slider: Entity<SliderState>,
    scope_tab: DealsScopeTab,
    selected_stores: HashSet<String>,
    max_price_step: u32,
    sort: DealSort,
    hide_owned: bool,
    base_only: bool,
    historical_lows_only: bool,
    proton_only: bool,
    expanded_bundles: HashSet<String>,
    hidden_stores: Vec<String>,
    owned: HashSet<String>,
    shown: usize,
    visible: Vec<usize>,
    alt_offers: HashMap<String, Vec<CatalogProduct>>,
    cached_active_loaded: bool,
    cached_empty_products: bool,
    cached_failed: Vec<&'static str>,
    cached_available_stores: Vec<(String, String)>,
    cached_visible_products: Vec<CatalogProduct>,
    cached_shown: usize,
    selected_deal_id: Option<String>,
    editing_alert: bool,
    alert_on_low: bool,
    grid_width: Rc<Cell<Pixels>>,
    list_state: ListState,
    list_key: (DealsScopeTab, usize, bool, bool, bool, usize),
    list_count: usize,
    placeholder_language: String,
    images: Entity<LruImageCache>,
    search_debounce: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl DealsSection {
    #[cfg(test)]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, window, cx)
    }

    pub fn embedded(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(true, window, cx)
    }

    fn build(embedded: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cache = cache(cx);
        crate::i18n::register();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.deals.search")));
        let alert_input = cx.new(|cx| InputState::new(window, cx).placeholder("0.00"));
        let reg_setting = models(cx).settings.read(cx).app.deals_region.clone();
        let reg_choices = region_items(irori_ui::age_rating::system_locale());
        let reg_ix = region_selected_index(&reg_setting);
        let region_select = cx.new(|cx| SelectState::new(reg_choices, Some(reg_ix), window, cx));
        let price_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(PRICE_SLIDER_STEPS as f32)
                .step(1.0)
                .default_value(0.0)
        });
        let library = models(cx).library.clone();
        let settings = models(cx).settings.clone();
        let art = art_store(cx);
        let subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe_in(&cache, window, |this, _, window, cx| {
                this.refilter(cx);
                this.schedule_enrichment(window, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, s, window, cx| {
                let (setting, hide_owned_next, hidden_next) = {
                    let app = &s.read(cx).app;
                    (
                        app.deals_region.clone(),
                        app.deals_hide_owned,
                        app.deals_hidden_stores.clone(),
                    )
                };
                let target_region =
                    discounts::resolve_region(&setting, irori_ui::age_rating::system_locale());
                let reg_ix = region_selected_index(&setting);
                this.region_select.update(cx, |sel, cx| {
                    sel.set_selected_index(Some(reg_ix), window, cx)
                });
                if this.hide_owned != hide_owned_next || this.hidden_stores != hidden_next {
                    this.hide_owned = hide_owned_next;
                    this.hidden_stores = hidden_next;
                    this.shown = PAGE;
                    this.refilter(cx);
                    this.schedule_enrichment(window, cx);
                }
                if this.cache.read(cx).region_code != target_region.code {
                    if this.max_price_step != 0 {
                        this.max_price_step = 0;
                        this.price_slider
                            .update(cx, |s, cx| s.set_value(0.0, window, cx));
                    }
                    load(this.cache.clone(), target_region, false, cx);
                }
                cx.notify();
            }),
            cx.observe(&library, |this, _, cx| {
                let next_owned = owned_titles(cx);
                if next_owned != this.owned {
                    this.owned = next_owned;
                    if this.hide_owned {
                        this.refilter(cx);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&region_select, window, |_, _, e, _, cx| {
                let gpui_kit::component::select::SelectEvent::Confirm(val) = e;
                if let Some(code) = val {
                    let next = code.to_string();
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.deals_region = next);
                    });
                }
            }),
            cx.subscribe_in(
                &price_slider,
                window,
                |this, _, event: &SliderEvent, window, cx| {
                    let raw = match event {
                        SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
                    };
                    let step = raw.round().clamp(0.0, PRICE_SLIDER_STEPS as f32) as u32;
                    if step != this.max_price_step {
                        this.max_price_step = step;
                        this.apply_filter_change(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.shown = PAGE;
                        if this.scope_tab.is_deal_tab() {
                            this.refilter(cx);
                            let q = this.search.read(cx).value().to_string();
                            let cache = this.cache.clone();
                            let region = active_region(cx);
                            this.search_debounce = Some(cx.spawn_in(window, async move |_, cx| {
                                cx.background_executor().timer(SEARCH_DEBOUNCE).await;
                                let _ = cx.update(|_, cx| {
                                    run_global_search(cache, q, region, cx);
                                });
                            }));
                        } else {
                            this.search_debounce = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.search_debounce = None;
                        if this.scope_tab.is_deal_tab() {
                            let q = this.search.read(cx).value().to_string();
                            let region = active_region(cx);
                            run_global_search(this.cache.clone(), q, region, cx);
                        }
                    }
                    _ => {}
                },
            ),
        ];
        let initial_region = active_region(cx);
        let (initial_hide_owned, initial_hidden_stores) = {
            let app = &models(cx).settings.read(cx).app;
            (app.deals_hide_owned, app.deals_hidden_stores.clone())
        };
        if matches!(cache.read(cx).state, DealsState::Idle)
            || cache.read(cx).region_code != initial_region.code
        {
            load(cache.clone(), initial_region, false, cx);
        }
        let mut this = Self {
            embedded,
            cache,
            search,
            alert_input,
            region_select,
            price_slider,
            scope_tab: DealsScopeTab::Sales,
            selected_stores: HashSet::new(),
            max_price_step: 0,
            sort: DealSort::Featured,
            hide_owned: initial_hide_owned,
            base_only: true,
            historical_lows_only: false,
            proton_only: false,
            expanded_bundles: HashSet::new(),
            hidden_stores: initial_hidden_stores,
            owned: owned_titles(cx),
            shown: PAGE,
            visible: Vec::new(),
            alt_offers: HashMap::new(),
            cached_active_loaded: false,
            cached_empty_products: true,
            cached_failed: Vec::new(),
            cached_available_stores: Vec::new(),
            cached_visible_products: Vec::new(),
            cached_shown: PAGE,
            selected_deal_id: None,
            editing_alert: false,
            alert_on_low: true,
            grid_width: Rc::new(Cell::new(px(0.))),
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_key: (DealsScopeTab::Sales, 0, false, false, false, 0),
            list_count: 0,
            placeholder_language: irori_ui::i18n::language(),
            images: LruImageCache::with_budget(48, STORES_IMAGE_BUDGET_BYTES, cx),
            search_debounce: None,
            _subscriptions: subscriptions,
        };
        this.refilter(cx);
        this.schedule_enrichment(window, cx);
        this
    }

    pub(crate) fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.images
            .update(cx, |images, cx| images.clear(Some(window), cx));
    }

    pub(crate) fn open_wishlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scope_tab != DealsScopeTab::Wishlist {
            self.scope_tab = DealsScopeTab::Wishlist;
            self.editing_alert = false;
            self.apply_filter_change(window, cx);
        }
    }

    pub(super) fn wishlist_entry_for(
        &self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
        cx: &App,
    ) -> Option<WishlistEntry> {
        let c = self.cache.read(cx);
        c.wishlist
            .iter()
            .find(|w| wishlist_matches_product(w, p, resolved_steam_id))
            .cloned()
    }

    pub(super) fn select_deal(
        &mut self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        compact_modal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_deal_id = Some(p.id.clone());
        self.editing_alert = false;
        self.maybe_fetch_byok_history(p, region, cx);
        if compact_modal {
            self.open_compact_comparison_dialog(p, region, window, cx);
        }
        cx.notify();
    }

    fn maybe_fetch_byok_history(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        cx: &mut Context<Self>,
    ) {
        let Some(itad_id) = p.itad_id.clone() else {
            return;
        };
        let should_fetch = self.cache.update(cx, |c, _| {
            c.itad_key_saved
                && !c.history.contains_key(&itad_id)
                && c.history_requested.insert(itad_id.clone())
        });
        if !should_fetch {
            return;
        }
        let b = backend(cx);
        let target = self.cache.clone();
        let region_code = region.code;
        let id_for_req = itad_id.clone();
        let task = irori_ui::run(cx, async move {
            let Some(key) = b.itad_api_key().await else {
                return Ok(Vec::new());
            };
            discounts::itad_byok_history(&id_for_req, region, &key).await
        });
        cx.spawn(async move |_, cx| {
            if let Ok(series) = task.await
                && !series.is_empty()
            {
                target.update(cx, |c, cx| {
                    if c.region_code == region_code {
                        c.history.insert(itad_id, series);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn toggle_alert_editor(
        &mut self,
        existing: Option<&PriceAlert>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_alert = !self.editing_alert;
        if self.editing_alert {
            let val = existing
                .and_then(|a| a.target_cents)
                .map(|c| format!("{:.2}", c as f64 / 100.0))
                .unwrap_or_default();
            self.alert_on_low = existing.is_none_or(|a| a.alert_on_historical_low);
            self.alert_input
                .update(cx, |inp, cx| inp.set_value(val, window, cx));
        }
        cx.notify();
    }

    pub(super) fn toggle_wishlist_entry(
        &mut self,
        entry: WishlistEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = entry.title.clone();
        let b = backend(cx);
        let target = self.cache.clone();
        match b.toggle_deals_wishlist(entry) {
            Ok(added) => {
                let updated = b.deals_wishlist();
                target.update(cx, |c, cx| {
                    c.wishlist = updated;
                    c.recompute_displayable_wishlist_counts();
                    cx.notify();
                });
                let msg = if added {
                    t_args("manage.deals.wishlist.added", &[("title", &title)])
                } else {
                    t_args("manage.deals.wishlist.removed", &[("title", &title)])
                };
                notify_info(msg, window, cx);
                self.refilter(cx);
            }
            Err(e) => tracing::warn!("toggling deals wishlist: {e:#}"),
        }
    }

    pub(super) fn save_price_alert(
        &mut self,
        p: &CatalogProduct,
        resolved_steam_id: Option<&str>,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw = self.alert_input.read(cx).value().replace(',', ".");
        let target_cents = raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| (v * 100.0).round() as u64);
        let alert = PriceAlert {
            target_cents,
            currency: region.currency_code.to_string(),
            alert_on_historical_low: self.alert_on_low,
            last_notified_cents: None,
            last_notified_at: None,
        };
        let entry = WishlistEntry {
            key: wishlist_key_for_product(p, resolved_steam_id),
            title: p.title.clone(),
            steam_app_id: p
                .steam_app_id
                .clone()
                .or_else(|| resolved_steam_id.map(str::to_string)),
            gog_id: (p.store == DealStore::Gog
                && !p.id.starts_with("itad-")
                && !p.id.starts_with("cs-"))
            .then(|| p.id.clone()),
            itad_id: p.itad_id.clone(),
            image_url: p
                .cover_horizontal
                .clone()
                .or_else(|| p.cover_vertical.clone()),
            source: WishlistSource::Local,
            added_at: String::new(),
            alert: None,
        };
        let b = backend(cx);
        if let Err(e) = b.set_deals_price_alert(entry, alert) {
            tracing::warn!("saving deals price alert: {e:#}");
            return;
        }
        let updated = b.deals_wishlist();
        self.cache.update(cx, |c, cx| {
            c.wishlist = updated;
            c.recompute_displayable_wishlist_counts();
            cx.notify();
        });
        self.editing_alert = false;
        notify_info(t("manage.deals.alert.saved"), window, cx);
        self.refilter(cx);
    }

    pub(super) fn remove_price_alert(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        if let Err(e) = b.remove_deals_price_alert(key) {
            tracing::warn!("removing deals price alert: {e:#}");
            return;
        }
        let updated = b.deals_wishlist();
        self.cache.update(cx, |c, cx| {
            c.wishlist = updated;
            c.recompute_displayable_wishlist_counts();
            cx.notify();
        });
        self.editing_alert = false;
        notify_info(t("manage.deals.alert.removed"), window, cx);
    }

    pub(super) fn render_wishlist_sync_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let cache = self.cache.clone();
        let (_, steam_n, gog_n, local_n) = self.cache.read(cx).displayable_wishlist_counts;
        let summary: SharedString = {
            let mut parts = Vec::new();
            if steam_n > 0 {
                parts.push(format!("Steam · {steam_n}"));
            }
            if gog_n > 0 {
                parts.push(format!("GOG · {gog_n}"));
            }
            if local_n > 0 {
                parts.push(format!("Local · {local_n}"));
            }
            if parts.is_empty() {
                t("manage.deals.wishlist.sources")
            } else {
                parts.join("   ").into()
            }
        };
        h_flex()
            .w_full()
            .px_1()
            .py_0p5()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(muted).child(summary))
            .child(
                Button::new("deals-wishlist-sync")
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .label(t("manage.deals.wishlist.sync"))
                    .on_click(move |_, window, cx| {
                        let b = backend(cx);
                        let target = cache.clone();
                        let task = irori_ui::run(cx, async move {
                            let rep = b.sync_deals_wishlist().await?;
                            Ok((rep, b.deals_wishlist()))
                        });
                        window
                            .spawn(cx, async move |cx| {
                                if let Ok((rep, list)) = task.await {
                                    let _ = cx.update(|window, cx| {
                                        target.update(cx, |c, cx| {
                                            c.wishlist = list;
                                            c.wishlist_synced = true;
                                            c.recompute_displayable_wishlist_counts();
                                            cx.notify();
                                        });
                                        if rep.steam_private_or_empty {
                                            notify_info(
                                                t("manage.deals.wishlist.steam_private_hint"),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            notify_info(
                                                t("manage.deals.wishlist.synced"),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }
                            })
                            .detach();
                    }),
            )
            .into_any_element()
    }

    fn apply_filter_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = PAGE;
        self.list_state.scroll_to_reveal_item(0);
        self.refilter(cx);
        self.schedule_enrichment(window, cx);
        cx.notify();
    }

    pub(super) fn set_max_price_step(
        &mut self,
        step: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = step.min(PRICE_SLIDER_STEPS);
        self.max_price_step = clamped;
        self.price_slider
            .update(cx, |s, cx| s.set_value(clamped as f32, window, cx));
        self.apply_filter_change(window, cx);
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_stores.clear();
        self.max_price_step = 0;
        self.price_slider
            .update(cx, |s, cx| s.set_value(0.0, window, cx));
        self.sort = DealSort::Featured;
        self.historical_lows_only = false;
        self.proton_only = false;
        self.base_only = true;
        if !self.hide_owned {
            self.hide_owned = true;
            backend_op(cx, |b| {
                b.settings.update_app(|s| s.deals_hide_owned = true);
            });
        }
        self.search.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.cache.update(cx, |c, cx| {
            c.search_state = SearchState::Idle;
            cx.notify();
        });
        self.apply_filter_change(window, cx);
    }

    fn show_all_stores(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden_stores.clear();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.deals_hidden_stores.clear());
        });
        self.apply_filter_change(window, cx);
    }

    fn is_global_search_active(&self, cx: &App) -> bool {
        self.search.read(cx).value().trim().len() >= 2
    }

    fn with_active_products<R>(
        &self,
        cx: &App,
        f: impl FnOnce(&[CatalogProduct], &[&'static str]) -> R,
    ) -> Option<R> {
        let c = self.cache.read(cx);
        if self.is_global_search_active(cx)
            && let SearchState::Loaded {
                results, failed, ..
            } = &c.search_state
        {
            return Some(f(results.as_slice(), failed.as_slice()));
        }
        if let DealsState::Loaded {
            products,
            wishlist_extra,
            failed,
            ..
        } = &c.state
        {
            if self.scope_tab == DealsScopeTab::Wishlist && !wishlist_extra.is_empty() {
                let mut combined = Vec::with_capacity(products.len() + wishlist_extra.len());
                combined.extend(products.iter().cloned());
                combined.extend(wishlist_extra.iter().cloned());
                return Some(f(&combined, failed.as_slice()));
            }
            return Some(f(products.as_slice(), failed.as_slice()));
        }
        None
    }

    fn compute_available_stores(&self, products: &[CatalogProduct]) -> Vec<(String, String)> {
        let mut present_stores: HashMap<String, String> = HashMap::new();
        for p in products {
            let key = deal_store_key(p.store, p.store_name.as_deref());
            present_stores
                .entry(key)
                .or_insert_with(|| store_short_label(p.store, p.store_name.as_deref()));
        }
        let mut available_stores: Vec<(String, String)> = Vec::new();
        for &(k, lbl) in CANONICAL_DEAL_STORES {
            if present_stores.remove(k).is_some()
                || self.selected_stores.contains(k)
                || store_key_hidden(&self.hidden_stores, k)
            {
                available_stores.push((k.to_string(), lbl.to_string()));
            }
        }
        let mut extras: Vec<(String, String)> = present_stores.into_iter().collect();
        extras.sort_by(|a, b| a.1.cmp(&b.1));
        available_stores.extend(extras);
        for sel in &self.selected_stores {
            if !available_stores.iter().any(|(k, _)| k == sel) {
                available_stores.push((sel.clone(), store_display_for_key(sel)));
            }
        }
        available_stores
    }

    fn collect_visible_products(
        visible: &[usize],
        shown: usize,
        alt_offers: &HashMap<String, Vec<CatalogProduct>>,
        products: &[CatalogProduct],
    ) -> Vec<CatalogProduct> {
        visible
            .iter()
            .take(shown)
            .filter_map(|&i| products.get(i))
            .map(|raw| {
                alt_offers
                    .get(&raw.id)
                    .and_then(|v| v.first())
                    .cloned()
                    .unwrap_or_else(|| raw.clone())
            })
            .collect()
    }

    fn rebuild_visible_products(&mut self, cx: &App) {
        if let Some(vis) = self.with_active_products(cx, |products, _| {
            Self::collect_visible_products(&self.visible, self.shown, &self.alt_offers, products)
        }) {
            self.cached_visible_products = vis;
            self.cached_shown = self.shown;
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value();
        let global_search_active = self.is_global_search_active(cx);
        let region = active_region(cx);
        let max_price_major = price_step_to_major(self.max_price_step, region);
        let computed = self.with_active_products(cx, |products, failed| {
            let c = self.cache.read(cx);
            let mut raw = filter_and_sort_deals(
                products,
                &DealQuery {
                    scope_tab: self.scope_tab,
                    selected_stores: &self.selected_stores,
                    hidden_stores: &self.hidden_stores,
                    sort: self.sort,
                    query: &query,
                    global_search_active,
                    hide_owned: self.hide_owned,
                    base_only: self.base_only,
                    historical_lows_only: self.historical_lows_only,
                    proton_only: self.proton_only,
                    max_price_major,
                    region,
                    owned: &self.owned,
                    wishlist: &c.wishlist,
                    resolved_steam_ids: &c.resolved_steam_ids,
                    protondb: &c.protondb,
                },
            );
            // On Wishlist, always present active sales first, followed by regular-price
            // and upcoming items.
            if self.scope_tab == DealsScopeTab::Wishlist {
                raw.sort_by_key(|&i| {
                    let Some(p) = products.get(i) else {
                        return 2u8;
                    };
                    let pt = p.product_type.as_str();
                    if pt == "wishlist_upcoming" {
                        2u8
                    } else if pt == "wishlist_regular" || discount_percent(p) == 0 {
                        1u8
                    } else {
                        0u8
                    }
                });
            }
            let (deduped, alt_offers) =
                dedupe_cross_store(products, &raw, &c.resolved_steam_ids, region);
            let available_stores = self.compute_available_stores(products);
            let visible_products =
                Self::collect_visible_products(&deduped, self.shown, &alt_offers, products);
            let next_selected = if self.selected_deal_id.as_deref().is_some_and(|sel| {
                deduped
                    .iter()
                    .any(|&i| products.get(i).is_some_and(|p| p.id == sel))
            }) {
                self.selected_deal_id.clone()
            } else {
                deduped
                    .first()
                    .and_then(|&i| products.get(i))
                    .map(|p| p.id.clone())
            };
            (
                deduped,
                alt_offers,
                available_stores,
                visible_products,
                products.is_empty(),
                failed.to_vec(),
                next_selected,
            )
        });
        let Some((deduped, alt_offers, stores, visible_products, empty, failed, next_sel)) =
            computed
        else {
            self.visible.clear();
            self.alt_offers.clear();
            self.cached_active_loaded = false;
            self.cached_empty_products = true;
            self.cached_failed.clear();
            self.cached_available_stores.clear();
            self.cached_visible_products.clear();
            self.cached_shown = self.shown;
            return;
        };
        self.visible = deduped;
        self.alt_offers = alt_offers;
        self.cached_active_loaded = true;
        self.cached_empty_products = empty;
        self.cached_failed = failed;
        self.cached_available_stores = stores;
        self.cached_visible_products = visible_products;
        self.cached_shown = self.shown;
        self.selected_deal_id = next_sel;
    }

    /// Trailing actions rendered in Row 1 of the Stores hub bar when Deals is active.
    pub(crate) fn render_hub_actions(&self, _window: &Window, _cx: &App) -> Vec<AnyElement> {
        Vec::new()
    }

    fn schedule_enrichment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lookups = {
            let c = self.cache.read(cx);
            let mut lookups = Vec::new();
            self.with_active_products(cx, |products, _| {
                for &ix in self.visible.iter().take(self.shown) {
                    if let Some(p) = products.get(ix)
                        && !c.enrichment_requested.contains(&p.id)
                    {
                        let gog_id = (p.store == DealStore::Gog
                            && !p.id.starts_with("cs-")
                            && !p.id.starts_with("itad-"))
                        .then(|| p.id.clone());
                        lookups.push(ProtonDbLookup {
                            key: p.id.clone(),
                            title: p.title.clone(),
                            gog_id,
                            steam_app_id: p.steam_app_id.clone(),
                        });
                    }
                }
            });
            lookups
        };
        if !lookups.is_empty() {
            let target = self.cache.clone();
            window.defer(cx, move |_, cx| {
                enrich_visible(target, lookups, cx);
            });
        }
    }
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

pub(super) fn status_banner(
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: Option<SharedString>,
    message: SharedString,
    trailing: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let title_fg = legible(
        tone,
        &[cx.theme().background, cx.theme().secondary],
        TEXT_CONTRAST,
        cx,
    );
    let has_title = title.is_some();
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .gap_2p5()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .bg(tone.opacity(0.10))
        .border_1()
        .border_color(tone.opacity(0.32))
        .child(icon_halo(icon, tone, rems(1.5), cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .when_some(title, |col, title| {
                    col.child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(title_fg)
                            .child(title),
                    )
                })
                .child(
                    div()
                        .text_xs()
                        .when(!has_title, |el| el.font_medium())
                        .text_color(if has_title { muted } else { title_fg })
                        .child(message),
                ),
        )
        .children(trailing)
        .into_any_element()
}

fn store_key_hidden(hidden: &[String], key: &str) -> bool {
    hidden.iter().any(|h| h.trim().eq_ignore_ascii_case(key))
}

pub(super) fn render_price_group(
    p: &CatalogProduct,
    divergent_cur: Option<String>,
    strike_sm: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let final_text = display_money(p.price.final_money.as_ref(), &p.price.r#final);
    let base_text = if p.price.base.is_empty() && p.price.base_money.is_none() {
        String::new()
    } else {
        display_money(p.price.base_money.as_ref(), &p.price.base)
    };
    h_flex()
        .gap_1p5()
        .items_baseline()
        .flex_shrink_0()
        .when(!base_text.is_empty(), |row| {
            let strike = div()
                .font_family(mono.clone())
                .line_through()
                .text_color(muted)
                .child(base_text);
            row.child(if strike_sm {
                strike.text_sm()
            } else {
                strike.text_xs()
            })
        })
        .child(
            div()
                .font_family(mono)
                .text_sm()
                .font_bold()
                .child(final_text),
        )
        .when_some(divergent_cur, |row, cur| {
            row.child(neutral_badge(cx).child(cur))
        })
}

impl Render for DealsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.deals.search"), window, cx);
            });
            let setting = models(cx).settings.read(cx).app.deals_region.clone();
            let reg_choices = region_items(irori_ui::age_rating::system_locale());
            let reg_ix = region_selected_index(&setting);
            self.region_select.update(cx, |sel, cx| {
                sel.set_items(reg_choices, window, cx);
                sel.set_selected_index(Some(reg_ix), window, cx);
            });
        }

        let region = active_region(cx);
        let cache = self.cache.read(cx);
        let state = cache.state.clone();
        let search_state = cache.search_state.clone();
        let wishlist_count = cache.displayable_wishlist_counts.0;
        let (muted, primary, danger) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.primary, theme.danger)
        };

        let (free_games, bundles): (Arc<Vec<FreeGame>>, Arc<Vec<DealBundle>>) = match &state {
            DealsState::Loaded {
                free_games,
                bundles,
                ..
            } => (Arc::clone(free_games), Arc::clone(bundles)),
            _ => (Arc::new(Vec::new()), Arc::new(Vec::new())),
        };

        let standalone_header = (!self.embedded).then(|| {
            let actions = self.render_hub_actions(window, cx);
            h_flex()
                .w_full()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_base().font_bold().child(t("manage.deals.title")))
                .child(h_flex().gap_2().items_center().children(actions))
        });

        let global_active = self.is_global_search_active(cx);
        let search_loading = matches!(search_state, SearchState::Loading(_));
        let is_loading = matches!(state, DealsState::Loading);

        if self.cached_active_loaded && self.cached_shown != self.shown {
            self.rebuild_visible_products(cx);
        }
        struct ActiveDealsSnapshot {
            visible_products: Vec<CatalogProduct>,
            selected_product: Option<CatalogProduct>,
            failed: Vec<&'static str>,
            empty_products: bool,
            available_stores: Vec<(String, String)>,
        }
        let active_snapshot = self.cached_active_loaded.then(|| {
            let selected_product = self
                .selected_deal_id
                .as_deref()
                .and_then(|sel| {
                    self.cached_visible_products
                        .iter()
                        .find(|p| p.id == sel)
                        .cloned()
                })
                .or_else(|| self.cached_visible_products.first().cloned());
            ActiveDealsSnapshot {
                visible_products: self.cached_visible_products.clone(),
                selected_product,
                failed: self.cached_failed.clone(),
                empty_products: self.cached_empty_products,
                available_stores: self.cached_available_stores.clone(),
            }
        });

        let (pinned_toolbar, body): (Option<AnyElement>, AnyElement) =
            match (&state, active_snapshot) {
                (DealsState::Idle | DealsState::Loading, None) => (
                    None,
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(muted)
                        .child(Spinner::new().small())
                        .child(t("manage.deals.loading"))
                        .into_any_element(),
                ),
                (DealsState::Failed(message), None) => (
                    None,
                    status_banner(
                        "deals-error",
                        IconName::CircleAlert,
                        danger,
                        Some(t("manage.deals.failed")),
                        message.clone(),
                        None,
                        cx,
                    ),
                ),
                (DealsState::Unavailable, None) => (
                    None,
                    status_banner(
                        "deals-error",
                        IconName::WifiOff,
                        danger,
                        Some(t("manage.deals.failed")),
                        t("manage.deals.unavailable"),
                        Some(
                            Button::new("deals-unavailable-retry")
                                .outline()
                                .xsmall()
                                .rounded_full()
                                .icon(IconName::RefreshCw)
                                .label(t("manage.deals.reload"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    load(this.cache.clone(), region, true, cx);
                                }))
                                .into_any_element(),
                        ),
                        cx,
                    ),
                ),
                (
                    _,
                    Some(ActiveDealsSnapshot {
                        visible_products,
                        selected_product,
                        failed,
                        empty_products,
                        available_stores,
                    }),
                ) => {
                    let is_deal_tab = self.scope_tab.is_deal_tab();
                    let scope_tabs =
                        self.render_scope_tabs(free_games.len(), wishlist_count, bundles.len(), cx);
                    let filters_pop = is_deal_tab
                        .then(|| self.render_filters_popover(region, available_stores, window, cx));
                    let sort_pop = is_deal_tab.then(|| self.render_sort_popover(cx));
                    let cache_for_reload = self.cache.clone();

                    let command_bar = h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pb_2p5()
                        .border_b_1()
                        .border_color(hairline_color(cx))
                        .child(scope_tabs)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .child(
                                    h_flex()
                                        .w(rems(13.0))
                                        .gap_1p5()
                                        .items_center()
                                        .child(capsule_input(
                                            &self.search,
                                            Some(
                                                Icon::new(IconName::Search)
                                                    .xsmall()
                                                    .text_color(muted)
                                                    .into_any_element(),
                                            ),
                                            true,
                                            true,
                                            window,
                                            cx,
                                        ))
                                        .when(is_deal_tab && search_loading, |r| {
                                            r.child(Spinner::new().small())
                                        }),
                                )
                                .children(filters_pop)
                                .children(sort_pop)
                                .child(
                                    Button::new("deals-reload")
                                        .outline()
                                        .small()
                                        .rounded_full()
                                        .icon(IconName::RefreshCw)
                                        .tooltip(t("manage.deals.reload"))
                                        .accessibility_label(t("manage.deals.reload"))
                                        .disabled(is_loading)
                                        .on_click(move |_, _, cx| {
                                            load(cache_for_reload.clone(), region, true, cx);
                                        }),
                                ),
                        )
                        .into_any_element();

                    let window_w: f32 = window.viewport_size().width.into();
                    let show_side_panel =
                        is_deal_tab && selected_product.is_some() && window_w >= SIDE_PANEL_MIN_PX;
                    let compact_modal = !show_side_panel;
                    let search_q = self.search.read(cx).value().trim().to_lowercase();

                    let full_cols = card_grid_columns(&self.grid_width, 18.5, 4, window).max(1);
                    let bundle_cols = card_grid_columns(&self.grid_width, 22.0, 3, window).max(1);
                    let main_body: AnyElement = match self.scope_tab {
                        DealsScopeTab::Free => {
                            let filtered_free: Vec<FreeGame> = if search_q.is_empty() {
                                free_games.iter().cloned().collect()
                            } else {
                                free_games
                                    .iter()
                                    .filter(|g| {
                                        g.title.to_lowercase().contains(&search_q)
                                            || g.store
                                                .display_name()
                                                .to_lowercase()
                                                .contains(&search_q)
                                    })
                                    .cloned()
                                    .collect()
                            };
                            v_flex()
                                .id("deals-free-scroll")
                                .size_full()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(free_grid::render_free_grid(
                                    &filtered_free,
                                    full_cols,
                                    window,
                                    cx,
                                ))
                                .into_any_element()
                        }
                        DealsScopeTab::Bundles => {
                            let filtered_bundles: Vec<DealBundle> = if search_q.is_empty() {
                                bundles.iter().cloned().collect()
                            } else {
                                bundles
                                    .iter()
                                    .filter(|b| {
                                        b.title.to_lowercase().contains(&search_q)
                                            || b.store.to_lowercase().contains(&search_q)
                                            || b.games
                                                .iter()
                                                .any(|g| g.to_lowercase().contains(&search_q))
                                    })
                                    .cloned()
                                    .collect()
                            };
                            let view_for_bundles = cx.entity().downgrade();
                            v_flex()
                                .id("deals-bundles-scroll")
                                .size_full()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(bundles_view::render_bundles_grid(
                                    &filtered_bundles,
                                    bundle_cols,
                                    &self.expanded_bundles,
                                    view_for_bundles,
                                    cx,
                                ))
                                .into_any_element()
                        }
                        _ => {
                            let total = self.visible.len();
                            let has_active_chips = !self.selected_stores.is_empty()
                                || self.max_price_step > 0
                                || self.historical_lows_only
                                || self.proton_only
                                || !self.base_only
                                || !self.hidden_stores.is_empty();
                            let cols = card_grid_columns(
                                &self.grid_width,
                                18.5,
                                if show_side_panel { 3 } else { 4 },
                                window,
                            )
                            .max(1);

                            let left_pane: AnyElement = if visible_products.is_empty() {
                                let active_chips = self.render_active_chips(region, cx);
                                let wishlist_bar = (self.scope_tab == DealsScopeTab::Wishlist)
                                    .then(|| self.render_wishlist_sync_bar(cx));
                                let empty_icon = if self.scope_tab == DealsScopeTab::Wishlist {
                                    IconName::Star
                                } else {
                                    IconName::Tag
                                };
                                v_flex()
                                    .id("deals-empty-scroll")
                                    .size_full()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .gap_3()
                                    .children(wishlist_bar)
                                    .children(active_chips)
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .py_8()
                                            .gap_2p5()
                                            .items_center()
                                            .child(icon_halo(empty_icon, muted, rems(2.4), cx))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(muted)
                                                    .child(
                                                        if self.scope_tab == DealsScopeTab::Wishlist
                                                        {
                                                            t("manage.deals.wishlist.empty")
                                                        } else if global_active {
                                                            t("manage.deals.search_empty")
                                                        } else if empty_products {
                                                            t("manage.deals.none")
                                                        } else {
                                                            t("manage.deals.no_match")
                                                        },
                                                    ),
                                            )
                                            .when(has_active_chips, |col| {
                                                col.child(
                                                    tonal_pill_surface(
                                                        "deals-empty-reset",
                                                        false,
                                                        primary,
                                                        cx,
                                                    )
                                                    .debug_selector(|| "deals-empty-reset".into())
                                                    .h(rems(1.9))
                                                    .child(Icon::new(IconName::RotateCcw).xsmall())
                                                    .child(t("manage.deals.clear_filters"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.clear_filters(w, cx);
                                                        this.show_all_stores(w, cx);
                                                    })),
                                                )
                                            }),
                                    )
                                    .into_any_element()
                            } else {
                                self.render_deals_list(
                                    cols,
                                    compact_modal,
                                    region,
                                    total,
                                    visible_products,
                                    failed,
                                    has_active_chips,
                                    cx,
                                )
                            };

                            if show_side_panel && let Some(sel) = selected_product.as_ref() {
                                let side = self.render_comparison_panel(sel, region, window, cx);
                                h_flex()
                                    .size_full()
                                    .min_h_0()
                                    .gap_4()
                                    .child(div().flex_1().min_w_0().h_full().child(left_pane))
                                    .child(side)
                                    .into_any_element()
                            } else {
                                left_pane
                            }
                        }
                    };

                    (Some(command_bar), main_body)
                }
                (_, None) => (None, div().into_any_element()),
            };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .image_cache(self.images.clone())
            .children(standalone_header)
            .children(pinned_toolbar)
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

#[cfg(test)]
mod tests;
