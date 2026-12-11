//! Variable-height virtualized catalog list for `Stores -> Deals`.
//!
//! Item `0` (when present) renders the `Free to claim` giveaway strip, active
//! filter chips, and any partial-load or GG.deals status banners so they scroll
//! smoothly off the top while only visible rows of deals are mounted.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, canvas, div,
    list,
};
use irori_core::DealsLayout;
use irori_extras::discounts::{CatalogProduct, DealsRegion, FreeGame};
use irori_ui::i18n::t_args;

use super::{DealsSection, PAGE, status_banner};

impl DealsSection {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_deals_list(
        &mut self,
        layout: DealsLayout,
        cols: usize,
        region: &'static DealsRegion,
        total: usize,
        visible_products: Vec<CatalogProduct>,
        free_games: Arc<Vec<FreeGame>>,
        failed: Vec<&'static str>,
        ggdeals_key_saved: bool,
        ggdeals_error: Option<SharedString>,
        has_active_chips: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_header = !free_games.is_empty()
            || has_active_chips
            || !failed.is_empty()
            || ggdeals_error.is_some();
        let header_slots = usize::from(has_header);
        let row_count = visible_products.len().div_ceil(cols);
        let has_more = total > self.shown;
        let remaining = total.saturating_sub(self.shown);
        let item_count = header_slots + row_count + usize::from(has_more);

        let next_key = (
            layout,
            cols,
            free_games.len(),
            has_active_chips,
            !failed.is_empty(),
            ggdeals_error.is_some(),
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

        let products = Rc::new(visible_products);
        let failed = Rc::new(failed);
        let ggdeals_error = Rc::new(ggdeals_error);
        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();

        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = weak_view.upgrade() else {
                return div().into_any_element();
            };

            if has_header && ix == 0 {
                let warning = cx.theme().warning;
                let (free_strip, active_chips) = view_entity.update(cx, |this, cx| {
                    (
                        this.render_free_strip(&free_games, window, cx),
                        this.render_active_chips(ggdeals_key_saved, cx),
                    )
                });
                let partial_banner = (!failed.is_empty()).then(|| {
                    status_banner(
                        "deals-partial",
                        IconName::TriangleAlert,
                        warning,
                        None,
                        t_args("manage.deals.partial", &[("stores", &failed.join(", "))]),
                        None,
                        cx,
                    )
                });
                let gg_banner = ggdeals_error.as_ref().as_ref().map(|err| {
                    status_banner(
                        "deals-ggdeals-error",
                        IconName::KeyRound,
                        warning,
                        None,
                        err.clone(),
                        None,
                        cx,
                    )
                });
                return v_flex()
                    .w_full()
                    .gap_3()
                    .pb_3()
                    .pr_1()
                    .children(free_strip)
                    .children(active_chips)
                    .children(partial_banner)
                    .children(gg_banner)
                    .into_any_element();
            }

            let row_ix = ix - header_slots;
            if row_ix >= row_count {
                let weak_btn = weak_view.clone();
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_1()
                    .pb_6()
                    .child(
                        Button::new("deals-more")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::ChevronDown)
                            .label(t_args(
                                "manage.deals.show_more",
                                &[("count", &remaining.to_string())],
                            ))
                            .on_click(move |_, window, cx| {
                                let _ = weak_btn.update(cx, |this, cx| {
                                    this.shown += PAGE;
                                    this.schedule_enrichment(window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .into_any_element();
            }

            if has_more && !scheduled.get() && row_ix + 2 >= row_count {
                scheduled.set(true);
                let view = weak_view.clone();
                window.defer(cx, move |window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.shown += PAGE;
                        this.schedule_enrichment(window, cx);
                        cx.notify();
                    });
                });
            }

            let start = row_ix * cols;
            let end = (start + cols).min(products.len());
            let row_cards: Vec<AnyElement> = view_entity.update(cx, |this, cx| {
                products[start..end]
                    .iter()
                    .map(|product| match layout {
                        DealsLayout::Grid => this.render_deal_grid(product, region, window, cx),
                        DealsLayout::List => this.render_deal_list(product, region, window, cx),
                    })
                    .collect()
            });
            div()
                .w_full()
                .pb_3p5()
                .pr_1()
                .grid()
                .grid_cols(cols as u16)
                .gap_3p5()
                .children(row_cards)
                .into_any_element()
        })
        .size_full();

        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                canvas(
                    move |bounds, window, _| {
                        if width_tracker.replace(bounds.size.width) != bounds.size.width {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(list_el)
            .into_any_element()
    }
}
