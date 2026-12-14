//! Virtualized catalog grid for `Stores -> Deals` (`Featured`, `Historical Lows`,
//! and `Wishlist` tabs), keeping only visible rows mounted in GPUI.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _, canvas, div, list,
};
use irori_extras::discounts::{CatalogProduct, DealsRegion};
use irori_ui::i18n::{t, t_args};

use super::{DealsScopeTab, DealsSection, PAGE, status_banner};

impl DealsSection {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_deals_list(
        &mut self,
        cols: usize,
        compact_modal: bool,
        region: &'static DealsRegion,
        total: usize,
        visible_products: Vec<CatalogProduct>,
        failed: Vec<&'static str>,
        has_active_chips: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_wishlist = self.scope_tab == DealsScopeTab::Wishlist;
        let has_header = is_wishlist || has_active_chips || !failed.is_empty();
        let header_slots = usize::from(has_header);
        let row_count = visible_products.len().div_ceil(cols.max(1));
        let has_more = total > self.shown;
        let remaining = total.saturating_sub(self.shown);
        let item_count = header_slots + row_count + usize::from(has_more);

        let next_key = (
            self.scope_tab,
            cols,
            compact_modal,
            has_active_chips,
            !failed.is_empty(),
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
        let width_tracker = self.grid_width.clone();
        let scheduled = Rc::new(Cell::new(false));
        let weak_view = cx.entity().downgrade();
        let list_view = weak_view.clone();

        let list_el = list(self.list_state.clone(), move |ix, window, cx| {
            let Some(view_entity) = list_view.upgrade() else {
                return div().into_any_element();
            };

            if has_header && ix == 0 {
                let warning = cx.theme().warning;
                let (active_chips, wishlist_bar) = view_entity.update(cx, |this, cx| {
                    (
                        this.render_active_chips(region, cx),
                        is_wishlist.then(|| this.render_wishlist_sync_bar(cx)),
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
                return v_flex()
                    .w_full()
                    .gap_2p5()
                    .pb_3()
                    .children(wishlist_bar)
                    .children(active_chips)
                    .children(partial_banner)
                    .into_any_element();
            }

            let body_ix = ix - header_slots;
            if has_more && body_ix == row_count {
                let n = remaining.to_string();
                let view_for_more = view_entity.clone();
                return h_flex()
                    .w_full()
                    .justify_center()
                    .pt_2()
                    .pb_3()
                    .child(
                        Button::new("deals-more")
                            .outline()
                            .small()
                            .rounded_full()
                            .label(t_args("manage.deals.more", &[("count", &n)]))
                            .on_click(move |_, window, cx| {
                                view_for_more.update(cx, |this, cx| {
                                    this.shown = this.shown.saturating_add(PAGE);
                                    this.schedule_enrichment(window, cx);
                                    cx.notify();
                                });
                            }),
                    )
                    .into_any_element();
            }

            let start = body_ix * cols.max(1);
            let end = (start + cols.max(1)).min(products.len());
            let mut row = h_flex().w_full().gap_3().pb_3().items_stretch();
            for p in &products[start..end] {
                let card_el = view_entity.update(cx, |this, cx| {
                    this.render_deal_grid(p, region, compact_modal, window, cx)
                });
                row = row.child(div().flex_1().min_w_0().child(card_el));
            }
            for _ in (end - start)..cols.max(1) {
                row = row.child(div().flex_1().min_w_0());
            }
            row.into_any_element()
        })
        .size_full();

        let _ = t("manage.deals.title");

        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(list_el)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        if bounds.size.width != width_tracker.get() {
                            width_tracker.set(bounds.size.width);
                            if !scheduled.replace(true) {
                                let view = weak_view.clone();
                                let scheduled = scheduled.clone();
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
                .inset_0(),
            )
            .into_any_element()
    }
}
