//! GPUI `Render` implementation for [`DealsSection`].

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_extras::discounts::{CatalogProduct, DealBundle, FreeGame};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{capsule_input, card_grid_columns, tonal_pill_surface};

use super::bundles_view;
use super::free_grid;
use super::{
    DealsScopeTab, DealsSection, DealsState, SIDE_PANEL_MIN_PX, SearchState, active_region, load,
    region_items, region_selected_index, status_banner,
};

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
                            let filtered_storage;
                            let free_slice: &[FreeGame] = if search_q.is_empty() {
                                free_games.as_slice()
                            } else {
                                filtered_storage = free_games
                                    .iter()
                                    .filter(|g| {
                                        g.title.to_lowercase().contains(&search_q)
                                            || g.store
                                                .display_name()
                                                .to_lowercase()
                                                .contains(&search_q)
                                    })
                                    .cloned()
                                    .collect::<Vec<_>>();
                                &filtered_storage
                            };
                            v_flex()
                                .id("deals-free-scroll")
                                .size_full()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(free_grid::render_free_grid(
                                    free_slice, full_cols, window, cx,
                                ))
                                .into_any_element()
                        }
                        DealsScopeTab::Bundles => {
                            let filtered_storage;
                            let bundle_slice: &[DealBundle] = if search_q.is_empty() {
                                bundles.as_slice()
                            } else {
                                filtered_storage = bundles
                                    .iter()
                                    .filter(|b| {
                                        b.title.to_lowercase().contains(&search_q)
                                            || b.store.to_lowercase().contains(&search_q)
                                            || b.games
                                                .iter()
                                                .any(|g| g.to_lowercase().contains(&search_q))
                                    })
                                    .cloned()
                                    .collect::<Vec<_>>();
                                &filtered_storage
                            };
                            let view_for_bundles = cx.entity().downgrade();
                            v_flex()
                                .id("deals-bundles-scroll")
                                .size_full()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .child(bundles_view::render_bundles_grid(
                                    bundle_slice,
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
