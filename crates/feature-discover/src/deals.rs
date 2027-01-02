//! Stores -> Deals tab: official PC game deals across 12 regional currencies,
//! active Free giveaways, official Bundles, unified Steam/GOG/Local Wishlist
//! with Price Alerts, and a contextual Price Comparison panel.

mod cache;
mod comparison_chart;
mod comparison_panel;
mod controls;
mod query;
mod render;
mod sections;

pub use cache::clear_deals_cache;
pub(crate) use cache::{DealsCache, DealsState};
use cache::{
    SearchState, active_region, cache, enrich_visible, fetch_byok_history, load, run_global_search,
    wishlist_entry_for_product,
};
#[cfg(test)]
pub(crate) use cache::{
    interleave_featured, seed_deals_cache_for_test, seed_deals_cache_with_bundles_for_test,
};
pub(crate) use controls::{DealSort, DealsScopeTab};
use controls::{SelectChoice, region_items, region_selected_index};
#[cfg(test)]
pub(crate) use query::is_at_historical_low;
pub(crate) use query::{
    DealQuery, deal_store_key, discount_percent, display_money, filter_and_sort_deals,
    has_divergent_currency, is_deal_owned, is_full_price_offer,
};
use query::{
    OFFICIAL_DEAL_STORES, deal_effective_steam_id, dedupe_cross_store, open_deal_url,
    open_external_url, open_free_url, product_cover_url, product_gog_id,
    retain_games_with_discount, sort_deduped_deals, store_display_for_key, store_key_hidden,
    store_label, store_short_label,
};
use sections::{owned_titles, render_proton_badge};

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, ListAlignment, ListState,
    Pixels, Subscription, Task, Window, px,
};
#[cfg(test)]
use irori_extras::discounts::DealStore;
use irori_extras::discounts::{self, CatalogProduct, DealsRegion};
use irori_extras::wiki::ProtonDbLookup;
use irori_ui::art::{LruImageCache, STORES_IMAGE_BUDGET_BYTES, art_store};
use irori_ui::i18n::t;
use irori_ui::models;

use crate::common::{backend_op, notify_info};

const PAGE: usize = 40;
const ENRICH_BATCH: usize = 48;
pub(super) const PROTONDB_SVG: &[u8] = irori_ui::components::PROTONDB_SVG;
pub(super) const PRICE_SLIDER_STEPS: u32 = 30;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);

pub(super) fn price_step_to_major(step: u32, region: &'static DealsRegion) -> Option<u64> {
    (step > 0).then(|| u64::from(step) * (region.price_caps[0] / 5).max(1))
}

/// Show or hide the Stores page's deals (`iroriDeals`).
pub fn set_deals_shown(shown: bool, window: &mut Window, cx: &mut App) {
    backend_op(cx, move |b| b.settings.update_app(|s| s.deals = shown));
    let msg = if shown {
        t("manage.deals.shown_notice")
    } else {
        t("manage.deals.hidden_notice")
    };
    notify_info(msg, window, cx);
}

fn read_deal_settings(cx: &App) -> (String, bool, Vec<String>) {
    let app = &models(cx).settings.read(cx).app;
    (
        app.deals_region.clone(),
        app.deals_hide_owned,
        app.deals_hidden_stores.clone(),
    )
}

#[derive(Default)]
pub(super) struct DealFilters {
    pub(super) selected_stores: HashSet<String>,
    pub(super) max_price_step: u32,
    pub(super) sort: DealSort,
    pub(super) hide_owned: bool,
    pub(super) include_dlcs: bool,
    pub(super) historical_lows_only: bool,
    pub(super) include_full_price: bool,
    pub(super) proton_only: bool,
    pub(super) hidden_stores: Vec<String>,
}

impl DealFilters {
    pub(super) fn chip_count(&self) -> usize {
        self.selected_stores.len()
            + usize::from(self.max_price_step > 0)
            + usize::from(self.historical_lows_only)
            + usize::from(self.include_full_price)
            + usize::from(self.proton_only)
            + usize::from(self.include_dlcs)
            + self.hidden_stores.len()
    }

    pub(super) fn active_count(&self) -> usize {
        self.chip_count()
            + usize::from(!self.hide_owned)
            + usize::from(self.sort != DealSort::Featured)
    }
}

#[derive(Default)]
pub(super) struct CachedView {
    pub(super) loaded: bool,
    pub(super) empty_products: bool,
    pub(super) failed: Vec<&'static str>,
    pub(super) available_stores: Vec<(String, String, bool)>,
    pub(super) visible_products: Vec<CatalogProduct>,
    pub(super) shown: usize,
}

/// The Deals tab of the Stores page.
pub(crate) struct DealsSection {
    embedded: bool,
    pub(super) focus_handle: FocusHandle,
    cache: Entity<DealsCache>,
    search: Entity<InputState>,
    alert_input: Entity<InputState>,
    region_select: Entity<SelectState<Vec<SelectChoice>>>,
    price_slider: Entity<SliderState>,
    scope_tab: DealsScopeTab,
    filters: DealFilters,
    expanded_bundles: HashSet<String>,
    owned: HashSet<String>,
    shown: usize,
    visible: Vec<usize>,
    alt_offers: HashMap<String, Vec<CatalogProduct>>,
    cached: CachedView,
    selected_deal_id: Option<String>,
    editing_alert: bool,
    alert_on_low: bool,
    grid_width: Rc<Cell<Pixels>>,
    list_state: ListState,
    list_key: (DealsScopeTab, usize, bool, bool, usize),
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
        let (reg_setting, hide_owned, hidden_stores) = read_deal_settings(cx);
        let reg_choices = region_items(irori_ui::age_rating::system_locale());
        let region_select = cx.new(|cx| {
            SelectState::new(
                reg_choices,
                Some(region_selected_index(&reg_setting)),
                window,
                cx,
            )
        });
        let price_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(PRICE_SLIDER_STEPS as f32)
                .step(1.0)
                .default_value(0.0)
        });
        let (library, settings, art) = (
            models(cx).library.clone(),
            models(cx).settings.clone(),
            art_store(cx),
        );
        let subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe_in(&cache, window, |this, _, w, cx| {
                this.refilter(cx);
                this.schedule_enrichment(w, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, _, w, cx| {
                let (setting, hide_next, hidden_next) = read_deal_settings(cx);
                let target =
                    discounts::resolve_region(&setting, irori_ui::age_rating::system_locale());
                this.refresh_region_select(&setting, false, w, cx);
                if this.filters.hide_owned != hide_next || this.filters.hidden_stores != hidden_next
                {
                    this.filters.hide_owned = hide_next;
                    this.filters.hidden_stores = hidden_next;
                    this.shown = PAGE;
                    this.refilter(cx);
                    this.schedule_enrichment(w, cx);
                }
                if this.cache.read(cx).region_code != target.code {
                    if this.filters.max_price_step != 0 {
                        this.filters.max_price_step = 0;
                        this.price_slider
                            .update(cx, |s, cx| s.set_value(0.0, w, cx));
                    }
                    load(this.cache.clone(), target, false, cx);
                }
                cx.notify();
            }),
            cx.observe(&library, |this, _, cx| {
                let next_owned = owned_titles(cx);
                if next_owned != this.owned {
                    this.owned = next_owned;
                    if this.filters.hide_owned {
                        this.refilter(cx);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&region_select, window, |_, _, e, _, cx| {
                let SelectEvent::Confirm(Some(code)) = e else {
                    return;
                };
                let next = code.to_string();
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| s.deals_region = next)
                });
            }),
            cx.subscribe_in(&price_slider, window, |this, _, e: &SliderEvent, w, cx| {
                let (SliderEvent::Change(v) | SliderEvent::Release(v)) = e;
                let step = v.start().round().clamp(0.0, PRICE_SLIDER_STEPS as f32) as u32;
                if step != this.filters.max_price_step {
                    this.filters.max_price_step = step;
                    this.apply_filter_change(w, cx);
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, w, cx| match event {
                    InputEvent::Change => {
                        this.shown = PAGE;
                        if this.scope_tab.is_deal_tab() {
                            this.refilter(cx);
                            this.trigger_global_search(true, w, cx);
                        } else {
                            this.search_debounce = None;
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.search_debounce = None;
                        if this.scope_tab.is_deal_tab() {
                            this.trigger_global_search(false, w, cx);
                        }
                    }
                    _ => {}
                },
            ),
        ];
        let initial_region = active_region(cx);
        if matches!(cache.read(cx).state, DealsState::Idle)
            || cache.read(cx).region_code != initial_region.code
        {
            load(cache.clone(), initial_region, false, cx);
        }
        let mut this = Self {
            embedded,
            focus_handle: cx.focus_handle(),
            cache,
            search,
            alert_input,
            region_select,
            price_slider,
            scope_tab: DealsScopeTab::Sales,
            filters: DealFilters {
                hide_owned,
                hidden_stores,
                ..Default::default()
            },
            expanded_bundles: HashSet::new(),
            owned: owned_titles(cx),
            shown: PAGE,
            visible: Vec::new(),
            alt_offers: HashMap::new(),
            cached: CachedView {
                empty_products: true,
                shown: PAGE,
                ..Default::default()
            },
            selected_deal_id: None,
            editing_alert: false,
            alert_on_low: true,
            grid_width: Rc::new(Cell::new(px(0.))),
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_key: (DealsScopeTab::Sales, 0, false, false, 0),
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

    fn trigger_global_search(
        &mut self,
        debounce: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (q, cache, region) = (
            self.search.read(cx).value().to_string(),
            self.cache.clone(),
            active_region(cx),
        );
        if debounce {
            self.search_debounce = Some(cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(SEARCH_DEBOUNCE).await;
                let _ = cx.update(|_, cx| run_global_search(cache, q, region, cx));
            }));
        } else {
            run_global_search(cache, q, region, cx);
        }
    }

    pub(super) fn refresh_region_select(
        &mut self,
        setting: &str,
        reset_items: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reg_ix = region_selected_index(setting);
        let items = reset_items.then(|| region_items(irori_ui::age_rating::system_locale()));
        self.region_select.update(cx, |sel, cx| {
            if let Some(items) = items {
                sel.set_items(items, window, cx);
            }
            sel.set_selected_index(Some(reg_ix), window, cx);
        });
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

    pub(super) fn deal_proton_info(
        &self,
        p: &CatalogProduct,
        cx: &App,
    ) -> (Option<String>, Option<AnyElement>) {
        let c = self.cache.read(cx);
        let sid = deal_effective_steam_id(p, &c.resolved_steam_ids).map(str::to_string);
        let badge = sid
            .as_deref()
            .and_then(|id| c.protondb.get(id).copied())
            .and_then(|tier| render_proton_badge(tier, cx));
        (sid, badge)
    }

    pub(super) fn select_deal(
        &mut self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_deal_id = Some(p.id.clone());
        self.editing_alert = false;
        fetch_byok_history(self.cache.clone(), p, region, cx);
        self.open_compact_comparison_dialog(p, region, window, cx);
        cx.notify();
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
        self.filters.max_price_step = clamped;
        self.price_slider
            .update(cx, |s, cx| s.set_value(clamped as f32, window, cx));
        self.apply_filter_change(window, cx);
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_hide = self.filters.hide_owned;
        self.filters = DealFilters {
            hide_owned: true,
            hidden_stores: std::mem::take(&mut self.filters.hidden_stores),
            ..Default::default()
        };
        self.price_slider
            .update(cx, |s, cx| s.set_value(0.0, window, cx));
        if !was_hide {
            backend_op(cx, |b| b.settings.update_app(|s| s.deals_hide_owned = true));
        }
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.cache.update(cx, |c, cx| {
            c.search_state = SearchState::Idle;
            cx.notify();
        });
        self.apply_filter_change(window, cx);
    }

    fn show_all_stores(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filters.hidden_stores.clear();
        backend_op(cx, |b| {
            b.settings.update_app(|s| s.deals_hidden_stores.clear())
        });
        self.apply_filter_change(window, cx);
    }

    fn is_global_search_active(&self, cx: &App) -> bool {
        self.search.read(cx).value().trim().len() >= 2
    }

    fn with_active_products<R>(
        &self,
        cx: &App,
        f: impl FnOnce(&DealsCache, &[CatalogProduct], &[&'static str]) -> R,
    ) -> Option<R> {
        let c = self.cache.read(cx);
        if self.is_global_search_active(cx)
            && let SearchState::Loaded { results, failed } = &c.search_state
        {
            return Some(f(c, results, failed));
        }
        let DealsState::Loaded {
            products,
            wishlist_extra,
            failed,
            ..
        } = &c.state
        else {
            return None;
        };
        if self.scope_tab == DealsScopeTab::Wishlist && !wishlist_extra.is_empty() {
            let combined: Vec<_> = products
                .iter()
                .chain(wishlist_extra.iter())
                .cloned()
                .collect();
            Some(f(c, &combined, failed))
        } else {
            Some(f(c, products, failed))
        }
    }

    fn compute_available_stores(
        &self,
        products: &[CatalogProduct],
        global_search_active: bool,
    ) -> Vec<(String, String, bool)> {
        let count_full_price = self.filters.include_full_price
            || self.scope_tab != DealsScopeTab::Sales
            || global_search_active;
        let mut present: HashSet<String> = HashSet::new();
        for p in products {
            if !count_full_price && is_full_price_offer(p) {
                continue;
            }
            present.insert(deal_store_key(p.store, p.store_name.as_deref()));
        }
        let mut stores: Vec<(String, String, bool)> = OFFICIAL_DEAL_STORES
            .iter()
            .map(|s| {
                let has_offers = present.remove(s.key);
                (s.key.to_string(), s.short_label.to_string(), has_offers)
            })
            .collect();
        for extra in self
            .filters
            .selected_stores
            .iter()
            .chain(&self.filters.hidden_stores)
        {
            let k = extra.trim().to_ascii_lowercase();
            if !k.is_empty() && !stores.iter().any(|(ek, _, _)| *ek == k) {
                let has_offers = present.remove(&k);
                stores.push((k.clone(), store_display_for_key(&k), has_offers));
            }
        }
        stores
    }

    pub(super) fn visible_alt_store_count(&self, deal_id: &str, cx: &App) -> usize {
        let Some(offers) = self.alt_offers.get(deal_id) else {
            return 0;
        };
        let rest = offers.get(1..).unwrap_or(&[]);
        if self.filters.include_full_price
            || self.scope_tab != DealsScopeTab::Sales
            || self.is_global_search_active(cx)
        {
            rest.len()
        } else {
            rest.iter().filter(|o| !is_full_price_offer(o)).count()
        }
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
                    .unwrap_or(raw)
                    .clone()
            })
            .collect()
    }

    fn rebuild_visible_products(&mut self, cx: &App) {
        if let Some(vis) = self.with_active_products(cx, |_, products, _| {
            Self::collect_visible_products(&self.visible, self.shown, &self.alt_offers, products)
        }) {
            self.cached.visible_products = vis;
            self.cached.shown = self.shown;
        }
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let (query, global_search_active, region) = (
            self.search.read(cx).value(),
            self.is_global_search_active(cx),
            active_region(cx),
        );
        let max_price_major = price_step_to_major(self.filters.max_price_step, region);
        let computed = self.with_active_products(cx, |c, products, failed| {
            let mut raw = filter_and_sort_deals(
                products,
                &DealQuery {
                    scope_tab: self.scope_tab,
                    selected_stores: &self.filters.selected_stores,
                    hidden_stores: &self.filters.hidden_stores,
                    sort: self.filters.sort,
                    query: &query,
                    global_search_active,
                    hide_owned: self.filters.hide_owned,
                    base_only: !self.filters.include_dlcs,
                    historical_lows_only: self.filters.historical_lows_only,
                    include_full_price: self.filters.include_full_price,
                    proton_only: self.filters.proton_only,
                    max_price_major,
                    region,
                    owned: &self.owned,
                    wishlist: &c.wishlist,
                    resolved_steam_ids: &c.resolved_steam_ids,
                    protondb: &c.protondb,
                },
            );
            if self.scope_tab == DealsScopeTab::Sales
                && !global_search_active
                && self.filters.include_full_price
            {
                retain_games_with_discount(products, &mut raw, &c.resolved_steam_ids);
            }
            let (mut deduped, alt_offers) = dedupe_cross_store(
                products,
                &raw,
                &c.resolved_steam_ids,
                &self.filters.selected_stores,
                &self.filters.hidden_stores,
                region,
            );
            let prefer_discounted = self.scope_tab == DealsScopeTab::Sales
                && !global_search_active
                && self.filters.include_full_price
                && !self.filters.selected_stores.is_empty();
            sort_deduped_deals(
                products,
                &mut deduped,
                &alt_offers,
                self.filters.sort,
                self.scope_tab,
                prefer_discounted,
            );
            let visible_products =
                Self::collect_visible_products(&deduped, self.shown, &alt_offers, products);
            let next_sel = self.selected_deal_id.clone().filter(|sel| {
                deduped
                    .iter()
                    .any(|&i| products.get(i).is_some_and(|p| p.id == *sel))
            });
            let cached = CachedView {
                loaded: true,
                empty_products: products.is_empty(),
                failed: failed.to_vec(),
                available_stores: self.compute_available_stores(products, global_search_active),
                visible_products,
                shown: self.shown,
            };
            (deduped, alt_offers, cached, next_sel)
        });
        if let Some((deduped, alt_offers, cached, next_sel)) = computed {
            self.visible = deduped;
            self.alt_offers = alt_offers;
            self.cached = cached;
            self.selected_deal_id = next_sel;
        } else {
            self.visible.clear();
            self.alt_offers.clear();
            self.cached = CachedView {
                empty_products: true,
                shown: self.shown,
                ..Default::default()
            };
        }
    }

    pub(crate) fn render_hub_actions(&self, _window: &Window, _cx: &App) -> Vec<AnyElement> {
        Vec::new()
    }

    fn schedule_enrichment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lookups = self
            .with_active_products(cx, |c, products, _| {
                self.visible
                    .iter()
                    .take(self.shown)
                    .filter_map(|&i| products.get(i))
                    .filter(|p| !c.enrichment_requested.contains(&p.id))
                    .map(|p| ProtonDbLookup {
                        key: p.id.clone(),
                        title: p.title.clone(),
                        gog_id: product_gog_id(p),
                        steam_app_id: p.steam_app_id.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !lookups.is_empty() {
            let target = self.cache.clone();
            window.defer(cx, move |_, cx| enrich_visible(target, lookups, cx));
        }
    }
}

#[cfg(test)]
mod tests;
