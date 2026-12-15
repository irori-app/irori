//! Less-is-More single-row command bar controls (5 borderless scope tabs,
//! unified Filters popover with region/stores/price-cap rail/switches, Sort
//! popover, removable active chips) and cross-store deduplication.

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_core::sort_key;
use irori_extras::discounts::{self, CatalogProduct, DealsRegion};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash};

use crate::common::{capsule_select, segmented_pill, segmented_track, tonal_pill_surface};
use crate::popovers::{popover_switch_row, popover_trigger_pill, sort_popover_row};

use super::*;

/// Deduplicate cross-store offers for the same game when viewing all stores,
/// returning the kept product indices and a map from each kept product ID to
/// all matching store offers sorted best-first.
pub(super) fn dedupe_cross_store(
    products: &[CatalogProduct],
    indices: &[usize],
    resolved_steam_ids: &HashMap<String, String>,
    region: &'static DealsRegion,
) -> (Vec<usize>, HashMap<String, Vec<CatalogProduct>>) {
    let mut order: Vec<String> = Vec::with_capacity(indices.len());
    let mut groups: HashMap<String, Vec<usize>> = HashMap::with_capacity(indices.len());

    for &idx in indices {
        let p = &products[idx];
        let key = deal_effective_steam_id(p, resolved_steam_ids)
            .map(|id| format!("s:{id}"))
            .or_else(|| p.itad_id.as_deref().map(|id| format!("i:{id}")))
            .unwrap_or_else(|| format!("t:{}", sort_key(&p.title)));
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(idx);
    }

    let mut kept = Vec::with_capacity(order.len());
    let mut offers_by_id: HashMap<String, Vec<CatalogProduct>> = HashMap::new();

    for key in order {
        let Some(mut group) = groups.remove(&key) else {
            continue;
        };
        if group.len() == 1 {
            kept.push(group[0]);
            continue;
        }
        // Prefer offers in the user's regional currency first, then lowest
        // numeric price, then highest discount, then ITAD-enriched entries.
        group.sort_by(|&a, &b| {
            let pa = &products[a];
            let pb = &products[b];
            let div_a = has_divergent_currency(pa, region).is_some();
            let div_b = has_divergent_currency(pb, region).is_some();
            div_a
                .cmp(&div_b)
                .then_with(|| {
                    final_amount(pa)
                        .partial_cmp(&final_amount(pb))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| discount_percent(pb).cmp(&discount_percent(pa)))
                .then_with(|| pb.itad_id.is_some().cmp(&pa.itad_id.is_some()))
                .then_with(|| {
                    pb.steam_review_pct
                        .is_some()
                        .cmp(&pa.steam_review_pct.is_some())
                })
        });

        // Deduplicate same store within the merged group (e.g. ITAD Steam + direct Steam).
        let mut seen_stores: HashSet<String> = HashSet::new();
        let mut unique_offers: Vec<CatalogProduct> = Vec::new();
        let mut best_review: Option<u8> = None;
        let mut best_review_count: Option<u32> = None;
        let mut best_steam_id: Option<String> = None;
        let mut best_itad_id: Option<String> = None;
        let mut any_low = false;
        for &i in &group {
            let p = &products[i];
            if best_review.is_none() {
                best_review = p.steam_review_pct;
            }
            if best_review_count.is_none() {
                best_review_count = p.steam_review_count;
            }
            if best_steam_id.is_none() {
                best_steam_id = p.steam_app_id.clone();
            }
            if best_itad_id.is_none() {
                best_itad_id = p.itad_id.clone();
            }
            if p.is_historical_low {
                any_low = true;
            }
            let sk = deal_store_key(p.store, p.store_name.as_deref());
            if seen_stores.insert(sk) {
                unique_offers.push(p.clone());
            }
        }
        let low_amount = unique_offers
            .iter()
            .find(|o| o.is_historical_low)
            .map(final_amount);
        if let Some(first) = unique_offers.first_mut() {
            if first.steam_review_pct.is_none() {
                first.steam_review_pct = best_review;
            }
            if first.steam_review_count.is_none() {
                first.steam_review_count = best_review_count;
            }
            if first.steam_app_id.is_none() {
                first.steam_app_id = best_steam_id;
            }
            if first.itad_id.is_none() {
                first.itad_id = best_itad_id;
            }
            if any_low && !first.is_historical_low {
                // Keep historical-low flag accurate if the best offer matches.
                first.is_historical_low =
                    low_amount.is_some_and(|low| final_amount(first) <= low + 0.01);
            }
        }

        let primary_idx = group[0];
        let primary_id = products[primary_idx].id.clone();
        offers_by_id.insert(primary_id, unique_offers);
        kept.push(primary_idx);
    }

    (kept, offers_by_id)
}

fn format_cap_label(cap_major: u64, currency: &str) -> SharedString {
    let price = discounts::format_money(cap_major as f64, currency);
    let clean = price.trim_end_matches(",00").trim_end_matches(".00");
    t_args("manage.deals.price_cap.under", &[("price", clean)])
}

impl DealsSection {
    pub(super) fn render_scope_tabs(
        &self,
        lows_count: usize,
        free_count: usize,
        wishlist_count: usize,
        bundles_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (primary, success, muted) = {
            let theme = cx.theme();
            (theme.primary, theme.success, theme.muted_foreground)
        };
        let hover = hover_wash(cx);
        let active_tab = self.scope_tab;

        let tabs = [
            (
                DealsScopeTab::Featured,
                t("manage.deals.tab.featured"),
                None,
                "deals-tab-featured",
            ),
            (
                DealsScopeTab::HistoricalLows,
                t("manage.deals.tab.lows"),
                (lows_count > 0).then_some(lows_count),
                "deals-tab-lows",
            ),
            (
                DealsScopeTab::Free,
                t("manage.deals.tab.free"),
                (free_count > 0).then_some(free_count),
                "deals-tab-free",
            ),
            (
                DealsScopeTab::Wishlist,
                t("manage.deals.tab.wishlist"),
                (wishlist_count > 0).then_some(wishlist_count),
                "deals-tab-wishlist",
            ),
            (
                DealsScopeTab::Bundles,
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
            .children(tabs.into_iter().map(|(tab, label, count, sel_id)| {
                let selected = tab == active_tab;
                let highlight_free = tab == DealsScopeTab::Free && !selected && count.is_some();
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
                        el.bg(primary.opacity(0.16))
                            .border_color(primary.opacity(0.58))
                            .text_color(primary)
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
            }))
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
                    current != DealSort::Discount,
                    cx,
                )
                .debug_selector(|| "deals-sort-trigger".into()),
            )
            .content(move |_, _, cx| {
                let items = [
                    (DealSort::Discount, IconName::Tag, success),
                    (DealSort::Featured, IconName::Sparkles, primary),
                    (DealSort::LowestPrice, IconName::TrendingDown, info),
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

    pub(super) fn render_filters_popover(
        &self,
        region: &'static DealsRegion,
        available_stores: Vec<(String, String)>,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let selected_stores = self.selected_stores.clone();
        let price_cap_idx = self.price_cap_idx;
        let hide_owned = self.hide_owned;
        let base_only = self.base_only;
        let deck_only = self.deck_only;
        let hidden = self.hidden_stores.clone();
        let region_select = self.region_select.clone();

        let active_count = selected_stores.len()
            + usize::from(price_cap_idx.is_some())
            + usize::from(deck_only)
            + usize::from(!base_only)
            + usize::from(hide_owned)
            + hidden.len();

        let mut all_stores = available_stores;
        for h in &hidden {
            let hk = h.trim().to_ascii_lowercase();
            if !hk.is_empty() && !all_stores.iter().any(|(ek, _)| *ek == hk) {
                all_stores.push((hk.clone(), store_display_for_key(&hk)));
            }
        }

        let trigger_label: SharedString = if active_count > 0 {
            let n = active_count.to_string();
            t_args("manage.deals.more_filters_active", &[("count", &n)])
        } else {
            t("manage.deals.filters_btn")
        };

        let (primary, muted) = {
            let theme = cx.theme();
            (theme.primary, theme.muted_foreground)
        };

        Popover::new("deals-filters-popover")
            .anchor(Anchor::TopRight)
            .trigger(
                popover_trigger_pill(
                    "deals-stores-menu",
                    IconName::SlidersHorizontal,
                    Some(trigger_label),
                    active_count > 0,
                    cx,
                )
                .debug_selector(|| "deals-stores-menu".into()),
            )
            .content(move |_, window, cx| {
                let v_reset = view.clone();
                let v_owned = view.clone();
                let v_base = view.clone();
                let v_deck = view.clone();
                let v_cap_none = view.clone();
                let v_cap_0 = view.clone();
                let v_cap_1 = view.clone();
                let show_reset = active_count > 0;
                let hairline = hairline_color(cx);

                v_flex()
                    .w(rems(22.0))
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("manage.deals.filters_title")),
                            )
                            .when(show_reset, |row| {
                                row.child(
                                    Button::new("deals-pop-reset")
                                        .ghost()
                                        .xsmall()
                                        .rounded_full()
                                        .label(t("manage.deals.clear_filters"))
                                        .on_click(move |_, w, cx| {
                                            let _ = v_reset.update(cx, |this, cx| {
                                                this.clear_filters(w, cx);
                                                this.show_all_stores(w, cx);
                                            });
                                        }),
                                )
                            }),
                    )
                    // Region / Currency selector
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.deals.region.label")),
                            )
                            .child(capsule_select(
                                &region_select,
                                IconName::Globe,
                                Some(rems(11.5)),
                                window,
                                cx,
                            )),
                    )
                    // Regional price cap segmented rail
                    .child(
                        v_flex()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.deals.price_cap.title")),
                            )
                            .child(
                                segmented_track(cx)
                                    .w_full()
                                    .child(
                                        segmented_pill(
                                            "deals-cap-any",
                                            price_cap_idx.is_none(),
                                            primary,
                                            cx,
                                        )
                                        .flex_1()
                                        .w_0()
                                        .child(t("manage.deals.price_cap.any"))
                                        .on_click(
                                            move |_, w, cx| {
                                                let _ = v_cap_none.update(cx, |this, cx| {
                                                    this.price_cap_idx = None;
                                                    this.apply_filter_change(w, cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        segmented_pill(
                                            "deals-cap-0",
                                            price_cap_idx == Some(0),
                                            primary,
                                            cx,
                                        )
                                        .flex_1()
                                        .w_0()
                                        .child(format_cap_label(
                                            region.price_caps[0],
                                            region.currency_code,
                                        ))
                                        .on_click(
                                            move |_, w, cx| {
                                                let _ = v_cap_0.update(cx, |this, cx| {
                                                    this.price_cap_idx = Some(0);
                                                    this.apply_filter_change(w, cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        segmented_pill(
                                            "deals-cap-1",
                                            price_cap_idx == Some(1),
                                            primary,
                                            cx,
                                        )
                                        .flex_1()
                                        .w_0()
                                        .child(format_cap_label(
                                            region.price_caps[1],
                                            region.currency_code,
                                        ))
                                        .on_click(
                                            move |_, w, cx| {
                                                let _ = v_cap_1.update(cx, |this, cx| {
                                                    this.price_cap_idx = Some(1);
                                                    this.apply_filter_change(w, cx);
                                                });
                                            },
                                        ),
                                    ),
                            ),
                    )
                    // Official store quick filter pills
                    .child(
                        v_flex()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.deals.stores_official_title")),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child({
                                        let all_active = selected_stores.is_empty();
                                        let v_all = view.clone();
                                        tonal_pill_surface(
                                            "deals-pop-st-all",
                                            all_active,
                                            primary,
                                            cx,
                                        )
                                        .child(t("manage.deals.stores_all"))
                                        .on_click(
                                            move |_, w, cx| {
                                                let _ = v_all.update(cx, |this, cx| {
                                                    if !this.selected_stores.is_empty() {
                                                        this.selected_stores.clear();
                                                        this.apply_filter_change(w, cx);
                                                    }
                                                });
                                            },
                                        )
                                    })
                                    .children(all_stores.iter().map(|(key, label)| {
                                        let selected = selected_stores.contains(key);
                                        let is_hidden = store_key_hidden(&hidden, key);
                                        let k_click = key.clone();
                                        let v_store = view.clone();
                                        tonal_pill_surface(
                                            ElementId::Name(format!("deals-pop-st-{key}").into()),
                                            selected,
                                            primary,
                                            cx,
                                        )
                                        .when(is_hidden, |el| el.opacity(0.45))
                                        .child(label.clone())
                                        .on_click(
                                            move |_, w, cx| {
                                                let _ = v_store.update(cx, |this, cx| {
                                                    if !this.selected_stores.remove(&k_click) {
                                                        this.selected_stores
                                                            .insert(k_click.clone());
                                                        if !this.scope_tab.is_deal_tab() {
                                                            this.scope_tab =
                                                                DealsScopeTab::Featured;
                                                        }
                                                    }
                                                    this.apply_filter_change(w, cx);
                                                });
                                            },
                                        )
                                    })),
                            ),
                    )
                    // Boolean preference switches
                    .child(
                        v_flex()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child(popover_switch_row(
                                "deals-pop-owned-row",
                                "deals-pop-owned-sw",
                                t("manage.deals.hide_owned"),
                                hide_owned,
                                move |_, w, cx| {
                                    let _ = v_owned.update(cx, |this, cx| {
                                        this.hide_owned = !this.hide_owned;
                                        let next = this.hide_owned;
                                        backend_op(cx, move |b| {
                                            b.settings.update_app(|s| s.deals_hide_owned = next);
                                        });
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                                cx,
                            ))
                            .child(popover_switch_row(
                                "deals-pop-base-row",
                                "deals-pop-base-sw",
                                t("manage.deals.base_games_only"),
                                base_only,
                                move |_, w, cx| {
                                    let _ = v_base.update(cx, |this, cx| {
                                        this.base_only = !this.base_only;
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                                cx,
                            ))
                            .child(popover_switch_row(
                                "deals-pop-deck-row",
                                "deals-pop-deck-sw",
                                t("manage.deals.deck_proton_only"),
                                deck_only,
                                move |_, w, cx| {
                                    let _ = v_deck.update(cx, |this, cx| {
                                        this.deck_only = !this.deck_only;
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                                cx,
                            )),
                    )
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
        if let Some(idx) = self.price_cap_idx {
            let lbl = format_cap_label(region.price_caps[idx], region.currency_code);
            chips.push(
                tonal_pill_surface("deals-chip-cap", true, primary, cx)
                    .child(lbl)
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.price_cap_idx = None;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if self.deck_only {
            chips.push(
                tonal_pill_surface("deals-chip-deck", true, primary, cx)
                    .child(t("manage.deals.deck_proton_only"))
                    .child(Icon::new(IconName::Close).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.deck_only = false;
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
