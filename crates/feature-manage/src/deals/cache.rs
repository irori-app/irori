//! Session cache, background loading, global search, and lazy ProtonDB
//! enrichment for the Stores -> Deals view.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Entity, Global, SharedString};
use irori_core::sort_key;
use irori_extras::discounts::{
    self, CatalogLocale, CatalogProduct, DealBundle, DealStore, DealsRegion, FreeGame,
    PriceHistoryPoint,
};
use irori_extras::wiki::{self, ProtonDbLookup, ProtonDbTier};
use irori_services::deals_wishlist::{WishlistEntry, WishlistSource, wishlist_matches_product};
use irori_ui::{backend, models};

use super::{ENRICH_BATCH, deal_store_key, store_key_hidden};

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
pub(super) enum SearchState {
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
    pub(super) search_state: SearchState,
    pub(super) loaded_hidden: Vec<String>,
    pub(super) resolved_steam_ids: HashMap<String, String>,
    pub(super) protondb: HashMap<String, ProtonDbTier>,
    pub(super) enrichment_requested: HashSet<String>,
    pub(super) history: HashMap<String, Vec<PriceHistoryPoint>>,
    pub(super) history_requested: HashSet<String>,
    pub(super) itad_key_saved: bool,
    pub(super) wishlist: Vec<WishlistEntry>,
    pub(super) wishlist_synced: bool,
    pub(super) displayable_wishlist_counts: (usize, usize, usize, usize),
}

impl DealsCache {
    /// Recompute cached `(total, steam, gog, local)` displayable wishlist
    /// counts in O(|products| + |wishlist|) using hash sets.
    pub(super) fn recompute_displayable_wishlist_counts(&mut self) {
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
            title_keys.insert(sort_key(&p.title));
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
                || (!w.title.trim().is_empty() && title_keys.contains(&sort_key(&w.title)));
            if matched {
                add(&mut counts, w.source);
            }
        }
        self.displayable_wishlist_counts = counts;
    }
}

struct DealsCacheHandle(Entity<DealsCache>);
impl Global for DealsCacheHandle {}

pub(super) fn cache(cx: &mut App) -> Entity<DealsCache> {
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

pub(super) fn active_region(cx: &App) -> &'static DealsRegion {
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

pub(super) fn load(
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

pub(super) fn run_global_search(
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

pub(super) fn enrich_visible(
    entity: Entity<DealsCache>,
    lookups: Vec<ProtonDbLookup>,
    cx: &mut App,
) {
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
