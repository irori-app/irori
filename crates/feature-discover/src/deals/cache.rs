//! Session cache, background loading, global search, lazy ProtonDB/BYOK
//! enrichment, and unified Steam/GOG/Local wishlist & price alert mutations.

use irori_services_discover::DiscoverServiceExt as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Window,
};
use irori_core::sort_key;
use irori_extras::discounts::{
    self, CatalogLocale, CatalogProduct, DealBundle, DealStore, DealsRegion, FreeGame,
    PriceHistoryPoint,
};
use irori_extras::wiki::{self, ProtonDbLookup, ProtonDbTier};
use irori_services_discover::deals_wishlist::{
    PriceAlert, WishlistEntry, WishlistSource, wishlist_key_for_product, wishlist_matches_product,
};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{cap_btn_xs, muted_xs, notify_info, row_between};

use super::{
    DealsSection, ENRICH_BATCH, deal_store_key, product_cover_url, product_gog_id, store_key_hidden,
};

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
    pub(super) fn recompute_displayable_wishlist_counts(&mut self) {
        let mut counts = (0, 0, 0, 0);
        let tally = |c: &mut (usize, usize, usize, usize), src: WishlistSource| {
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
            self.wishlist
                .iter()
                .for_each(|w| tally(&mut counts, w.source));
            self.displayable_wishlist_counts = counts;
            return;
        };
        let (mut steam, mut gog, mut itad, mut titles): (
            HashSet<&str>,
            HashSet<&str>,
            HashSet<&str>,
            HashSet<String>,
        ) = Default::default();
        for p in products.iter().chain(wishlist_extra.iter()) {
            steam.extend(
                p.steam_app_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            );
            if p.store == DealStore::Gog {
                gog.insert(p.id.trim());
            }
            itad.extend(p.itad_id.as_deref().filter(|s| !s.is_empty()));
            titles.insert(sort_key(&p.title));
        }
        for w in &self.wishlist {
            let matched = w.steam_app_id.as_deref().is_some_and(|s| steam.contains(s))
                || w.gog_id.as_deref().is_some_and(|g| gog.contains(g))
                || w.itad_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|i| itad.contains(i))
                || (!w.title.trim().is_empty() && titles.contains(&sort_key(&w.title)));
            if matched {
                tally(&mut counts, w.source);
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
    seed_deals_cache_with_bundles_for_test(free_games, products, Vec::new(), cx);
}

#[cfg(test)]
pub(crate) fn seed_deals_cache_with_bundles_for_test(
    free_games: Vec<FreeGame>,
    products: Vec<CatalogProduct>,
    bundles: Vec<DealBundle>,
    cx: &mut App,
) {
    let region_code = active_region(cx).code.to_string();
    cache(cx).update(cx, |c, cx| {
        c.region_code = region_code;
        c.enrichment_requested.clear();
        c.enrichment_requested
            .extend(free_games.iter().map(|g| format!("free:{}", g.id)));
        c.enrichment_requested
            .extend(products.iter().map(|p| p.id.clone()));
        c.wishlist_synced = true;
        c.state = DealsState::Loaded {
            free_games: Arc::new(free_games),
            products: Arc::new(products),
            wishlist_extra: Arc::default(),
            bundles: Arc::new(bundles),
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

pub(crate) fn interleave_featured(groups: Vec<Vec<CatalogProduct>>) -> Vec<CatalogProduct> {
    let max_len = groups.iter().map(Vec::len).max().unwrap_or(0);
    let total: usize = groups.iter().map(Vec::len).sum();
    let (mut out, mut seen) = (Vec::with_capacity(total), HashSet::with_capacity(total));
    let mut iters: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
    for _ in 0..max_len {
        for it in &mut iters {
            if let Some(item) = it.next()
                && seen.insert((
                    deal_store_key(item.store, item.store_name.as_deref()),
                    sort_key(&item.title),
                ))
            {
                out.push(item);
            }
        }
    }
    out
}

async fn opt_feed<F: std::future::Future<Output = anyhow::Result<Vec<CatalogProduct>>>>(
    on: bool,
    f: F,
) -> anyhow::Result<Vec<CatalogProduct>> {
    if on { f.await } else { Ok(Vec::new()) }
}

pub(super) fn load(
    entity: Entity<DealsCache>,
    region: &'static DealsRegion,
    force_refresh: bool,
    cx: &mut App,
) {
    let snap = entity.read(cx);
    if snap.region_code == region.code && matches!(snap.state, DealsState::Loading) {
        return;
    }
    let need_sync = !snap.wishlist_synced || force_refresh;
    let hidden = models(cx).settings.read(cx).app.deals_hidden_stores.clone();
    entity.update(cx, |c, cx| {
        if c.region_code != region.code {
            c.search_state = SearchState::Idle;
            c.history.clear();
            c.history_requested.clear();
        }
        c.region_code = region.code.to_string();
        c.loaded_hidden = hidden.clone();
        c.state = DealsState::Loading;
        c.recompute_displayable_wishlist_counts();
        cx.notify();
    });
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        if force_refresh {
            discounts::clear_cache().await;
        }
        let (locale, show) = (CatalogLocale::from(region), |k: &str| {
            !store_key_hidden(&hidden, k)
        });
        let wishlist_fut = async {
            if need_sync {
                let _ = b.sync_deals_wishlist().await;
            }
            b.deals_wishlist()
        };
        let (itad_deals, itad_hist, itad_bundles, free_res, itch_deals, itad_key_saved, wishlist) = futures::join!(
            discounts::itad_deals_feed(region),
            discounts::itad_history_feed(region),
            discounts::itad_bundles_feed(),
            discounts::free_games(region),
            opt_feed(show("itch"), b.itch_deals_feed()),
            b.itad_key_saved(),
            wishlist_fut,
        );
        let mut failed = free_res.1;
        let itad_products = itad_deals
            .map(|f| discounts::itad_deals_to_catalog(&f))
            .unwrap_or_else(|e| {
                tracing::warn!("ITAD deals feed unavailable ({}): {e:#}", region.code);
                Vec::new()
            });
        let mut products = if !itad_products.is_empty() {
            itad_products
        } else {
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
        match itch_deals {
            Ok(list) if !list.is_empty() => products.extend(list),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("deals from itch.io: {e:#}");
                failed.push("itch.io");
            }
        }
        let missing_steam: Vec<String> = wishlist
            .iter()
            .filter(|w| {
                !products
                    .iter()
                    .any(|p| wishlist_matches_product(w, p, None))
            })
            .filter_map(|w| w.steam_app_id.clone())
            .collect();
        let wishlist_extra = if missing_steam.is_empty() {
            Vec::new()
        } else {
            discounts::hydrate_steam_wishlist_apps(&missing_steam, region).await
        };
        if !wishlist_extra.is_empty() {
            b.fill_wishlist_metadata(&wishlist_extra);
        }
        b.fill_wishlist_metadata(&products);
        let pool: Vec<_> = products
            .iter()
            .chain(wishlist_extra.iter())
            .cloned()
            .collect();
        let _ = b.evaluate_deals_alerts(&pool, region);
        let refreshed = b.deals_wishlist();
        let final_wl = if refreshed.is_empty() {
            wishlist
        } else {
            refreshed
        };
        let history = itad_hist.map(|h| h.series).unwrap_or_default();
        let state = if products.is_empty() && free_res.0.is_empty() && failed.len() >= 4 {
            DealsState::Unavailable
        } else {
            DealsState::Loaded {
                free_games: Arc::new(free_res.0),
                products: Arc::new(products),
                wishlist_extra: Arc::new(wishlist_extra),
                bundles: Arc::new(itad_bundles.unwrap_or_default()),
                failed,
            }
        };
        Ok((state, history, itad_key_saved, final_wl))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        entity.update(cx, |c, cx| {
            if c.region_code != region.code {
                return;
            }
            match result {
                Err(e) => c.state = DealsState::Failed(format!("{e:#}").into()),
                Ok((state, history, itad_key_saved, wishlist)) => {
                    c.itad_key_saved = itad_key_saved;
                    c.history = history;
                    c.wishlist = wishlist;
                    c.wishlist_synced = true;
                    c.state = state;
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
    let (cached, free) = match &entity.read(cx).state {
        DealsState::Loaded {
            products,
            free_games,
            ..
        } => (products.clone(), free_games.clone()),
        _ => (Arc::default(), Arc::default()),
    };
    entity.update(cx, |c, cx| {
        c.search_state = SearchState::Loading(trimmed.clone());
        cx.notify();
    });
    let (b, q) = (backend(cx), trimmed.clone());
    let task = irori_ui::run(cx, async move {
        Ok(b.search_deals_global(&q, region, &cached, &free).await)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        entity.update(cx, |c, cx| {
            if !matches!(&c.search_state, SearchState::Loading(cur) if cur == &trimmed)
                || c.region_code != region.code
            {
                return;
            }
            c.search_state = match res {
                Ok((results, failed)) => SearchState::Loaded {
                    results: Arc::new(results),
                    failed,
                },
                Err(e) => {
                    tracing::warn!("global deals search failed: {e:#}");
                    SearchState::Loaded {
                        results: Arc::default(),
                        failed: vec!["Search"],
                    }
                }
            };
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
    let missing: Vec<_> = entity.update(cx, |c, _| {
        lookups
            .into_iter()
            .filter(|i| c.enrichment_requested.insert(i.key.clone()))
            .take(ENRICH_BATCH)
            .collect()
    });
    if missing.is_empty() {
        return;
    }
    let task = irori_ui::run(cx, async move {
        Ok(wiki::resolve_protondb_batch(missing).await)
    });
    cx.spawn(async move |cx| {
        if let Ok(res) = task.await
            && (!res.resolved_steam_ids.is_empty()
                || !res.tiers.is_empty()
                || !res.retry_keys.is_empty())
        {
            entity.update(cx, |c, cx| {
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

pub(super) fn fetch_byok_history(
    entity: Entity<DealsCache>,
    p: &CatalogProduct,
    region: &'static DealsRegion,
    cx: &mut App,
) {
    let Some(itad_id) = p.itad_id.clone() else {
        return;
    };
    let fetch = entity.update(cx, |c, _| {
        c.itad_key_saved
            && !c.history.contains_key(&itad_id)
            && c.history_requested.insert(itad_id.clone())
    });
    if !fetch {
        return;
    }
    let (b, id_req) = (backend(cx), itad_id.clone());
    let task = irori_ui::run(cx, async move {
        match b.itad_api_key().await {
            Some(key) => discounts::itad_byok_history(&id_req, region, &key).await,
            None => Ok(Vec::new()),
        }
    });
    cx.spawn(async move |cx| {
        if let Ok(series) = task.await
            && !series.is_empty()
        {
            entity.update(cx, |c, cx| {
                if c.region_code == region.code {
                    c.history.insert(itad_id, series);
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

pub(super) fn wishlist_entry_for_product(p: &CatalogProduct, sid: Option<&str>) -> WishlistEntry {
    WishlistEntry {
        key: wishlist_key_for_product(p, sid),
        title: p.title.clone(),
        steam_app_id: p.steam_app_id.clone().or_else(|| sid.map(str::to_string)),
        gog_id: product_gog_id(p),
        itad_id: p.itad_id.clone(),
        image_url: product_cover_url(p).map(str::to_string),
        source: WishlistSource::Local,
        added_at: String::new(),
        alert: None,
    }
}

fn sync_wishlist_cache(
    cache: &Entity<DealsCache>,
    list: Vec<WishlistEntry>,
    synced: bool,
    cx: &mut App,
) {
    cache.update(cx, |c, cx| {
        c.wishlist = list;
        c.wishlist_synced |= synced;
        c.recompute_displayable_wishlist_counts();
        cx.notify();
    });
}

impl DealsSection {
    pub(super) fn wishlist_entry_for(
        &self,
        p: &CatalogProduct,
        sid: Option<&str>,
        cx: &App,
    ) -> Option<WishlistEntry> {
        self.cache
            .read(cx)
            .wishlist
            .iter()
            .find(|w| wishlist_matches_product(w, p, sid))
            .cloned()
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

    fn finish_wishlist_mutation(
        &mut self,
        msg: SharedString,
        refilter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        sync_wishlist_cache(&self.cache, backend(cx).deals_wishlist(), false, cx);
        notify_info(msg, window, cx);
        if refilter {
            self.refilter(cx);
        }
    }

    pub(super) fn toggle_wishlist_entry(
        &mut self,
        entry: WishlistEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = entry.title.clone();
        match backend(cx).toggle_deals_wishlist(entry) {
            Ok(added) => {
                let msg = if added {
                    t_args("manage.deals.wishlist.added", &[("title", &title)])
                } else {
                    t_args("manage.deals.wishlist.removed", &[("title", &title)])
                };
                self.finish_wishlist_mutation(msg, true, window, cx);
            }
            Err(e) => tracing::warn!("toggling deals wishlist: {e:#}"),
        }
    }

    pub(super) fn save_price_alert(
        &mut self,
        p: &CatalogProduct,
        sid: Option<&str>,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_cents = self
            .alert_input
            .read(cx)
            .value()
            .replace(',', ".")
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
        if let Err(e) = backend(cx).set_deals_price_alert(wishlist_entry_for_product(p, sid), alert)
        {
            tracing::warn!("saving deals price alert: {e:#}");
            return;
        }
        self.editing_alert = false;
        self.finish_wishlist_mutation(t("manage.deals.alert.saved"), true, window, cx);
    }

    pub(super) fn remove_price_alert(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = backend(cx).remove_deals_price_alert(key) {
            tracing::warn!("removing deals price alert: {e:#}");
            return;
        }
        self.editing_alert = false;
        self.finish_wishlist_mutation(t("manage.deals.alert.removed"), false, window, cx);
    }

    pub(super) fn render_wishlist_sync_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let cache = self.cache.clone();
        let (_, steam_n, gog_n, local_n) = self.cache.read(cx).displayable_wishlist_counts;
        let parts: Vec<String> = [("Steam", steam_n), ("GOG", gog_n), ("Local", local_n)]
            .into_iter()
            .filter(|&(_, n)| n > 0)
            .map(|(name, n)| format!("{name} · {n}"))
            .collect();
        let summary = if parts.is_empty() {
            t("manage.deals.wishlist.sources")
        } else {
            parts.join("   ").into()
        };
        let sync_btn = cap_btn_xs(
            "deals-wishlist-sync",
            CapsuleBtnVariant::Outline,
            Some(IconName::RefreshCw),
            t("manage.deals.wishlist.sync"),
            move |_, window, cx| {
                let (b, target) = (backend(cx), cache.clone());
                let task = irori_ui::run(cx, async move {
                    Ok((b.sync_deals_wishlist().await?, b.deals_wishlist()))
                });
                window
                    .spawn(cx, async move |cx| {
                        if let Ok((rep, list)) = task.await {
                            let _ = cx.update(|w, cx| {
                                sync_wishlist_cache(&target, list, true, cx);
                                let msg = if rep.steam_private_or_empty {
                                    t("manage.deals.wishlist.steam_private_hint")
                                } else {
                                    t("manage.deals.wishlist.synced")
                                };
                                notify_info(msg, w, cx);
                            });
                        }
                    })
                    .detach();
            },
        );
        row_between()
            .gap_2()
            .px_1()
            .py_0p5()
            .child(muted_xs(summary, cx))
            .child(sync_btn)
            .into_any_element()
    }
}
