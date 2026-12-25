//! GPUI `Render` implementation and virtualized catalog list for [`DealsSection`].

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, list, rems,
};
use irori_extras::discounts::{DealBundle, DealsRegion, FreeGame};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, cap_btn_xs, cap_icon_btn, capsule_input, card_grid_columns, row_between,
    status_banner_card, tonal_pill_surface,
};

use super::sections::{empty_state_box, render_bundles_grid, render_free_grid};
use super::{
    DealsScopeTab, DealsSection, DealsState, PAGE, SIDE_PANEL_MIN_PX, SearchState, active_region,
    load,
};

fn filter_slice<'a, T: Clone>(
    items: &'a [T],
    q: &str,
    pred: impl Fn(&T, &str) -> bool,
) -> Cow<'a, [T]> {
    if q.is_empty() {
        Cow::Borrowed(items)
    } else {
        Cow::Owned(items.iter().filter(|x| pred(x, q)).cloned().collect())
    }
}

fn scroll_pane(id: &'static str, content: AnyElement) -> AnyElement {
    v_flex()
        .id(id)
        .size_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(content)
        .into_any_element()
}

impl DealsSection {
    fn render_deals_list(
        &mut self,
        cols: usize,
        compact_modal: bool,
        region: &'static DealsRegion,
        has_active_chips: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (total, stride) = (self.visible.len(), cols.max(1));
        let is_wishlist = self.scope_tab == DealsScopeTab::Wishlist;
        let has_header = is_wishlist || has_active_chips || !self.cached.failed.is_empty();
        let header_slots = usize::from(has_header);
        let row_count = self.cached.visible_products.len().div_ceil(stride);
        let has_more = total > self.shown;
        let remaining = total.saturating_sub(self.shown);
        let item_count = header_slots + row_count + usize::from(has_more);
        let next_key = (
            self.scope_tab,
            cols,
            compact_modal,
            has_active_chips,
            !self.cached.failed.is_empty(),
            total,
        );
        if self.list_key != next_key {
            self.list_key = next_key;
            self.list_count = item_count;
            self.list_state.reset(item_count);
        } else if self.list_count != item_count {
            let old = self.list_count;
            self.list_count = item_count;
            if item_count > old {
                let splice_at = old.saturating_sub(usize::from(has_more));
                self.list_state
                    .splice(splice_at..old, item_count - splice_at);
            } else {
                self.list_state.reset(item_count);
            }
        }

        let products = Rc::new(self.cached.visible_products.clone());
        let failed = Rc::new(self.cached.failed.clone());
        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();
        let list_view = weak_view.clone();

        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = list_view.upgrade() else {
                return div().into_any_element();
            };
            if has_header && ix == 0 {
                let (chips, wish_bar) = view_entity.update(cx, |this, cx| {
                    (
                        this.render_active_chips(region, cx),
                        is_wishlist.then(|| this.render_wishlist_sync_bar(cx)),
                    )
                });
                let partial = (!failed.is_empty()).then(|| {
                    status_banner_card(
                        "deals-partial",
                        IconName::TriangleAlert,
                        UiColors::of(cx).warning,
                        None,
                        t_args("manage.deals.partial", &[("stores", &failed.join(", "))]),
                        None,
                        cx,
                    )
                });
                return v_flex()
                    .w_full()
                    .gap_2p5()
                    .pb_3()
                    .children(wish_bar)
                    .children(chips)
                    .children(partial)
                    .into_any_element();
            }
            let body_ix = ix - header_slots;
            if has_more && body_ix == row_count {
                let more_btn = cap_btn(
                    "deals-more",
                    CapsuleBtnVariant::Outline,
                    None,
                    t_args("manage.deals.more", &[("count", &remaining.to_string())]),
                    move |_, w, cx| {
                        view_entity.update(cx, |this, cx| {
                            this.shown = this.shown.saturating_add(PAGE);
                            this.schedule_enrichment(w, cx);
                            cx.notify();
                        });
                    },
                );
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_2()
                    .pb_3()
                    .child(more_btn)
                    .into_any_element();
            }
            let start = body_ix * stride;
            let end = (start + stride).min(products.len());
            let cards = products.get(start..end).unwrap_or(&[]).iter().map(|p| {
                let card_el = view_entity.update(cx, |this, cx| {
                    this.render_deal_grid(p, region, compact_modal, window, cx)
                });
                div().flex_1().min_w_0().child(card_el)
            });
            h_flex()
                .w_full()
                .gap_3()
                .pb_3()
                .items_stretch()
                .children(cards)
                .children((0..(stride - (end - start))).map(|_| div().flex_1().min_w_0()))
                .into_any_element()
        })
        .size_full();

        let resize_probe = canvas(
            move |bounds, window, cx| {
                if bounds.size.width != width_tracker.get() {
                    width_tracker.set(bounds.size.width);
                    if !scheduled.replace(true) {
                        let (view, scheduled) = (weak_view.clone(), scheduled.clone());
                        window.defer(cx, move |_, cx| {
                            scheduled.set(false);
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(list_el)
            .child(resize_probe)
            .into_any_element()
    }

    fn render_command_bar(
        &self,
        counts: (usize, usize, usize),
        (search_loading, is_loading): (bool, bool),
        region: &'static DealsRegion,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_deal_tab = self.scope_tab.is_deal_tab();
        let c = UiColors::of(cx);
        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(c.muted)
            .into_any_element();
        let search_box = h_flex()
            .w(rems(13.0))
            .gap_1p5()
            .items_center()
            .child(capsule_input(
                &self.search,
                Some(search_icon),
                true,
                true,
                window,
                cx,
            ))
            .when(is_deal_tab && search_loading, |r| {
                r.child(Spinner::new().small())
            });
        let cache_for_reload = self.cache.clone();
        let mut reload_btn = cap_icon_btn(
            "deals-reload",
            Size::Small,
            IconName::RefreshCw,
            t("manage.deals.reload"),
            move |_, _, cx| load(cache_for_reload.clone(), region, true, cx),
        );
        reload_btn.variant = CapsuleBtnVariant::Outline;
        reload_btn.disabled = is_loading;

        row_between()
            .gap_2()
            .flex_shrink_0()
            .flex_wrap()
            .pb_2p5()
            .border_b_1()
            .border_color(c.hairline)
            .child(self.render_scope_tabs(counts, cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(search_box)
                    .children(is_deal_tab.then(|| self.render_filters_popover(region, cx)))
                    .children(is_deal_tab.then(|| self.render_sort_popover(cx)))
                    .child(reload_btn),
            )
            .into_any_element()
    }

    fn render_tab_body(
        &mut self,
        free_games: &[FreeGame],
        bundles: &[DealBundle],
        region: &'static DealsRegion,
        global_active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let q = self.search.read(cx).value().trim().to_lowercase();
        match self.scope_tab {
            DealsScopeTab::Free => {
                let items = filter_slice(free_games, &q, |g, q| {
                    g.title.to_lowercase().contains(q)
                        || g.store.display_name().to_lowercase().contains(q)
                });
                let cols = card_grid_columns(&self.grid_width, 18.5, 4, window).max(1);
                scroll_pane(
                    "deals-free-scroll",
                    render_free_grid(&items, cols, window, cx),
                )
            }
            DealsScopeTab::Bundles => {
                let items = filter_slice(bundles, &q, |b, q| {
                    b.title.to_lowercase().contains(q)
                        || b.store.to_lowercase().contains(q)
                        || b.games.iter().any(|g| g.to_lowercase().contains(q))
                });
                let cols = card_grid_columns(&self.grid_width, 22.0, 3, window).max(1);
                let grid = render_bundles_grid(
                    &items,
                    cols,
                    &self.expanded_bundles,
                    cx.entity().downgrade(),
                    cx,
                );
                scroll_pane("deals-bundles-scroll", grid)
            }
            _ => {
                let selected = self
                    .selected_deal_id
                    .as_deref()
                    .and_then(|sel| self.cached.visible_products.iter().find(|p| p.id == sel))
                    .or_else(|| self.cached.visible_products.first())
                    .cloned();
                let window_w: f32 = irori_ui::style::visible_size(window).width.into();
                let show_side = selected.is_some() && window_w >= SIDE_PANEL_MIN_PX;
                let has_chips = self.filters.chip_count() > 0;
                let cols = card_grid_columns(
                    &self.grid_width,
                    18.5,
                    if show_side { 3 } else { 4 },
                    window,
                )
                .max(1);

                let left = if self.cached.visible_products.is_empty() {
                    let c = UiColors::of(cx);
                    let wishlist_bar = (self.scope_tab == DealsScopeTab::Wishlist)
                        .then(|| self.render_wishlist_sync_bar(cx));
                    let (icon, msg) = if self.scope_tab == DealsScopeTab::Wishlist {
                        (IconName::Star, t("manage.deals.wishlist.empty"))
                    } else if global_active {
                        (IconName::Tag, t("manage.deals.search_empty"))
                    } else if self.cached.empty_products {
                        (IconName::Tag, t("manage.deals.none"))
                    } else {
                        (IconName::Tag, t("manage.deals.no_match"))
                    };
                    let reset_btn = has_chips.then(|| {
                        tonal_pill_surface("deals-empty-reset", false, c.primary, cx)
                            .debug_selector(|| "deals-empty-reset".into())
                            .h(rems(1.9))
                            .child(Icon::new(IconName::RotateCcw).xsmall())
                            .child(t("manage.deals.clear_filters"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.clear_filters(w, cx);
                                this.show_all_stores(w, cx);
                            }))
                            .into_any_element()
                    });
                    scroll_pane(
                        "deals-empty-scroll",
                        v_flex()
                            .w_full()
                            .gap_3()
                            .children(wishlist_bar)
                            .children(self.render_active_chips(region, cx))
                            .child(empty_state_box(icon, msg, reset_btn, cx))
                            .into_any_element(),
                    )
                } else {
                    self.render_deals_list(cols, !show_side, region, has_chips, cx)
                };

                if show_side && let Some(sel) = selected.as_ref() {
                    let side = self.render_comparison_panel(sel, region, false, window, cx);
                    h_flex()
                        .size_full()
                        .min_h_0()
                        .gap_4()
                        .child(div().flex_1().min_w_0().h_full().child(left))
                        .child(side)
                        .into_any_element()
                } else {
                    left
                }
            }
        }
    }
}

impl Render for DealsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            self.search.update(cx, |s, cx| {
                s.set_placeholder(t("manage.deals.search"), window, cx)
            });
            let setting = models(cx).settings.read(cx).app.deals_region.clone();
            self.refresh_region_select(&setting, true, window, cx);
        }

        let region = active_region(cx);
        let (state, search_state, wishlist_count) = {
            let cache = self.cache.read(cx);
            (
                cache.state.clone(),
                cache.search_state.clone(),
                cache.displayable_wishlist_counts.0,
            )
        };
        let c = UiColors::of(cx);
        let (free_games, bundles): (Arc<Vec<FreeGame>>, Arc<Vec<DealBundle>>) = match &state {
            DealsState::Loaded {
                free_games,
                bundles,
                ..
            } => (Arc::clone(free_games), Arc::clone(bundles)),
            _ => (Arc::default(), Arc::default()),
        };
        let standalone_header = (!self.embedded).then(|| {
            row_between()
                .gap_2()
                .flex_shrink_0()
                .child(div().text_base().font_bold().child(t("manage.deals.title")))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .children(self.render_hub_actions(window, cx)),
                )
        });

        let (global_active, search_loading, is_loading) = (
            self.is_global_search_active(cx),
            matches!(search_state, SearchState::Loading(_)),
            matches!(state, DealsState::Loading),
        );
        if self.cached.loaded && self.cached.shown != self.shown {
            self.rebuild_visible_products(cx);
        }

        let (pinned_toolbar, body): (Option<AnyElement>, AnyElement) =
            match (&state, self.cached.loaded) {
                (DealsState::Idle | DealsState::Loading, false) => (
                    None,
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(c.muted)
                        .child(Spinner::new().small())
                        .child(t("manage.deals.loading"))
                        .into_any_element(),
                ),
                (DealsState::Failed(message), false) => (
                    None,
                    status_banner_card(
                        "deals-error",
                        IconName::CircleAlert,
                        c.danger,
                        Some(t("manage.deals.failed")),
                        message.clone(),
                        None,
                        cx,
                    ),
                ),
                (DealsState::Unavailable, false) => {
                    let retry = cap_btn_xs(
                        "deals-unavailable-retry",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::RefreshCw),
                        t("manage.deals.reload"),
                        cx.listener(move |this, _, _, cx| {
                            load(this.cache.clone(), region, true, cx)
                        }),
                    )
                    .into_any_element();
                    (
                        None,
                        status_banner_card(
                            "deals-error",
                            IconName::WifiOff,
                            c.danger,
                            Some(t("manage.deals.failed")),
                            t("manage.deals.unavailable"),
                            Some(retry),
                            cx,
                        ),
                    )
                }
                (_, true) => (
                    Some(self.render_command_bar(
                        (free_games.len(), wishlist_count, bundles.len()),
                        (search_loading, is_loading),
                        region,
                        window,
                        cx,
                    )),
                    self.render_tab_body(&free_games, &bundles, region, global_active, window, cx),
                ),
                (_, false) => (None, div().into_any_element()),
            };

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .track_focus(&self.focus_handle)
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::FocusSearch, window, cx| {
                    this.search.update(cx, |s, cx| s.focus(window, cx));
                }),
            )
            .image_cache(self.images.clone())
            .children(standalone_header)
            .children(pinned_toolbar)
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}
