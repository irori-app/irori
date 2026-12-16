//! Less-is-More single-row command bar controls (5 scope tabs with semantic
//! icons, Sort popover, and removable active filter chips).

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_extras::discounts::DealsRegion;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;

use crate::common::tonal_pill_surface;
use crate::popovers::{popover_trigger_pill, sort_popover_row};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DealsScopeTab {
    #[default]
    Sales,
    Free,
    Wishlist,
    Bundles,
}

impl DealsScopeTab {
    pub(crate) fn is_deal_tab(self) -> bool {
        matches!(self, DealsScopeTab::Sales | DealsScopeTab::Wishlist)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DealSort {
    #[default]
    Featured,
    Discount,
    LowestPrice,
    HighestPrice,
    TopRated,
}

impl DealSort {
    pub(super) fn id(self) -> &'static str {
        match self {
            DealSort::Discount => "discount",
            DealSort::Featured => "featured",
            DealSort::LowestPrice => "lowest_price",
            DealSort::HighestPrice => "highest_price",
            DealSort::TopRated => "top_rated",
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            DealSort::Discount => t("manage.deals.sort.discount"),
            DealSort::Featured => t("manage.deals.sort.featured"),
            DealSort::LowestPrice => t("manage.deals.sort.lowest_price"),
            DealSort::HighestPrice => t("manage.deals.sort.highest_price"),
            DealSort::TopRated => t("manage.deals.sort.top_rated"),
        }
    }
}

impl DealsSection {
    pub(super) fn render_scope_tabs(
        &self,
        free_count: usize,
        wishlist_count: usize,
        bundles_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, success, warning, info, muted) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.success,
                theme.warning,
                theme.info,
                theme.muted_foreground,
            )
        };
        let hover = hover_wash(cx);
        let active_tab = self.scope_tab;

        let tabs = [
            (
                DealsScopeTab::Sales,
                IconName::Tag,
                primary,
                t("manage.deals.tab.sales"),
                None,
                "deals-tab-sales",
            ),
            (
                DealsScopeTab::Free,
                IconName::Sparkles,
                success,
                t("manage.deals.tab.free"),
                (free_count > 0).then_some(free_count),
                "deals-tab-free",
            ),
            (
                DealsScopeTab::Wishlist,
                if active_tab == DealsScopeTab::Wishlist {
                    IconName::StarFill
                } else {
                    IconName::Star
                },
                warning,
                t("manage.deals.tab.wishlist"),
                (wishlist_count > 0).then_some(wishlist_count),
                "deals-tab-wishlist",
            ),
            (
                DealsScopeTab::Bundles,
                IconName::Package,
                info,
                t("manage.deals.tab.bundles"),
                (bundles_count > 0).then_some(bundles_count),
                "deals-tab-bundles",
            ),
        ];

        h_flex()
            .id("deals-scope-tabs")
            .gap_1()
            .items_center()
            .flex_wrap()
            .children(
                tabs.into_iter()
                    .map(|(tab, icon, icon_tone, label, count, sel_id)| {
                        let selected = tab == active_tab;
                        let highlight_free =
                            tab == DealsScopeTab::Free && !selected && count.is_some();
                        let active_fg = legible(
                            icon_tone,
                            &[cx.theme().background, cx.theme().secondary],
                            TEXT_CONTRAST,
                            cx,
                        );
                        h_flex()
                            .id(ElementId::Name(sel_id.into()))
                            .debug_selector(move || sel_id.into())
                            .items_center()
                            .gap_1p5()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .text_xs()
                            .font_semibold()
                            .cursor_pointer()
                            .when(selected, |el| {
                                el.bg(icon_tone.opacity(0.16))
                                    .border_color(icon_tone.opacity(0.58))
                                    .text_color(active_fg)
                            })
                            .when(!selected, |el| {
                                el.border_color(gpui_kit::transparent_black())
                                    .text_color(muted)
                                    .hover(move |s| s.bg(hover))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.scope_tab != tab {
                                    this.scope_tab = tab;
                                    this.editing_alert = false;
                                    this.apply_filter_change(window, cx);
                                }
                            }))
                            .child(Icon::new(icon).xsmall().text_color(if selected {
                                active_fg
                            } else {
                                icon_tone.opacity(0.85)
                            }))
                            .child(label)
                            .when_some(count, |row, n| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .rounded_full()
                                        .text_xs()
                                        .when(highlight_free, |b| {
                                            b.bg(success.opacity(0.16))
                                                .border_1()
                                                .border_color(success.opacity(0.45))
                                                .text_color(success)
                                        })
                                        .when(!highlight_free, |b| b.opacity(0.75))
                                        .child(n.to_string()),
                                )
                            })
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let current = self.sort;
        let current_lbl = current.label();
        let (primary, success, info, warning) = {
            let theme = cx.theme();
            (theme.primary, theme.success, theme.info, theme.warning)
        };

        Popover::new("deals-sort-popover")
            .anchor(Anchor::TopRight)
            .trigger(
                popover_trigger_pill(
                    "deals-sort-trigger",
                    IconName::ArrowDownUp,
                    Some(current_lbl),
                    current != DealSort::Featured,
                    cx,
                )
                .debug_selector(|| "deals-sort-trigger".into()),
            )
            .content(move |_, _, cx| {
                let items = [
                    (DealSort::Featured, IconName::Flame, primary),
                    (DealSort::Discount, IconName::Tag, success),
                    (DealSort::LowestPrice, IconName::ArrowDown, info),
                    (DealSort::HighestPrice, IconName::ArrowUp, info),
                    (DealSort::TopRated, IconName::Star, warning),
                ];
                v_flex()
                    .w(rems(13.5))
                    .gap_1()
                    .children(items.into_iter().map(|(sort, icon, tone)| {
                        let v = view.clone();
                        sort_popover_row(
                            ElementId::Name(format!("deals-sort-opt-{}", sort.id()).into()),
                            icon,
                            tone,
                            sort.label(),
                            current == sort,
                            move |_, w, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    if this.sort != sort {
                                        this.sort = sort;
                                        this.apply_filter_change(w, cx);
                                    }
                                });
                            },
                            cx,
                        )
                    }))
                    .into_any_element()
            })
            .into_any_element()
    }

    pub(super) fn render_active_chips(
        &self,
        region: &'static DealsRegion,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let primary = cx.theme().primary;
        let mut chips: Vec<AnyElement> = Vec::new();

        let mut sorted_stores: Vec<String> = self.selected_stores.iter().cloned().collect();
        sorted_stores.sort();
        for store_key in sorted_stores {
            let label = store_display_for_key(&store_key);
            let rm_key = store_key.clone();
            chips.push(
                tonal_pill_surface(
                    ElementId::Name(format!("deals-chip-store-{store_key}").into()),
                    true,
                    primary,
                    cx,
                )
                .child(label)
                .child(Icon::new(IconName::Close).xsmall())
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.selected_stores.remove(&rm_key);
                    this.apply_filter_change(w, cx);
                }))
                .into_any_element(),
            );
        }
        if let Some(amt) = price_step_to_major(self.max_price_step, region) {
            let lbl = filters_popover::format_cap_label(amt, region.currency_code);
            chips.push(
                tonal_pill_surface("deals-chip-cap", true, primary, cx)
                    .child(lbl)
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.set_max_price_step(0, w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if self.historical_lows_only {
            chips.push(
                tonal_pill_surface("deals-chip-lows", true, primary, cx)
                    .child(t("manage.deals.filter.historical_lows"))
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.historical_lows_only = false;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if self.proton_only {
            chips.push(
                tonal_pill_surface("deals-chip-proton", true, primary, cx)
                    .child(t("manage.deals.proton_only"))
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.proton_only = false;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if !self.base_only {
            chips.push(
                tonal_pill_surface("deals-chip-dlc", true, primary, cx)
                    .child(t("manage.deals.including_dlcs"))
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.base_only = true;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if !self.hidden_stores.is_empty() {
            let n = self.hidden_stores.len().to_string();
            chips.push(
                tonal_pill_surface("deals-chip-hidden", true, primary, cx)
                    .child(t_args("manage.deals.hidden_stores_chip", &[("count", &n)]))
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.show_all_stores(w, cx);
                    }))
                    .into_any_element(),
            );
        }

        if chips.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(chips)
                .into_any_element(),
        )
    }
}
