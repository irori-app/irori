//! Stores -> Deals tab: Free to claim giveaways, regional country/currency
//! selection, global live search, Official vs Keyshops filtering, ProtonDB
//! compatibility badges with tooltips, and GG.deals price comparison.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, Global, Hsla,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    Task, Window, black, div, px, rems, white,
};
use irori_core::{DealsLayout, sort_key};
use irori_extras::anticheat;
use irori_extras::discounts::{
    self, CHEAPSHARK_EXTRA_STORES, CatalogLocale, CatalogProduct, DEALS_REGIONS, DealStore,
    DealsRegion, FreeGame, FreeStore, GgDealsPrice,
};
use irori_extras::wiki::{self, ProtonDbLookup, ProtonDbTier};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{CapsuleTab, CapsuleTabs, SectionTitle, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{
    backend_op, card, card_grid, card_grid_capped, notify_error, notify_success, wrapped_tooltip,
};

/// Top 5 storefronts shown as primary capsule tabs on the Deals bar.
const TOP_DEAL_STORES: &[(&str, &str)] = &[
    ("steam", "Steam"),
    ("gog", "GOG"),
    ("epic", "Epic"),
    ("gmg", "GMG"),
    ("fanatical", "Fanatical"),
];

/// Secondary official storefronts tucked inside the Stores menu.
fn extra_deal_stores() -> impl Iterator<Item = (&'static str, &'static str)> {
    CHEAPSHARK_EXTRA_STORES
        .iter()
        .filter(|(_, k, _)| !matches!(*k, "epic" | "fanatical"))
        .map(|(_, k, l)| (*k, *l))
        .chain(std::iter::once(("humble", "Humble")))
}

/// Deals rendered per "Show more" step.
const PAGE: usize = 40;
/// Cap on lazy per-batch ProtonDB/GG.deals lookups per page.
const ENRICH_BATCH: usize = 64;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);
const PROTONDB_SVG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/brand/protondb.svg"
));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DealSort {
    #[default]
    Featured,
    Discount,
    LowestPrice,
}

impl DealSort {
    const ALL: [DealSort; 3] = [
        DealSort::Featured,
        DealSort::Discount,
        DealSort::LowestPrice,
    ];

    fn id(self) -> &'static str {
        match self {
            DealSort::Featured => "featured",
            DealSort::Discount => "discount",
            DealSort::LowestPrice => "lowest_price",
        }
    }

    fn from_id(id: &str) -> Self {
        match id {
            "discount" => DealSort::Discount,
            "lowest_price" => DealSort::LowestPrice,
            _ => DealSort::Featured,
        }
    }

    fn label(self) -> SharedString {
        match self {
            DealSort::Featured => t("manage.deals.sort.featured"),
            DealSort::Discount => t("manage.deals.sort.discount"),
            DealSort::LowestPrice => t("manage.deals.sort.lowest_price"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ShopFilter {
    #[default]
    Official,
    All,
    Keyshops,
}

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

/// Session cache of deals, global search, ProtonDB tiers and GG.deals prices.
pub(crate) struct DealsCache {
    pub region_code: String,
    pub state: DealsState,
    search_state: SearchState,
    loaded_hidden: Vec<String>,
    resolved_steam_ids: HashMap<String, String>,
    protondb: HashMap<String, ProtonDbTier>,
    enrichment_requested: HashSet<String>,
    ggdeals: HashMap<String, GgDealsPrice>,
    ggdeals_requested: HashSet<String>,
    ggdeals_error: Option<SharedString>,
    ggdeals_key_saved: bool,
    anticheat_warmed: bool,
}

impl Default for DealsCache {
    fn default() -> Self {
        Self {
            region_code: String::new(),
            state: DealsState::Idle,
            search_state: SearchState::Idle,
            loaded_hidden: Vec::new(),
            resolved_steam_ids: HashMap::new(),
            protondb: HashMap::new(),
            enrichment_requested: HashSet::new(),
            ggdeals: HashMap::new(),
            ggdeals_requested: HashSet::new(),
            ggdeals_error: None,
            ggdeals_key_saved: false,
            anticheat_warmed: false,
        }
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
        c.anticheat_warmed = true;
        c.state = DealsState::Loaded {
            free_games: Arc::new(free_games),
            products: Arc::new(products),
            failed: Vec::new(),
        };
        cx.notify();
    });
}

fn active_region(cx: &App) -> &'static DealsRegion {
    let setting = &models(cx).settings.read(cx).app.deals_region;
    discounts::resolve_region(setting, irori_ui::age_rating::system_locale())
}

/// Interleave featured feeds round-robin so the first screen shows a mix of
/// Steam, GOG, Epic, GMG and Fanatical rather than hundreds from one store
/// first, deduplicating same-store duplicate titles (e.g. multiple SKU keys).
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
    let warm_ac = cfg!(target_os = "linux") && !entity.read(cx).anticheat_warmed;
    entity.update(cx, |c, cx| {
        if c.region_code != region.code {
            c.search_state = SearchState::Idle;
        }
        if c.region_code != region.code || force_refresh {
            c.ggdeals.clear();
            c.ggdeals_requested.clear();
            c.ggdeals_error = None;
        }
        c.ggdeals_error = None;
        c.region_code = region.code.to_string();
        c.loaded_hidden = hidden_stores.clone();
        c.state = DealsState::Loading;
        if warm_ac {
            c.anticheat_warmed = true;
        }
        cx.notify();
    });
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        if force_refresh {
            discounts::clear_cache().await;
        }
        let locale = CatalogLocale::from(region);
        let ac_warm = async {
            if warm_ac {
                let _ = anticheat::database().await;
            }
        };
        let show = |k: &str| !store_key_hidden(&hidden_stores, k);
        let cs_ids: Vec<&'static str> = CHEAPSHARK_EXTRA_STORES
            .iter()
            .filter(|(_, key, _)| show(key))
            .map(|(id, _, _)| *id)
            .collect();
        async fn opt_feed<F>(on: bool, f: F) -> anyhow::Result<Vec<CatalogProduct>>
        where
            F: std::future::Future<Output = anyhow::Result<Vec<CatalogProduct>>>,
        {
            if on { f.await } else { Ok(Vec::new()) }
        }

        let (free_res, steam, gog, gmg, humble, extra_official, key_saved, _) = futures::join!(
            discounts::free_games(region),
            opt_feed(show("steam"), discounts::steam_discounts(region)),
            opt_feed(show("gog"), discounts::gog_discounts(&locale, None)),
            opt_feed(
                show("gmg"),
                discounts::gmg_discounts(Some(region.currency_code))
            ),
            opt_feed(show("humble"), discounts::humble_discounts()),
            discounts::cheapshark_official_deals(&cs_ids),
            b.ggdeals_key_saved(),
            ac_warm,
        );
        Ok((free_res, steam, gog, gmg, humble, extra_official, key_saved))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        entity.update(cx, |c, cx| {
            // Ignore stale load if user switched regions while in flight.
            if c.region_code != region.code {
                return;
            }
            match result {
                Err(e) => c.state = DealsState::Failed(format!("{e:#}").into()),
                Ok((
                    (free_list, free_failed),
                    steam,
                    gog,
                    gmg,
                    humble,
                    extra_official,
                    key_saved,
                )) => {
                    c.ggdeals_key_saved = key_saved;
                    let mut groups = Vec::new();
                    let mut failed = free_failed;
                    for (name, feed) in [
                        ("Steam", steam),
                        ("GOG", gog),
                        ("GreenManGaming", gmg),
                        ("Humble", humble),
                    ] {
                        match feed {
                            Ok(list) if !list.is_empty() => groups.push(list),
                            Ok(_) => {}
                            Err(e) => {
                                tracing::warn!("deals from {name}: {e:#}");
                                failed.push(name);
                            }
                        }
                    }
                    match extra_official {
                        Ok(list) => {
                            let mut buckets: [Vec<CatalogProduct>; 3] = Default::default();
                            for item in list {
                                let i = match item.store {
                                    DealStore::Epic => 0,
                                    DealStore::Fanatical => 1,
                                    _ => 2,
                                };
                                buckets[i].push(item);
                            }
                            groups.extend(buckets.into_iter().filter(|g| !g.is_empty()));
                        }
                        Err(e) => {
                            tracing::warn!("deals from official partner stores: {e:#}");
                            failed.push("Other stores");
                        }
                    }
                    let steam_ids_by_title: HashMap<String, String> = groups
                        .iter()
                        .flat_map(|list| list.iter())
                        .filter(|p| p.store == DealStore::Steam)
                        .filter_map(|p| {
                            p.steam_app_id
                                .as_ref()
                                .map(|id| (sort_key(&p.title), id.clone()))
                        })
                        .collect();
                    if !steam_ids_by_title.is_empty() {
                        for list in &mut groups {
                            for p in list.iter_mut() {
                                if p.steam_app_id.is_none()
                                    && let Some(id) = steam_ids_by_title.get(&sort_key(&p.title))
                                {
                                    p.steam_app_id = Some(id.clone());
                                }
                            }
                        }
                    }
                    let products = interleave_featured(groups);
                    c.state = if products.is_empty() && free_list.is_empty() && failed.len() >= 4 {
                        DealsState::Unavailable
                    } else {
                        DealsState::Loaded {
                            free_games: Arc::new(free_list),
                            products: Arc::new(products),
                            failed,
                        }
                    };
                }
            }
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

fn enrich_visible(
    entity: Entity<DealsCache>,
    lookups: Vec<ProtonDbLookup>,
    gg_candidate_ids: Vec<String>,
    region: &'static DealsRegion,
    cx: &mut App,
) {
    let (missing_lookups, missing_ggdeals) = entity.update(cx, |c, _| {
        let mut req_lookups = Vec::new();
        for item in lookups {
            if req_lookups.len() < ENRICH_BATCH && c.enrichment_requested.insert(item.key.clone()) {
                req_lookups.push(item);
            }
        }
        let mut g_ids = Vec::new();
        if c.ggdeals_key_saved {
            for id in gg_candidate_ids {
                if g_ids.len() < ENRICH_BATCH && c.ggdeals_requested.insert(id.clone()) {
                    g_ids.push(id);
                }
            }
        }
        (req_lookups, g_ids)
    });

    if !missing_lookups.is_empty() {
        let target = entity.clone();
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

    if !missing_ggdeals.is_empty() {
        let b = backend(cx);
        let target = entity;
        let region_code = region.code;
        let task = irori_ui::run(cx, async move {
            let Some(key) = b.ggdeals_api_key().await else {
                return Ok(HashMap::new());
            };
            discounts::ggdeals_prices(&key, region, &missing_ggdeals).await
        });
        cx.spawn(async move |cx| match task.await {
            Ok(prices) => {
                target.update(cx, |c, cx| {
                    if c.region_code == region_code {
                        c.ggdeals_error = None;
                        if !prices.is_empty() {
                            c.ggdeals.extend(prices);
                        }
                        cx.notify();
                    }
                });
            }
            Err(e) => {
                tracing::warn!("GG.deals prices fetch failed: {e:#}");
                let msg: SharedString = format!("{e:#}").into();
                target.update(cx, |c, cx| {
                    if c.region_code == region_code {
                        c.ggdeals_error = Some(msg);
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
    window.push_notification(Notification::info(message), cx);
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

/// Whether a deal relates to a library title: exact match or edition/DLC prefix match.
pub(crate) fn relates_to_library(title: &str, owned: &HashSet<String>) -> bool {
    let key = sort_key(title);
    if owned.contains(&key) {
        return true;
    }
    owned.iter().any(|o| {
        o.chars().count() >= 4
            && key.starts_with(o.as_str())
            && key[o.len()..].starts_with([' ', ':', '-', '—', '–'])
    })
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

/// Canonical normalized key for a deal store, used by `iroriDealsHiddenStores`
/// and store filtering.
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
            Some(s) if !s.is_empty() => s.to_string(),
            _ => "other".into(),
        },
    }
}

/// Whether `store` (or its `custom_name`) is hidden by `hidden`.
pub(crate) fn is_deal_store_hidden(
    store: DealStore,
    custom_name: Option<&str>,
    hidden: &[String],
) -> bool {
    !hidden.is_empty() && store_key_hidden(hidden, &deal_store_key(store, custom_name))
}

fn is_top_five_store(store: DealStore) -> bool {
    use DealStore::*;
    matches!(store, Steam | Gog | Epic | Gmg | Fanatical)
}

/// Format a structured [`discounts::Money`] consistently, falling back to raw text.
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

/// Whether `p` is at its GG.deals historical low for `shop` (compares strictly
/// against the card's own price in Official/All modes).
pub(crate) fn deal_is_at_historical_low(
    p: &CatalogProduct,
    shop: ShopFilter,
    resolved_steam_ids: &HashMap<String, String>,
    ggdeals: &HashMap<String, GgDealsPrice>,
) -> bool {
    let Some(info) = deal_effective_steam_id(p, resolved_steam_ids).and_then(|id| ggdeals.get(id))
    else {
        return false;
    };
    match shop {
        ShopFilter::Official | ShopFilter::All => is_at_historical_low(
            product_final_cents(p, &info.currency),
            info.historical_retail_cents,
        ),
        ShopFilter::Keyshops => is_at_historical_low(
            info.keyshop_cents,
            info.historical_keyshop_cents
                .or(info.historical_retail_cents),
        ),
    }
}

fn matches_shop_filter(
    product: &CatalogProduct,
    shop: ShopFilter,
    ggdeals_key_saved: bool,
    ggdeals: &HashMap<String, GgDealsPrice>,
) -> bool {
    if !ggdeals_key_saved {
        return match shop {
            ShopFilter::All => true,
            ShopFilter::Official => matches!(
                product.store,
                DealStore::Steam | DealStore::Gog | DealStore::Epic
            ),
            ShopFilter::Keyshops => matches!(
                product.store,
                DealStore::Gmg | DealStore::Fanatical | DealStore::Humble | DealStore::Other
            ),
        };
    }
    match shop {
        ShopFilter::Official | ShopFilter::All => true,
        ShopFilter::Keyshops => product
            .steam_app_id
            .as_deref()
            .and_then(|id| ggdeals.get(id))
            .is_none_or(|p| p.keyshop.is_some()),
    }
}

pub(crate) struct DealQuery<'a> {
    pub store: Option<&'a str>,
    pub hidden_stores: &'a [String],
    pub shop: ShopFilter,
    pub sort: DealSort,
    pub query: &'a str,
    pub global_search_active: bool,
    pub library_related: bool,
    pub hide_owned: bool,
    pub historical_low_only: bool,
    pub owned: &'a HashSet<String>,
    pub ggdeals_key_saved: bool,
    pub ggdeals: &'a HashMap<String, GgDealsPrice>,
    pub resolved_steam_ids: &'a HashMap<String, String>,
}

pub(crate) fn filter_and_sort_deals(
    products: &[CatalogProduct],
    filter: &DealQuery<'_>,
) -> Vec<usize> {
    let q = filter.query.trim().to_lowercase();
    let any_top_visible = TOP_DEAL_STORES.iter().any(|(key, _)| {
        !filter
            .hidden_stores
            .iter()
            .any(|h| h.trim().eq_ignore_ascii_case(key))
    });
    let curated_featured = filter.store.is_none()
        && filter.sort == DealSort::Featured
        && !filter.global_search_active
        && q.is_empty()
        && any_top_visible;
    let mut ix: Vec<usize> = products
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !is_deal_store_hidden(p.store, p.store_name.as_deref(), filter.hidden_stores)
        })
        .filter(|(_, p)| {
            filter
                .store
                .is_none_or(|s| deal_store_key(p.store, p.store_name.as_deref()) == s)
        })
        .filter(|(_, p)| !curated_featured || is_top_five_store(p.store))
        .filter(|(_, p)| {
            matches_shop_filter(p, filter.shop, filter.ggdeals_key_saved, filter.ggdeals)
        })
        .filter(|(_, p)| {
            filter.global_search_active || q.is_empty() || p.title.to_lowercase().contains(&q)
        })
        .filter(|(_, p)| !filter.library_related || relates_to_library(&p.title, filter.owned))
        .filter(|(_, p)| !filter.hide_owned || !is_owned_base_game(&p.title, filter.owned))
        .filter(|(_, p)| {
            !filter.historical_low_only
                || !filter.ggdeals_key_saved
                || deal_is_at_historical_low(
                    p,
                    filter.shop,
                    filter.resolved_steam_ids,
                    filter.ggdeals,
                )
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
    }
    ix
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
    TOP_DEAL_STORES
        .iter()
        .copied()
        .chain(extra_deal_stores())
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| key.to_string())
}

fn open_external_url(url: &str, cx: &mut App) {
    if let Some(valid) = irori_ui::web_url(url) {
        cx.open_url(&valid);
    }
}

fn deal_title_link(p: &CatalogProduct, label: AnyElement) -> AnyElement {
    Link::new("open")
        .when_some(irori_ui::web_url(&p.store_link), |link, url| link.href(url))
        .child(label)
        .into_any_element()
}

fn protondb_tag_and_tip(tier: ProtonDbTier) -> Option<(Tag, SharedString)> {
    let (tag, tip) = match tier {
        ProtonDbTier::Native => (Tag::info(), t("manage.deals.protondb.native")),
        ProtonDbTier::Platinum => (Tag::success(), t("manage.deals.protondb.platinum")),
        ProtonDbTier::Gold => (Tag::warning(), t("manage.deals.protondb.gold")),
        ProtonDbTier::Silver => (Tag::secondary(), t("manage.deals.protondb.silver")),
        ProtonDbTier::Bronze => (Tag::secondary(), t("manage.deals.protondb.bronze")),
        ProtonDbTier::Borked => (Tag::danger(), t("manage.deals.protondb.borked")),
        ProtonDbTier::Pending | ProtonDbTier::Unknown => return None,
    };
    let badge = h_flex()
        .gap_1()
        .items_center()
        .child(Icon::empty().data(PROTONDB_SVG).xsmall())
        .child(tier.label());
    Some((tag.xsmall().child(badge), tip))
}

fn render_protondb_badge(
    id_prefix: &str,
    title: &str,
    steam_app_id: Option<&str>,
    tiers: &HashMap<String, ProtonDbTier>,
) -> Option<AnyElement> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let broken_ac = anticheat::cached_broken_anticheat(title, steam_app_id);
    let tier = steam_app_id.and_then(|id| tiers.get(id).copied());
    if tier.is_none() && !broken_ac {
        return None;
    }
    let proton_url = steam_app_id
        .map(discounts::protondb_app_url)
        .unwrap_or_else(|| discounts::protondb_search_url(title));
    let mut row = h_flex().gap_1().items_center();
    if let Some((tag, tip)) = tier.and_then(protondb_tag_and_tip) {
        let open_url = proton_url.clone();
        row = row.child(
            div()
                .id(ElementId::Name(format!("{id_prefix}-pdb").into()))
                .cursor_pointer()
                .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
                .on_click(move |_, _, cx| cx.open_url(&open_url))
                .child(tag),
        );
    }
    if broken_ac {
        let tip = t("manage.deals.anticheat_tooltip");
        row = row.child(
            div()
                .id(ElementId::Name(format!("{id_prefix}-ac").into()))
                .cursor_pointer()
                .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
                .on_click(move |_, _, cx| cx.open_url(&proton_url))
                .child(Tag::danger().xsmall().child(t("manage.deals.anticheat"))),
        );
    }
    Some(row.into_any_element())
}

fn open_ggdeals_key_dialog(
    cache_entity: Entity<DealsCache>,
    key_saved: bool,
    gg_browse_url: String,
    window: &mut Window,
    cx: &mut App,
) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t("manage.deals.ggdeals.key_placeholder"))
            .masked(true)
    });
    let weak_cache = cache_entity.downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
        let input = input.clone();
        let weak_cache = weak_cache.clone();
        let gg_browse_url = gg_browse_url.clone();
        let (border, muted_bg, muted_fg, primary, primary_fg, panel_bg, radius) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.muted.opacity(0.35),
                theme.muted_foreground,
                theme.primary,
                theme.primary_foreground,
                theme.group_box,
                theme.radius,
            )
        };
        dialog
            .title(t("manage.deals.ggdeals.dialog_title"))
            .child(if key_saved {
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .child(t("manage.deals.ggdeals.key_connected_description")),
                    )
                    .child(
                        Link::new("ggdeals-browse-connected")
                            .href(gg_browse_url)
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_sm()
                                    .child(t("manage.deals.ggdeals.browse_tooltip"))
                                    .child(Icon::new(IconName::ExternalLink).xsmall()),
                            ),
                    )
                    .into_any_element()
            } else {
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .child(t("manage.deals.ggdeals.dialog_description")),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .p_3()
                            .rounded(radius)
                            .border_1()
                            .border_color(border)
                            .bg(muted_bg)
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("manage.deals.ggdeals.step1")),
                                    )
                                    .child(
                                        Link::new("ggdeals-register")
                                            .href("https://gg.deals/register/")
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .text_sm()
                                                    .child(t("manage.deals.ggdeals.register_link"))
                                                    .child(
                                                        Icon::new(IconName::ExternalLink).xsmall(),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted_fg)
                                            .child(t("manage.deals.ggdeals.step2")),
                                    )
                                    .child(
                                        Link::new("ggdeals-get-key")
                                            .href("https://gg.deals/api/")
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .text_sm()
                                                    .child(t("manage.deals.ggdeals.get_key"))
                                                    .child(
                                                        Icon::new(IconName::ExternalLink).xsmall(),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .w_full()
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .gap_1()
                                                    .p_2()
                                                    .rounded(radius)
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(panel_bg)
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(Tag::info().xsmall().child("1"))
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(muted_fg)
                                                                    .child("gg.deals/api"),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded(radius)
                                                            .bg(primary)
                                                            .text_color(primary_fg)
                                                            .text_xs()
                                                            .font_semibold()
                                                            .child("Get Your API key"),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .gap_1()
                                                    .p_2()
                                                    .rounded(radius)
                                                    .border_1()
                                                    .border_color(border)
                                                    .bg(panel_bg)
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(Tag::info().xsmall().child("2"))
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(muted_fg)
                                                                    .child("Token"),
                                                            ),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .gap_2()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded(radius)
                                                            .border_1()
                                                            .border_color(border)
                                                            .justify_between()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(muted_fg)
                                                                    .child("mtCx••••••"),
                                                            )
                                                            .child(
                                                                h_flex()
                                                                    .gap_1()
                                                                    .items_center()
                                                                    .text_xs()
                                                                    .font_semibold()
                                                                    .text_color(primary)
                                                                    .child("COPY")
                                                                    .child(
                                                                        Icon::new(IconName::Copy)
                                                                            .xsmall(),
                                                                    ),
                                                            ),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("manage.deals.ggdeals.step3")),
                            ),
                    )
                    .child(Input::new(&input))
                    .into_any_element()
            })
            .footer({
                let save_input = input.clone();
                let save_cache = weak_cache.clone();
                let remove_cache = weak_cache.clone();
                let footer = DialogFooter::new();
                if key_saved {
                    footer.child(
                        Button::new("ggdeals-key-remove")
                            .outline()
                            .label(t("manage.deals.ggdeals.remove_key"))
                            .on_click(move |_, window, cx| {
                                let b = backend(cx);
                                let target = remove_cache.clone();
                                let task =
                                    irori_ui::run(
                                        cx,
                                        async move { b.set_ggdeals_api_key(None).await },
                                    );
                                window
                                    .spawn(cx, async move |cx| {
                                        let res = task.await;
                                        let _ = cx.update(|window, cx| match res {
                                            Ok(()) => {
                                                let _ = target.update(cx, |c, cx| {
                                                    c.ggdeals_key_saved = false;
                                                    c.ggdeals.clear();
                                                    c.ggdeals_requested.clear();
                                                    c.ggdeals_error = None;
                                                    cx.notify();
                                                });
                                                notify_success(
                                                    t("manage.deals.ggdeals.key_removed"),
                                                    window,
                                                    cx,
                                                );
                                                window.close_dialog(cx);
                                            }
                                            Err(e) => notify_error(
                                                t("manage.deals.ggdeals.key_save_failed"),
                                                &e,
                                                window,
                                                cx,
                                            ),
                                        });
                                    })
                                    .detach();
                            }),
                    )
                } else {
                    footer.child(
                        Button::new("ggdeals-key-save")
                            .primary()
                            .label(t("manage.deals.ggdeals.save_key"))
                            .on_click(move |_, window, cx| {
                                let val = save_input.read(cx).value().trim().to_string();
                                if val.is_empty() {
                                    return;
                                }
                                let b = backend(cx);
                                let target = save_cache.clone();
                                let task = irori_ui::run(cx, async move {
                                    b.set_ggdeals_api_key(Some(val)).await
                                });
                                window
                                    .spawn(cx, async move |cx| {
                                        let res = task.await;
                                        let _ = cx.update(|window, cx| match res {
                                            Ok(()) => {
                                                let _ = target.update(cx, |c, cx| {
                                                    c.ggdeals_key_saved = true;
                                                    c.ggdeals.clear();
                                                    c.ggdeals_requested.clear();
                                                    c.ggdeals_error = None;
                                                    cx.notify();
                                                });
                                                notify_success(
                                                    t("manage.deals.ggdeals.key_saved"),
                                                    window,
                                                    cx,
                                                );
                                                window.close_dialog(cx);
                                            }
                                            Err(e) => notify_error(
                                                t("manage.deals.ggdeals.key_save_failed"),
                                                &e,
                                                window,
                                                cx,
                                            ),
                                        });
                                    })
                                    .detach();
                            }),
                    )
                }
            })
    });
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

fn sort_items() -> Vec<SelectChoice> {
    DealSort::ALL
        .into_iter()
        .map(|s| SelectChoice {
            value: s.id().into(),
            title: s.label(),
        })
        .collect()
}

/// The deals tab of the Stores page.
pub(crate) struct DealsSection {
    cache: Entity<DealsCache>,
    search: Entity<InputState>,
    region_select: Entity<SelectState<Vec<SelectChoice>>>,
    sort_select: Entity<SelectState<Vec<SelectChoice>>>,
    store_filter: Option<String>,
    shop_filter: ShopFilter,
    sort: DealSort,
    library_related: bool,
    hide_owned: bool,
    historical_low_only: bool,
    hidden_stores: Vec<String>,
    owned: HashSet<String>,
    shown: usize,
    visible: Vec<usize>,
    grid_width: Rc<Cell<Pixels>>,
    placeholder_language: String,
    images: Entity<LruImageCache>,
    search_debounce: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl DealsSection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cache = cache(cx);
        crate::i18n::register();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.deals.search")));
        let reg_setting = models(cx).settings.read(cx).app.deals_region.clone();
        let reg_choices = region_items(irori_ui::age_rating::system_locale());
        let reg_ix = region_selected_index(&reg_setting);
        let region_select = cx.new(|cx| SelectState::new(reg_choices, Some(reg_ix), window, cx));
        let sort_choices = sort_items();
        let sort_select = cx.new(|cx| {
            SelectState::new(sort_choices, Some(IndexPath::default().row(0)), window, cx)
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
                let hide_owned_changed = this.hide_owned != hide_owned_next;
                let hidden_changed = this.hidden_stores != hidden_next;
                if hide_owned_changed || hidden_changed {
                    this.hide_owned = hide_owned_next;
                    this.hidden_stores = hidden_next;
                    if let Some(active) = this.store_filter.as_deref()
                        && this
                            .hidden_stores
                            .iter()
                            .any(|h| h.trim().eq_ignore_ascii_case(active))
                    {
                        this.store_filter = None;
                    }
                    this.shown = PAGE;
                    this.refilter(cx);
                    this.schedule_enrichment(window, cx);
                }
                let need_unhide_reload = {
                    let c = this.cache.read(cx);
                    matches!(c.state, DealsState::Loaded { .. })
                        && c.loaded_hidden.iter().any(|was_hidden| {
                            !this
                                .hidden_stores
                                .iter()
                                .any(|cur| cur.trim().eq_ignore_ascii_case(was_hidden))
                        })
                };
                if this.cache.read(cx).region_code != target_region.code || need_unhide_reload {
                    load(this.cache.clone(), target_region, false, cx);
                }
                cx.notify();
            }),
            cx.observe(&library, |this, _, cx| {
                let next_owned = owned_titles(cx);
                if next_owned != this.owned {
                    this.owned = next_owned;
                    if this.library_related || this.hide_owned {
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
            cx.subscribe_in(&sort_select, window, |this, _, e, window, cx| {
                let gpui_kit::component::select::SelectEvent::Confirm(val) = e;
                if let Some(id) = val {
                    this.sort = DealSort::from_id(id.as_ref());
                    this.shown = PAGE;
                    this.refilter(cx);
                    this.schedule_enrichment(window, cx);
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.shown = PAGE;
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
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.search_debounce = None;
                        let q = this.search.read(cx).value().to_string();
                        let region = active_region(cx);
                        run_global_search(this.cache.clone(), q, region, cx);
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
            cache,
            search,
            region_select,
            sort_select,
            store_filter: None,
            shop_filter: ShopFilter::Official,
            sort: DealSort::Featured,
            library_related: false,
            hide_owned: initial_hide_owned,
            historical_low_only: false,
            hidden_stores: initial_hidden_stores,
            owned: owned_titles(cx),
            shown: PAGE,
            visible: Vec::new(),
            grid_width: Rc::new(Cell::new(px(0.))),
            placeholder_language: irori_ui::i18n::language(),
            images: LruImageCache::new(96, cx),
            search_debounce: None,
            _subscriptions: subscriptions,
        };
        this.refilter(cx);
        this.schedule_enrichment(window, cx);
        this
    }

    fn apply_filter_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = PAGE;
        self.refilter(cx);
        self.schedule_enrichment(window, cx);
        cx.notify();
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store_filter = None;
        self.historical_low_only = false;
        self.library_related = false;
        self.shop_filter = ShopFilter::Official;
        self.search.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.cache.update(cx, |c, cx| {
            c.search_state = SearchState::Idle;
            cx.notify();
        });
        self.apply_filter_change(window, cx);
    }

    fn toggle_store_hidden(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut next = self.hidden_stores.clone();
        if let Some(pos) = next
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(&key))
        {
            next.remove(pos);
        } else {
            next.push(key.clone());
            if self
                .store_filter
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&key))
            {
                self.store_filter = None;
            }
        }
        self.hidden_stores = next.clone();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.deals_hidden_stores = next);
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

    fn active_products<'a>(
        &self,
        cx: &'a App,
    ) -> Option<(&'a [CatalogProduct], Vec<&'static str>)> {
        let c = self.cache.read(cx);
        if self.is_global_search_active(cx)
            && let SearchState::Loaded {
                results, failed, ..
            } = &c.search_state
        {
            return Some((results.as_slice(), failed.clone()));
        }
        if let DealsState::Loaded {
            products, failed, ..
        } = &c.state
        {
            return Some((products.as_slice(), failed.clone()));
        }
        None
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let Some((products, _)) = self.active_products(cx) else {
            self.visible.clear();
            return;
        };
        let query = self.search.read(cx).value();
        let global_search_active = self.is_global_search_active(cx);
        let c = self.cache.read(cx);
        let shop = if !c.ggdeals_key_saved && self.shop_filter == ShopFilter::Official {
            // Without a GG.deals key, "Official shops" falls back to all curated direct stores.
            ShopFilter::All
        } else {
            self.shop_filter
        };
        self.visible = filter_and_sort_deals(
            products,
            &DealQuery {
                store: self.store_filter.as_deref(),
                hidden_stores: &self.hidden_stores,
                shop,
                sort: self.sort,
                query: &query,
                global_search_active,
                library_related: self.library_related,
                hide_owned: self.hide_owned,
                historical_low_only: self.historical_low_only,
                owned: &self.owned,
                ggdeals_key_saved: c.ggdeals_key_saved,
                ggdeals: &c.ggdeals,
                resolved_steam_ids: &c.resolved_steam_ids,
            },
        );
    }

    fn schedule_enrichment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let region = active_region(cx);
        let (lookups, gg_ids) = {
            let c = self.cache.read(cx);
            let mut lookups = Vec::new();
            let mut gg_ids = Vec::new();
            let mut push_item = |key: String,
                                 title: String,
                                 gog_id: Option<String>,
                                 steam_app_id: Option<String>| {
                if let Some(id) = steam_app_id
                    .as_deref()
                    .or_else(|| c.resolved_steam_ids.get(&key).map(String::as_str))
                    && !id.is_empty()
                {
                    gg_ids.push(id.to_string());
                }
                if !c.enrichment_requested.contains(&key) {
                    lookups.push(ProtonDbLookup {
                        key,
                        title,
                        gog_id,
                        steam_app_id,
                    });
                }
            };
            if let DealsState::Loaded { free_games, .. } = &c.state {
                for g in free_games.iter() {
                    push_item(
                        format!("free:{}", g.id),
                        g.title.clone(),
                        (g.store == FreeStore::Gog).then(|| g.id.clone()),
                        g.steam_app_id.clone(),
                    );
                }
            }
            if let Some((products, _)) = self.active_products(cx) {
                for &ix in self.visible.iter().take(self.shown) {
                    if let Some(p) = products.get(ix) {
                        let gog_id = (p.store == DealStore::Gog && !p.id.starts_with("cs-"))
                            .then(|| p.id.clone());
                        push_item(
                            p.id.clone(),
                            p.title.clone(),
                            gog_id,
                            p.steam_app_id.clone(),
                        );
                    }
                }
            }
            (lookups, gg_ids)
        };
        if !lookups.is_empty() || !gg_ids.is_empty() {
            let target = self.cache.clone();
            window.defer(cx, move |_, cx| {
                enrich_visible(target, lookups, gg_ids, region, cx);
            });
        }
    }

    fn render_free_card(&self, g: &FreeGame, window: &mut Window, cx: &mut App) -> AnyElement {
        let (muted, muted_bg, radius, hover_border) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.primary.opacity(0.48),
            )
        };
        let width = rems(6.5);
        let art = g
            .image_url
            .as_ref()
            .and_then(|url| art_img(url, physical_width(width, window), false, cx));
        let free_key = format!("free:{}", g.id);
        let compat = {
            let cache = self.cache.read(cx);
            let steam_id = g
                .steam_app_id
                .as_deref()
                .or_else(|| cache.resolved_steam_ids.get(&free_key).map(String::as_str));
            render_protondb_badge(
                &format!("free-{}", g.id),
                &g.title,
                steam_id,
                &cache.protondb,
            )
        };
        let when_text: Option<SharedString> = g.ends_at.as_deref().map(|raw| {
            let day = irori_ui::dates::localized_day(raw);
            if g.upcoming {
                t_args("manage.deals.free.starts_on", &[("date", &day)])
            } else {
                t_args("manage.deals.free.until", &[("date", &day)])
            }
        });
        let claim_url = g.claim_url.clone();
        let claim_selector = format!("free-claim-{}", g.id);
        let claim_btn = {
            let btn = Button::new(ElementId::Name(format!("free-claim-{}", g.id).into()))
                .debug_selector(move || claim_selector.clone())
                .small()
                .rounded(px(999.))
                .icon(IconName::ExternalLink)
                .label(if g.upcoming {
                    t("manage.deals.free.view")
                } else {
                    t("manage.deals.free.claim")
                })
                .on_click(move |_, _, cx| {
                    open_external_url(&claim_url, cx);
                });
            if g.upcoming {
                btn.outline()
            } else {
                btn.primary()
            }
        };
        card(cx)
            .id(ElementId::Name(format!("free-{}", g.id).into()))
            .w(rems(18.5))
            .flex_shrink_0()
            .p_3()
            .gap_2p5()
            .when(g.upcoming, |c| c.opacity(0.82))
            .hover(move |s| s.border_color(hover_border).opacity(1.0))
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .min_w_0()
                    .child(
                        div()
                            .relative()
                            .w(width)
                            .h(rems(3.75))
                            .flex_shrink_0()
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .when_some(art, |this, img| {
                                this.child(
                                    img.size_full().rounded(radius).object_fit(ObjectFit::Cover),
                                )
                            })
                            .when_some(compat, |this, badge| {
                                this.child(div().absolute().bottom_1().right_1().child(badge))
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .overflow_hidden()
                                    .child(if g.upcoming {
                                        Tag::secondary()
                                            .xsmall()
                                            .child(t("manage.deals.free.coming_soon"))
                                    } else {
                                        Tag::success().xsmall().child(t("manage.deals.free.badge"))
                                    })
                                    .child(Tag::secondary().xsmall().child(g.store.display_name())),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .child(g.title.clone()),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .items_center()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .when_some(g.original_price.as_ref(), |row, price| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .line_through()
                                        .text_color(muted)
                                        .flex_shrink_0()
                                        .child(price.clone()),
                                )
                            })
                            .when_some(when_text, |row, when| {
                                row.child(div().text_xs().text_color(muted).truncate().child(when))
                            }),
                    )
                    .child(claim_btn),
            )
            .into_any_element()
    }
}

pub(crate) fn is_at_historical_low(
    current_cents: Option<u64>,
    historical_cents: Option<u64>,
) -> bool {
    let (Some(cur), Some(low)) = (current_cents, historical_cents) else {
        return false;
    };
    low > 0 && cur <= low.saturating_add(1)
}

fn product_final_cents(p: &CatalogProduct, expected_currency: &str) -> Option<u64> {
    let m = p.price.final_money.as_ref()?;
    if !m.currency.trim().eq_ignore_ascii_case(expected_currency) {
        return None;
    }
    let amt: f64 = m.amount.trim().parse().ok()?;
    (amt.is_finite() && amt >= 0.0).then(|| (amt * 100.0).round() as u64)
}

fn historical_low_pill(success: Hsla) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(success.opacity(0.14))
        .border_1()
        .border_color(success.opacity(0.36))
        .text_xs()
        .font_semibold()
        .text_color(success)
        .child(t("manage.deals.historical_low_badge"))
}

fn discount_pill(percent: u32, at_low: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let (bg, fg) = if at_low {
        (theme.primary, theme.primary_foreground)
    } else {
        (theme.success, theme.success_foreground)
    };
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_bold()
        .text_color(fg)
        .child(t_args(
            "manage.deals.discount",
            &[("percent", &percent.to_string())],
        ))
}

fn capsule_btn(
    id: &'static str,
    icon: Option<IconName>,
    label: SharedString,
    active: bool,
) -> Button {
    let btn = Button::new(id)
        .debug_selector(move || id.to_string())
        .small()
        .rounded(px(999.))
        .label(label);
    let btn = match icon {
        Some(ic) => btn.icon(ic),
        None if active => btn.icon(IconName::Check),
        None => btn,
    };
    if active { btn.primary() } else { btn.outline() }
}

fn store_key_hidden(hidden: &[String], key: &str) -> bool {
    hidden.iter().any(|h| h.trim().eq_ignore_ascii_case(key))
}

fn render_price_group(
    p: &CatalogProduct,
    divergent_cur: Option<String>,
    strike_sm: bool,
    muted: Hsla,
) -> Div {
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
            let strike = div().line_through().text_color(muted).child(base_text);
            row.child(if strike_sm {
                strike.text_sm()
            } else {
                strike.text_xs()
            })
        })
        .child(div().text_base().font_bold().child(final_text))
        .when_some(divergent_cur, |row, cur| {
            row.child(Tag::secondary().xsmall().child(cur))
        })
}

impl DealsSection {
    fn resolve_deal_meta(
        &self,
        mode: &str,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        cx: &App,
    ) -> (Option<AnyElement>, Option<AnyElement>, bool) {
        let cache = self.cache.read(cx);
        let eff_steam_id =
            deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
        let compat = render_protondb_badge(
            &format!("{mode}-{}", p.id),
            &p.title,
            eff_steam_id.as_deref(),
            &cache.protondb,
        );
        let gg_url = eff_steam_id
            .as_deref()
            .and_then(|id| cache.ggdeals.get(id))
            .and_then(|g| g.url.clone())
            .unwrap_or_else(|| discounts::gg_deals_search_url(&p.title, region));
        let (gg_line, at_low) = self
            .render_ggdeals_line(mode, p, eff_steam_id.as_deref(), gg_url, &cache.ggdeals, cx)
            .map_or((None, false), |(el, low)| (Some(el), low));
        (compat, gg_line, at_low)
    }

    fn render_stores_menu_button(
        &self,
        dynamic_extras: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (view, hidden, active) = (
            cx.entity().downgrade(),
            self.hidden_stores.clone(),
            self.store_filter.clone(),
        );
        let hidden_n = hidden.len().to_string();
        let label = if hidden.is_empty() {
            t("manage.deals.stores_menu")
        } else {
            t_args("manage.deals.stores_menu_hidden", &[("count", &hidden_n)])
        };
        let extra_active = active.as_deref().is_some_and(|a| {
            !TOP_DEAL_STORES
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case(a))
        });
        let mut extras: Vec<(String, String)> = extra_deal_stores()
            .map(|(k, l)| (k.to_string(), l.to_string()))
            .chain(dynamic_extras)
            .collect();
        for h in &hidden {
            let hk = h.trim().to_ascii_lowercase();
            if !hk.is_empty()
                && !TOP_DEAL_STORES.iter().any(|(k, _)| *k == hk)
                && !extras.iter().any(|(ek, _)| *ek == hk)
            {
                extras.push((hk.clone(), store_display_for_key(&hk)));
            }
        }
        let btn_active = extra_active || !hidden.is_empty();
        capsule_btn(
            "deals-stores-menu",
            Some(IconName::SlidersHorizontal),
            label,
            btn_active,
        )
        .dropdown_menu(move |mut menu, window, cx| {
            let add_toggle =
                |menu: PopupMenu, key: String, name: String| {
                    let (checked, v) = (!store_key_hidden(&hidden, &key), view.clone());
                    menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                        move |_, w, cx| {
                            let _ = v.update(cx, |this, cx| {
                                this.toggle_store_hidden(key.clone(), w, cx)
                            });
                        },
                    ))
                };
            for (k, n) in TOP_DEAL_STORES {
                menu = add_toggle(menu, (*k).into(), (*n).into());
            }
            menu = menu.separator();
            for (k, n) in &extras {
                menu = add_toggle(menu, k.clone(), n.clone());
            }
            let visible: Vec<_> = extras
                .iter()
                .filter(|(k, _)| !store_key_hidden(&hidden, k))
                .cloned()
                .collect();
            if !visible.is_empty() {
                let (v_sub, active_sub) = (view.clone(), active.clone());
                let icon = Some(Icon::new(IconName::Store));
                let lbl = t("manage.deals.stores_filter_other");
                menu = menu.separator().submenu_with_icon(
                    icon,
                    lbl,
                    window,
                    cx,
                    move |mut sub, _, _| {
                        for (k, name) in &visible {
                            let (k, v) = (k.clone(), v_sub.clone());
                            let sel = active_sub
                                .as_deref()
                                .is_some_and(|a| a.eq_ignore_ascii_case(&k));
                            sub = sub.item(PopupMenuItem::new(name.clone()).checked(sel).on_click(
                                move |_, w, cx| {
                                    let _ = v.update(cx, |this, cx| {
                                        this.store_filter = Some(k.clone());
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                            ));
                        }
                        sub
                    },
                );
            }
            if !hidden.is_empty() {
                let v = view.clone();
                let lbl = t("manage.deals.show_all_stores");
                menu = menu
                    .separator()
                    .item(PopupMenuItem::new(lbl).on_click(move |_, w, cx| {
                        let _ = v.update(cx, |this, cx| this.show_all_stores(w, cx));
                    }));
            }
            menu
        })
        .into_any_element()
    }

    fn render_more_filters_button(
        &self,
        ggdeals_key_saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (view, lib_rel, shop) = (
            cx.entity().downgrade(),
            self.library_related,
            self.shop_filter,
        );
        let active =
            usize::from(lib_rel) + usize::from(ggdeals_key_saved && shop != ShopFilter::Official);
        let n = active.to_string();
        let label = if active > 0 {
            t_args("manage.deals.more_filters_active", &[("count", &n)])
        } else {
            t("manage.deals.more_filters")
        };
        capsule_btn(
            "deals-more-filters",
            Some(IconName::ListFilter),
            label,
            active > 0,
        )
        .dropdown_menu(move |mut menu, _, _| {
            let v = view.clone();
            menu = menu.item(
                PopupMenuItem::new(t("manage.deals.library_related"))
                    .checked(lib_rel)
                    .on_click(move |_, w, cx| {
                        let _ = v.update(cx, |this, cx| {
                            this.library_related = !this.library_related;
                            this.apply_filter_change(w, cx);
                        });
                    }),
            );
            if ggdeals_key_saved {
                menu = menu.separator();
                for (opt, lbl) in [
                    (ShopFilter::Official, t("manage.deals.shop_type.official")),
                    (ShopFilter::All, t("manage.deals.shop_type.all")),
                    (ShopFilter::Keyshops, t("manage.deals.shop_type.keyshops")),
                ] {
                    let v = view.clone();
                    menu = menu.item(PopupMenuItem::new(lbl).checked(shop == opt).on_click(
                        move |_, w, cx| {
                            let _ = v.update(cx, |this, cx| {
                                this.shop_filter = opt;
                                this.apply_filter_change(w, cx);
                            });
                        },
                    ));
                }
            }
            menu
        })
        .into_any_element()
    }

    fn render_ggdeals_line(
        &self,
        mode: &str,
        p: &CatalogProduct,
        steam_app_id: Option<&str>,
        gg_url: String,
        ggdeals: &HashMap<String, GgDealsPrice>,
        cx: &App,
    ) -> Option<(AnyElement, bool)> {
        let info = steam_app_id.and_then(|id| ggdeals.get(id))?;
        let (muted, success) = (cx.theme().muted_foreground, cx.theme().success);
        let card_cents = product_final_cents(p, &info.currency);
        let muted_xs = |text: SharedString| div().text_xs().text_color(muted).child(text);
        let low_part = |low_cents: Option<u64>, low_str: Option<&str>, at_low: bool| {
            if low_cents == Some(0) {
                Some(
                    muted_xs(t("manage.deals.previously_free"))
                        .italic()
                        .into_any_element(),
                )
            } else if at_low {
                Some(historical_low_pill(success).into_any_element())
            } else {
                low_str.map(|l| {
                    muted_xs(t_args("manage.deals.low_short", &[("price", l)])).into_any_element()
                })
            }
        };
        let keyshop_el = info.keyshop.as_deref().map(|k| {
            muted_xs(t_args(
                "manage.deals.ggdeals.keyshop_price",
                &[("price", k)],
            ))
        });
        let (at_low, content): (bool, AnyElement) = match self.shop_filter {
            ShopFilter::Official => {
                let low = is_at_historical_low(card_cents, info.historical_retail_cents);
                (
                    low,
                    low_part(
                        info.historical_retail_cents,
                        info.historical_retail.as_deref(),
                        low,
                    )?,
                )
            }
            ShopFilter::Keyshops => {
                let lc = info
                    .historical_keyshop_cents
                    .or(info.historical_retail_cents);
                let low = is_at_historical_low(info.keyshop_cents, lc);
                let ls = info
                    .historical_keyshop
                    .as_deref()
                    .or(info.historical_retail.as_deref());
                let lp = low_part(lc, ls, low);
                if keyshop_el.is_none() && lp.is_none() {
                    return None;
                }
                let row = h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(keyshop_el)
                    .children(lp);
                (low, row.into_any_element())
            }
            ShopFilter::All => {
                let low = is_at_historical_low(card_cents, info.historical_retail_cents);
                let retail_el = if low {
                    Some(historical_low_pill(success).into_any_element())
                } else {
                    info.retail
                        .as_deref()
                        .filter(|_| info.retail_cents != card_cents)
                        .map(|r| {
                            muted_xs(t_args(
                                "manage.deals.ggdeals.official_price",
                                &[("price", r)],
                            ))
                            .into_any_element()
                        })
                };
                if retail_el.is_none() && keyshop_el.is_none() {
                    return None;
                }
                let row = h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(retail_el)
                    .children(keyshop_el);
                (low, row.into_any_element())
            }
        };
        let tip = t("manage.deals.ggdeals.compare_tooltip");
        let el = div()
            .id(ElementId::Name(format!("ggline-{mode}-{}", p.id).into()))
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
            .on_click(move |_, _, cx| cx.open_url(&gg_url))
            .child(content)
            .into_any_element();
        Some((el, at_low))
    }

    fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = rems(18.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window), false, cx));
        let (muted, muted_bg, hover_border, success) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.muted,
                theme.primary.opacity(0.48),
                theme.success,
            )
        };
        let percent = discount_percent(p);
        let (compat, gg_line, at_low) = self.resolve_deal_meta("grid", p, region, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
        let art_selector = format!("deal-grid-art-{}", p.id);
        let title_el = deal_title_link(
            p,
            div()
                .text_sm()
                .font_semibold()
                .line_clamp(2)
                .min_h(rems(2.5))
                .child(p.title.clone())
                .into_any_element(),
        );
        let install_tip = t("manage.deals.installable_tooltip");

        card(cx)
            .id(ElementId::Name(format!("deal-grid-{}", p.id).into()))
            .p_0()
            .gap_0()
            .overflow_hidden()
            .hover(move |s| s.border_color(hover_border))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(9.5))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(muted_bg)
                    .child(
                        div()
                            .id(ElementId::Name(format!("grid-art-{}", p.id).into()))
                            .debug_selector(move || art_selector.clone())
                            .absolute()
                            .inset_0()
                            .cursor_pointer()
                            .when_some(art, |this, img| {
                                this.child(img.size_full().object_fit(ObjectFit::Cover))
                            })
                            .on_click(move |_, _, cx| open_external_url(&cover_link, cx)),
                    )
                    .child(
                        h_flex()
                            .id(ElementId::Name(format!("grid-store-{}", p.id).into()))
                            .absolute()
                            .top_2()
                            .left_2()
                            .gap_1()
                            .items_center()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(black().opacity(0.78))
                            .text_xs()
                            .font_semibold()
                            .text_color(white())
                            .child(store_short_label(p.store, p.store_name.as_deref()))
                            .when(installable_natively, |r| {
                                r.tooltip(move |window, cx| {
                                    wrapped_tooltip(install_tip.clone(), window, cx)
                                })
                                .child(Icon::new(IconName::Download).xsmall().text_color(success))
                            }),
                    )
                    .when(percent > 0, |this| {
                        this.child(
                            discount_pill(percent, at_low, cx)
                                .absolute()
                                .top_2()
                                .right_2(),
                        )
                    })
                    .when_some(compat, |this, badges| {
                        this.child(div().absolute().bottom_2().right_2().child(badges))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .p_3()
                    .gap_2p5()
                    .justify_between()
                    .child(v_flex().gap_1().child(title_el).when(in_library, |col| {
                        col.child(
                            h_flex()
                                .child(Tag::info().xsmall().child(t("manage.deals.in_library"))),
                        )
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_end()
                            .justify_between()
                            .min_w_0()
                            .child(div().min_w_0().children(gg_line))
                            .child(render_price_group(p, divergent_cur, false, muted)),
                    ),
            )
            .into_any_element()
    }

    fn render_deal_list(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = rems(10.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window), false, cx));
        let (muted, muted_bg, radius, border, group_box, hover_border, success) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.border,
                theme.group_box,
                theme.primary.opacity(0.48),
                theme.success,
            )
        };
        let percent = discount_percent(p);
        let (compat, gg_line, at_low) = self.resolve_deal_meta("list", p, region, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
        let title_el = deal_title_link(
            p,
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(p.title.clone())
                .into_any_element(),
        );

        h_flex()
            .id(ElementId::Name(format!("deal-list-{}", p.id).into()))
            .w_full()
            .items_center()
            .gap_4()
            .px_4()
            .py_3()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(group_box)
            .hover(move |s| s.border_color(hover_border))
            .child(
                div()
                    .id(ElementId::Name(format!("list-art-{}", p.id).into()))
                    .w(width)
                    .h(rems(5.2))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .rounded(radius)
                    .overflow_hidden()
                    .bg(muted_bg)
                    .when_some(art, |this, img| {
                        this.child(img.size_full().rounded(radius).object_fit(ObjectFit::Cover))
                    })
                    .on_click(move |_, _, cx| open_external_url(&cover_link, cx)),
            )
            .child(
                v_flex().flex_1().min_w_0().gap_1().child(title_el).child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .child(store_label(p.store, p.store_name.as_deref()))
                                .when(installable_natively, |r| {
                                    r.child(
                                        Icon::new(IconName::Download).xsmall().text_color(success),
                                    )
                                }),
                        )
                        .when(in_library, |r| {
                            r.child(Tag::info().xsmall().child(t("manage.deals.in_library")))
                        })
                        .children(compat)
                        .children(gg_line),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .items_center()
                    .when(percent > 0, |this| {
                        this.child(discount_pill(percent, at_low, cx))
                    })
                    .child(render_price_group(p, divergent_cur, true, muted)),
            )
            .into_any_element()
    }
}

fn owned_titles(cx: &App) -> HashSet<String> {
    models(cx)
        .library
        .read(cx)
        .snapshot
        .games
        .iter()
        .map(|g| sort_key(&g.title))
        .collect()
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
            let sort_choices = sort_items();
            let sort_ix = DealSort::ALL
                .iter()
                .position(|&s| s == self.sort)
                .unwrap_or(0);
            self.sort_select.update(cx, |sel, cx| {
                sel.set_items(sort_choices, window, cx);
                sel.set_selected_index(Some(IndexPath::default().row(sort_ix)), window, cx);
            });
        }

        let region = active_region(cx);
        let layout = models(cx).settings.read(cx).app.deals_layout;
        let cache = self.cache.read(cx);
        let state = cache.state.clone();
        let search_state = cache.search_state.clone();
        let ggdeals_key_saved = cache.ggdeals_key_saved;
        let ggdeals_error = cache.ggdeals_error.clone();
        let muted = cx.theme().muted_foreground;

        let free_strip: Option<AnyElement> = match &state {
            DealsState::Loaded { free_games, .. } if !free_games.is_empty() => {
                let now_n = free_games.iter().filter(|g| !g.upcoming).count();
                let soon_n = free_games.len().saturating_sub(now_n);
                let (now_s, soon_s) = (now_n.to_string(), soon_n.to_string());
                let summary = if soon_n > 0 {
                    t_args(
                        "manage.deals.free.summary_both",
                        &[("now", &now_s), ("soon", &soon_s)],
                    )
                } else {
                    t_args("manage.deals.free.summary_now", &[("count", &now_s)])
                };
                let cards: Vec<AnyElement> = free_games
                    .iter()
                    .map(|g| self.render_free_card(g, window, cx))
                    .collect();
                Some(
                    v_flex()
                        .gap_3()
                        .child(
                            SectionTitle::new(t("manage.deals.free.title"))
                                .trailing(div().text_xs().text_color(muted).child(summary)),
                        )
                        .child(
                            h_flex()
                                .id("free-claim-shelf")
                                .gap_3()
                                .pb_1()
                                .overflow_x_scrollbar()
                                .children(cards),
                        )
                        .into_any_element(),
                )
            }
            _ => None,
        };

        let gg_browse_url = discounts::gg_deals_browse_url(region);
        let cache_for_dialog = self.cache.clone();
        let header_actions = h_flex()
            .gap_2()
            .flex_wrap()
            .items_center()
            .child(div().w(rems(13.)).child(Select::new(&self.region_select)))
            .child(
                Button::new("deals-ggdeals-key")
                    .outline()
                    .small()
                    .rounded(px(999.))
                    .icon(IconName::KeyRound)
                    .tooltip(t("manage.deals.ggdeals.key_tooltip"))
                    .label(if ggdeals_key_saved {
                        t("manage.deals.ggdeals.key_active")
                    } else {
                        t("manage.deals.ggdeals.key_button")
                    })
                    .on_click(move |_, window, cx| {
                        open_ggdeals_key_dialog(
                            cache_for_dialog.clone(),
                            ggdeals_key_saved,
                            gg_browse_url.clone(),
                            window,
                            cx,
                        );
                    }),
            )
            .child(
                Button::new("deals-reload")
                    .outline()
                    .small()
                    .rounded(px(999.))
                    .icon(IconName::RefreshCw)
                    .label(t("manage.deals.reload"))
                    .disabled(matches!(state, DealsState::Loading))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        load(this.cache.clone(), region, true, cx);
                    })),
            );

        let global_active = self.is_global_search_active(cx);
        let search_loading = matches!(search_state, SearchState::Loading(_));
        struct ActiveDealsSnapshot {
            visible_products: Vec<CatalogProduct>,
            failed: Vec<&'static str>,
            empty_products: bool,
            dynamic_extras: Vec<(String, String)>,
        }
        let active_snapshot = self.active_products(cx).map(|(products, failed)| {
            let empty_products = products.is_empty();
            let mut dynamic_extras: Vec<(String, String)> = Vec::new();
            for p in products {
                let key = deal_store_key(p.store, p.store_name.as_deref());
                let known = TOP_DEAL_STORES
                    .iter()
                    .copied()
                    .chain(extra_deal_stores())
                    .any(|(k, _)| k.eq_ignore_ascii_case(&key));
                if !known && !dynamic_extras.iter().any(|(k, _)| k == &key) {
                    dynamic_extras.push((key, store_label(p.store, p.store_name.as_deref())));
                }
            }
            let visible_products: Vec<CatalogProduct> = self
                .visible
                .iter()
                .take(self.shown)
                .map(|&i| products[i].clone())
                .collect();
            ActiveDealsSnapshot {
                visible_products,
                failed: failed.to_vec(),
                empty_products,
                dynamic_extras,
            }
        });

        let mut store_tabs: Vec<(Option<String>, SharedString)> =
            std::iter::once((None, t("manage.deals.all_stores")))
                .chain(
                    TOP_DEAL_STORES
                        .iter()
                        .filter(|(k, _)| !store_key_hidden(&self.hidden_stores, k))
                        .map(|(k, l)| (Some((*k).to_string()), SharedString::new_static(l))),
                )
                .collect();
        if let Some(a) = self.store_filter.as_deref()
            && !store_key_hidden(&self.hidden_stores, a)
            && !store_tabs
                .iter()
                .any(|(k, _)| k.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(a)))
        {
            store_tabs.push((Some(a.to_string()), store_display_for_key(a).into()));
        }
        let selected_store_ix = store_tabs
            .iter()
            .position(|(k, _)| k.as_deref() == self.store_filter.as_deref())
            .unwrap_or(0);

        let body: AnyElement = match (&state, active_snapshot) {
            (DealsState::Idle | DealsState::Loading, None) => h_flex()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("manage.deals.loading"))
                .into_any_element(),
            (DealsState::Failed(message), None) => Alert::error("deals-error", message.clone())
                .title(t("manage.deals.failed"))
                .into_any_element(),
            (DealsState::Unavailable, None) => {
                Alert::error("deals-error", t("manage.deals.unavailable")).into_any_element()
            }
            (
                _,
                Some(ActiveDealsSnapshot {
                    visible_products,
                    failed,
                    empty_products,
                    dynamic_extras,
                }),
            ) => {
                let total = self.visible.len();
                let deals_count_text: SharedString = if total == 1 {
                    t("manage.deals.count_one")
                } else {
                    t_args("manage.deals.count", &[("count", &total.to_string())])
                };
                let cards: Vec<AnyElement> = visible_products
                    .iter()
                    .map(|product| match layout {
                        DealsLayout::Grid => self.render_deal_grid(product, region, window, cx),
                        DealsLayout::List => self.render_deal_list(product, region, window, cx),
                    })
                    .collect();

                let store_tabs_for_click: Vec<Option<String>> =
                    store_tabs.iter().map(|(k, _)| k.clone()).collect();
                let hidden_count = self.hidden_stores.len();
                let stores_btn = self.render_stores_menu_button(dynamic_extras, cx);
                let more_filters_btn = self.render_more_filters_button(ggdeals_key_saved, cx);

                let hl_only_now = self.historical_low_only;
                let hide_owned_now = self.hide_owned;
                let has_active_filters = self.store_filter.is_some()
                    || self.historical_low_only
                    || self.library_related
                    || (ggdeals_key_saved && self.shop_filter != ShopFilter::Official)
                    || !self.search.read(cx).value().trim().is_empty();

                v_flex()
                    .gap_3p5()
                    // Command bar Row 1: Top 5 capsule tabs + Stores manager + count + Grid/List
                    .child(
                        h_flex()
                            .gap_2p5()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .items_center()
                                    .min_w_0()
                                    .child(
                                        CapsuleTabs::new("deal-stores")
                                            .selected_index(selected_store_ix)
                                            .children(
                                                store_tabs.iter().map(|(_, label)| {
                                                    CapsuleTab::new(label.clone())
                                                }),
                                            )
                                            .on_click(cx.listener(
                                                move |this, ix: &usize, window, cx| {
                                                    this.store_filter = store_tabs_for_click
                                                        .get(*ix)
                                                        .cloned()
                                                        .flatten();
                                                    this.apply_filter_change(window, cx);
                                                },
                                            )),
                                    )
                                    .child(stores_btn),
                            )
                            .child(
                                h_flex()
                                    .gap_2p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(muted)
                                            .child(deals_count_text),
                                    )
                                    .child(
                                        ButtonGroup::new("deals-layout")
                                            .outline()
                                            .child(
                                                Button::new("deals-layout-grid")
                                                    .icon(IconName::LayoutGrid)
                                                    .tooltip(t("manage.deals.layout.grid"))
                                                    .selected(layout == DealsLayout::Grid),
                                            )
                                            .child(
                                                Button::new("deals-layout-list")
                                                    .icon(IconName::List)
                                                    .tooltip(t("manage.deals.layout.list"))
                                                    .selected(layout == DealsLayout::List),
                                            )
                                            .on_click(move |clicked: &Vec<usize>, _, cx| {
                                                let next = match clicked.first() {
                                                    Some(1) => DealsLayout::List,
                                                    _ => DealsLayout::Grid,
                                                };
                                                backend_op(cx, move |b| {
                                                    b.settings
                                                        .update_app(|s| s.deals_layout = next);
                                                });
                                            }),
                                    ),
                            ),
                    )
                    // Command bar Row 2: Search + Sort + 1-click capsule chips + More filters + Clear
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w(rems(16.))
                                    .max_w(rems(26.))
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div().flex_1().child(
                                            Input::new(&self.search)
                                                .prefix(Icon::new(IconName::Search).small())
                                                .cleanable(true),
                                        ),
                                    )
                                    .when(search_loading, |r| r.child(Spinner::new().small())),
                            )
                            .child(div().w(rems(12.)).child(Select::new(&self.sort_select)))
                            .when(ggdeals_key_saved, |row| {
                                row.child(
                                    capsule_btn(
                                        "deals-historical-low",
                                        None,
                                        t("manage.deals.historical_low_filter"),
                                        hl_only_now,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, w, cx| {
                                            this.historical_low_only = !this.historical_low_only;
                                            this.apply_filter_change(w, cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                capsule_btn(
                                    "deals-hide-owned",
                                    None,
                                    t("manage.deals.hide_owned"),
                                    hide_owned_now,
                                )
                                .tooltip(t("manage.deals.hide_owned_tooltip"))
                                .on_click(cx.listener(
                                    |this, _, w, cx| {
                                        let next = !this.hide_owned;
                                        this.hide_owned = next;
                                        backend_op(cx, move |b| {
                                            b.settings.update_app(|s| s.deals_hide_owned = next);
                                        });
                                        this.apply_filter_change(w, cx);
                                    },
                                )),
                            )
                            .child(more_filters_btn)
                            .when(has_active_filters, |row| {
                                row.child(
                                    Button::new("deals-clear-filters")
                                        .ghost()
                                        .small()
                                        .rounded(px(999.))
                                        .icon(IconName::X)
                                        .label(t("manage.deals.clear_filters"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clear_filters(window, cx);
                                        })),
                                )
                            }),
                    )
                    .when(!failed.is_empty(), |this| {
                        this.child(Alert::warning(
                            "deals-partial",
                            t_args("manage.deals.partial", &[("stores", &failed.join(", "))]),
                        ))
                    })
                    .when_some(ggdeals_error, |this, err| {
                        this.child(Alert::warning("deals-ggdeals-error", err))
                    })
                    .child(if cards.is_empty() {
                        v_flex()
                            .gap_2()
                            .items_start()
                            .child(div().text_sm().text_color(muted).child(if global_active {
                                t("manage.deals.search_empty")
                            } else if empty_products {
                                t("manage.deals.none")
                            } else {
                                t("manage.deals.no_match")
                            }))
                            .when(has_active_filters || hidden_count > 0, |col| {
                                let unhide = hidden_count > 0 && !has_active_filters;
                                let lbl = if unhide {
                                    t("manage.deals.show_all_stores")
                                } else {
                                    t("manage.deals.clear_filters")
                                };
                                col.child(
                                    capsule_btn("deals-empty-reset", None, lbl, false).on_click(
                                        cx.listener(move |this, _, w, cx| {
                                            if unhide {
                                                this.show_all_stores(w, cx);
                                            } else {
                                                this.clear_filters(w, cx);
                                            }
                                        }),
                                    ),
                                )
                            })
                            .into_any_element()
                    } else if layout == DealsLayout::Grid {
                        card_grid(&self.grid_width, 17.5, cards, window).into_any_element()
                    } else {
                        card_grid_capped(&self.grid_width, 40., 2, cards, window).into_any_element()
                    })
                    .when(total > self.shown, |this| {
                        this.child(
                            div().child(
                                Button::new("deals-more")
                                    .outline()
                                    .small()
                                    .rounded(px(999.))
                                    .label(t_args(
                                        "manage.deals.show_more",
                                        &[("count", &(total - self.shown).to_string())],
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.shown += PAGE;
                                        this.schedule_enrichment(window, cx);
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                    .into_any_element()
            }
            (_, None) => div().into_any_element(),
        };

        v_flex()
            .gap_5()
            .image_cache(self.images.clone())
            .children(free_strip)
            .child(
                v_flex()
                    .gap_3()
                    .child(SectionTitle::new(t("manage.deals.title")).trailing(header_actions))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_extras::discounts::CatalogPrice;

    fn deal(title: &str, store: DealStore, discount: &str, final_amt: &str) -> CatalogProduct {
        CatalogProduct {
            id: format!("{title}-{}", store_label(store, None)),
            title: title.into(),
            store,
            price: CatalogPrice {
                discount: discount.into(),
                final_money: Some(discounts::Money {
                    amount: final_amt.into(),
                    currency: "USD".into(),
                }),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn filters_related_hides_owned_and_sorts() {
        let products = vec![
            deal(
                "The Witcher 3: Wild Hunt - Hearts of Stone",
                DealStore::Gog,
                "-50%",
                "4.99",
            ),
            deal("Hades", DealStore::Steam, "-70%", "7.49"),
            deal("Unrelated Game", DealStore::Humble, "-90%", "1.99"),
            deal("Witchery", DealStore::Gog, "-10%", "9.00"),
        ];
        let owned: HashSet<String> = ["The Witcher 3: Wild Hunt", "Hades"]
            .into_iter()
            .map(sort_key)
            .collect();
        let gg = HashMap::new();
        let resolved = HashMap::new();
        let hidden: Vec<String> = Vec::new();

        let base = |sort| DealQuery {
            store: None,
            hidden_stores: &hidden,
            shop: ShopFilter::All,
            sort,
            query: "",
            global_search_active: false,
            library_related: false,
            hide_owned: false,
            historical_low_only: false,
            owned: &owned,
            ggdeals_key_saved: false,
            ggdeals: &gg,
            resolved_steam_ids: &resolved,
        };

        // Featured on All stores curates the Top 5 stores (excludes Humble).
        assert_eq!(
            filter_and_sort_deals(&products, &base(DealSort::Featured)),
            vec![0, 1, 3]
        );
        // Explicit Humble filter shows Humble in Featured too.
        assert_eq!(
            filter_and_sort_deals(
                &products,
                &DealQuery {
                    store: Some("humble"),
                    ..base(DealSort::Featured)
                },
            ),
            vec![2]
        );
        // Discount puts -90% first.
        assert_eq!(
            filter_and_sort_deals(&products, &base(DealSort::Discount)),
            vec![2, 1, 0, 3]
        );
        // Related + Hide owned keeps only the Witcher 3 DLC!
        assert_eq!(
            filter_and_sort_deals(
                &products,
                &DealQuery {
                    library_related: true,
                    hide_owned: true,
                    ..base(DealSort::Discount)
                },
            ),
            vec![0]
        );
        // LowestPrice puts $1.99 first.
        assert_eq!(
            filter_and_sort_deals(&products, &base(DealSort::LowestPrice)),
            vec![2, 0, 1, 3]
        );
        // Steam filter finds Hades only.
        assert_eq!(
            filter_and_sort_deals(
                &products,
                &DealQuery {
                    store: Some("steam"),
                    ..base(DealSort::Featured)
                },
            ),
            vec![1]
        );
        // Hiding stores (case-insensitively across built-in and CheapShark names) filters All stores.
        let hide_gog = vec!["gog".to_string()];
        assert_eq!(
            filter_and_sort_deals(
                &products,
                &DealQuery {
                    hidden_stores: &hide_gog,
                    ..base(DealSort::Featured)
                },
            ),
            vec![1]
        );
        let fanatical = deal("Hades II", DealStore::Fanatical, "-25%", "22.49");
        let mut gp = deal("Hogwarts Legacy", DealStore::Other, "-80%", "13.99");
        gp.store_name = Some("Gamesplanet".into());
        let epic = deal("Alan Wake 2", DealStore::Epic, "-50%", "34.99");
        let hide_more = vec!["Fanatical".into(), "gamesplanet".into()];
        assert_eq!(
            filter_and_sort_deals(
                &[fanatical, gp, epic],
                &DealQuery {
                    hidden_stores: &hide_more,
                    ..base(DealSort::Discount)
                },
            ),
            vec![2]
        );

        let brl_deal = |title: &str, amount: &str| {
            let mut p = deal(title, DealStore::Gog, "-50%", amount);
            p.price.final_money = Some(discounts::Money {
                amount: amount.into(),
                currency: "BRL".into(),
            });
            p.steam_app_id = Some("1091500".into());
            p
        };
        let mut gg_low = HashMap::new();
        gg_low.insert(
            "1091500".into(),
            GgDealsPrice {
                retail: Some("R$ 59,95".into()),
                historical_retail: Some("R$ 59,95".into()),
                retail_cents: Some(5995),
                historical_retail_cents: Some(5995),
                currency: "BRL".into(),
                ..Default::default()
            },
        );
        assert!(!deal_is_at_historical_low(
            &brl_deal("Cyberpunk 2077: Ultimate Edition", "105.99"),
            ShopFilter::Official,
            &resolved,
            &gg_low,
        ));
        assert!(deal_is_at_historical_low(
            &brl_deal("Cyberpunk 2077: Phantom Liberty", "59.95"),
            ShopFilter::Official,
            &resolved,
            &gg_low,
        ));
    }

    #[test]
    fn detects_divergent_currency_and_interleaves() {
        let br = discounts::resolve_region("BR", None);
        let humble = deal("X", DealStore::Humble, "-50%", "5.00");
        assert_eq!(has_divergent_currency(&humble, br).as_deref(), Some("USD"));

        let interleaved = interleave_featured(vec![
            vec![
                deal("S1", DealStore::Steam, "-10%", "1"),
                deal("S2", DealStore::Steam, "-10%", "1"),
            ],
            vec![deal("G1", DealStore::Gog, "-10%", "1")],
        ]);
        assert_eq!(
            interleaved
                .iter()
                .map(|p| p.title.as_str())
                .collect::<Vec<_>>(),
            vec!["S1", "G1", "S2"]
        );
    }

    #[test]
    fn region_dropdown_maps_legacy_eurozone_codes() {
        let eu_row = DEALS_REGIONS.iter().position(|r| r.code == "EU").unwrap() + 1;
        assert_eq!(region_selected_index("").row, 0);
        assert_eq!(region_selected_index("EU").row, eu_row);
        assert_eq!(region_selected_index("DE").row, eu_row);
        assert_eq!(region_selected_index("unknown").row, 0);
    }

    #[test]
    fn detects_historical_low_matches_safely() {
        assert!(is_at_historical_low(Some(1999), Some(1999)));
        assert!(is_at_historical_low(Some(2000), Some(1999)));
        assert!(!is_at_historical_low(Some(2499), Some(1999)));
        assert!(!is_at_historical_low(Some(289), Some(0)));
        assert!(!is_at_historical_low(None, Some(1999)));
    }
}
