//! Stores -> Deals tab: 100% official PC game deals across 12 regional
//! currencies, powered by IsThereAnyDeal static feeds with seamless local
//! fallbacks, active Free to claim giveaways (zero "Coming soon"), official
//! Bundles, unified Steam/GOG/Local Wishlist with Price Alerts, and a
//! contextual right-hand Price Comparison panel with a 12-month GPUI chart.

mod badges;
mod bundles_view;
mod cache;
mod catalog_list;
mod comparison_panel;
mod controls;
mod filters_popover;
mod free_grid;
mod links;
mod price_chart;
mod query;
mod render;
mod sections;
mod wishlist;

use badges::{
    SelectChoice, discount_pill, neutral_badge, region_items, region_selected_index,
    render_price_group, render_proton_badge, render_steam_review_badge, status_banner, tonal_badge,
    tonal_button_variant,
};
pub use cache::clear_deals_cache;
pub(crate) use cache::{DealsCache, DealsState};
use cache::{SearchState, active_region, cache, enrich_visible, load, run_global_search};
#[cfg(test)]
pub(crate) use cache::{interleave_featured, seed_deals_cache_for_test};
pub(crate) use controls::{DealSort, DealsScopeTab};
use links::{open_deal_url, open_external_url, open_free_url};
#[cfg(test)]
pub(crate) use query::is_at_historical_low;
use query::{
    CANONICAL_DEAL_STORES, deal_effective_steam_id, dedupe_cross_store, store_display_for_key,
    store_key_hidden, store_label, store_short_label,
};
pub(crate) use query::{
    DealQuery, deal_store_key, discount_percent, display_money, filter_and_sort_deals,
    has_divergent_currency,
};
use sections::owned_titles;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectState;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, ListAlignment, ListState, Pixels,
    SharedString, Subscription, Task, Window, px,
};
use irori_extras::discounts::{self, CatalogProduct, DealStore, DealsRegion};
use irori_extras::wiki::ProtonDbLookup;
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use crate::common::{backend_op, notify_info};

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

/// Show or hide the Stores page's deals (`iroriDeals`).
pub fn set_deals_shown(shown: bool, window: &mut Window, cx: &mut App) {
    backend_op(cx, move |b| b.settings.update_app(|s| s.deals = shown));
    let message = if shown {
        t("manage.deals.shown_notice")
    } else {
        t("manage.deals.hidden_notice")
    };
    notify_info(message, window, cx);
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
mod tests;
