//! Tactile command-bar popovers (Sort, unified Filters & Stores, geometric
//! wireframe Layout switcher), active filter chips, and cross-store deal
//! deduplication for [`DealsSection`].

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{DealsLayout, sort_key};
use irori_extras::discounts::{CatalogProduct, DealsRegion};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::common::{backend_op, segmented_pill, segmented_track, tonal_pill_surface};
use crate::popovers::{
    LayoutPreviewKind, popover_switch_row, popover_trigger_pill, sort_popover_row,
    wireframe_layout_card,
};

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
        // Prefer offers in the user's regional currency first, then highest
        // discount, then lowest numeric price.
        group.sort_by(|&a, &b| {
            let pa = &products[a];
            let pb = &products[b];
            let div_a = has_divergent_currency(pa, region).is_some();
            let div_b = has_divergent_currency(pb, region).is_some();
            div_a
                .cmp(&div_b)
                .then_with(|| discount_percent(pb).cmp(&discount_percent(pa)))
                .then_with(|| {
                    final_amount(pa)
                        .partial_cmp(&final_amount(pb))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        let primary_idx = group[0];
        let primary_id = products[primary_idx].id.clone();
        let all_offers: Vec<CatalogProduct> =
            group.into_iter().map(|i| products[i].clone()).collect();
        offers_by_id.insert(primary_id, all_offers);
        kept.push(primary_idx);
    }

    (kept, offers_by_id)
}

impl DealsSection {
    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let current = self.sort;
        let current_lbl = current.label();
        let (primary, success, info) = {
            let theme = cx.theme();
            (theme.primary, theme.success, theme.info)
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
                    (DealSort::Featured, IconName::Sparkles, primary),
                    (DealSort::Discount, IconName::Tag, success),
                    (DealSort::LowestPrice, IconName::TrendingDown, info),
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

    pub(super) fn render_layout_popover(
        &self,
        layout: DealsLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = match layout {
            DealsLayout::Grid => IconName::LayoutGrid,
            DealsLayout::List => IconName::List,
        };
        let muted = cx.theme().muted_foreground;

        Popover::new("deals-layout-popover")
            .anchor(Anchor::TopRight)
            .trigger(
                popover_trigger_pill("deals-layout-trigger", icon, None, false, cx)
                    .debug_selector(|| "deals-layout-trigger".into()),
            )
            .content(move |_, _, cx| {
                v_flex()
                    .w(rems(16.5))
                    .gap_2p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.deals.layout_title")),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(wireframe_layout_card(
                                "deals-layout-grid",
                                LayoutPreviewKind::Grid,
                                t("manage.deals.layout.grid"),
                                layout == DealsLayout::Grid,
                                |_, _, cx| {
                                    backend_op(cx, |b| {
                                        b.settings
                                            .update_app(|s| s.deals_layout = DealsLayout::Grid);
                                    });
                                },
                                cx,
                            ))
                            .child(wireframe_layout_card(
                                "deals-layout-list",
                                LayoutPreviewKind::List,
                                t("manage.deals.layout.list"),
                                layout == DealsLayout::List,
                                |_, _, cx| {
                                    backend_op(cx, |b| {
                                        b.settings
                                            .update_app(|s| s.deals_layout = DealsLayout::List);
                                    });
                                },
                                cx,
                            )),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    pub(super) fn render_filters_popover(
        &self,
        ggdeals_key_saved: bool,
        dynamic_extras: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let hl_only = self.historical_low_only;
        let hide_owned = self.hide_owned;
        let lib_rel = self.library_related;
        let shop = self.shop_filter;
        let hidden = self.hidden_stores.clone();

        let active_count = usize::from(ggdeals_key_saved && hl_only)
            + usize::from(hide_owned)
            + usize::from(lib_rel)
            + usize::from(ggdeals_key_saved && shop != ShopFilter::Official)
            + hidden.len();

        let mut all_stores: Vec<(String, String)> = TOP_DEAL_STORES
            .iter()
            .map(|(k, n)| ((*k).to_string(), (*n).to_string()))
            .chain(extra_deal_stores().map(|(k, n)| (k.to_string(), n.to_string())))
            .chain(dynamic_extras)
            .collect();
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

        let (primary, warning, muted) = {
            let theme = cx.theme();
            (theme.primary, theme.warning, theme.muted_foreground)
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
            .content(move |_, _, cx| {
                let v_reset = view.clone();
                let v_low = view.clone();
                let v_owned = view.clone();
                let v_rel = view.clone();
                let show_reset = active_count > 0;
                let hairline = hairline_color(cx);

                v_flex()
                    .w(rems(21.5))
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
                    .child(
                        v_flex()
                            .gap_1p5()
                            .when(ggdeals_key_saved, |col| {
                                col.child(popover_switch_row(
                                    "deals-pop-low-row",
                                    "deals-pop-low-sw",
                                    t("manage.deals.historical_low_filter"),
                                    hl_only,
                                    move |_, w, cx| {
                                        let _ = v_low.update(cx, |this, cx| {
                                            this.historical_low_only = !this.historical_low_only;
                                            this.apply_filter_change(w, cx);
                                        });
                                    },
                                    cx,
                                ))
                            })
                            .child(popover_switch_row(
                                "deals-pop-owned-row",
                                "deals-pop-owned-sw",
                                t("manage.deals.hide_owned"),
                                hide_owned,
                                move |_, w, cx| {
                                    let _ = v_owned.update(cx, |this, cx| {
                                        let next = !this.hide_owned;
                                        this.hide_owned = next;
                                        backend_op(cx, move |b| {
                                            b.settings.update_app(|s| s.deals_hide_owned = next);
                                        });
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                                cx,
                            ))
                            .child(popover_switch_row(
                                "deals-pop-rel-row",
                                "deals-pop-rel-sw",
                                t("manage.deals.library_related"),
                                lib_rel,
                                move |_, w, cx| {
                                    let _ = v_rel.update(cx, |this, cx| {
                                        this.library_related = !this.library_related;
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                                cx,
                            )),
                    )
                    .when(ggdeals_key_saved, |col| {
                        let shop_opts = [
                            (
                                "deals-pop-shop-official",
                                ShopFilter::Official,
                                t("manage.deals.shop_type.official"),
                                primary,
                            ),
                            (
                                "deals-pop-shop-all",
                                ShopFilter::All,
                                t("manage.deals.shop_type.all"),
                                primary,
                            ),
                            (
                                "deals-pop-shop-keyshops",
                                ShopFilter::Keyshops,
                                t("manage.deals.shop_type.keyshops"),
                                warning,
                            ),
                        ];
                        col.child(
                            v_flex()
                                .gap_1p5()
                                .pt_2()
                                .border_t_1()
                                .border_color(hairline)
                                .child(segmented_track(cx).w_full().children(
                                    shop_opts.into_iter().map(|(id, opt, lbl, tone)| {
                                        let v = view.clone();
                                        segmented_pill(id, shop == opt, tone, cx)
                                            .flex_1()
                                            .w_0()
                                            .child(lbl)
                                            .on_click(move |_, w, cx| {
                                                let _ = v.update(cx, |this, cx| {
                                                    this.shop_filter = opt;
                                                    this.apply_filter_change(w, cx);
                                                });
                                            })
                                    }),
                                )),
                        )
                    })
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
                                    .child(t("manage.deals.visible_stores")),
                            )
                            .child(h_flex().flex_wrap().gap_1p5().children(
                                all_stores.iter().enumerate().map(|(ix, (key, name))| {
                                    let on = !store_key_hidden(&hidden, key);
                                    let key_click = key.clone();
                                    let v = view.clone();
                                    tonal_pill_surface(
                                        ElementId::Name(format!("deals-vis-store-{ix}").into()),
                                        on,
                                        primary,
                                        cx,
                                    )
                                    .py_0p5()
                                    .child(
                                        Icon::new(if on {
                                            IconName::Check
                                        } else {
                                            IconName::Plus
                                        })
                                        .xsmall(),
                                    )
                                    .child(name.clone())
                                    .on_click(
                                        move |_, w, cx| {
                                            let _ = v.update(cx, |this, cx| {
                                                this.toggle_store_hidden(key_click.clone(), w, cx);
                                            });
                                        },
                                    )
                                }),
                            )),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    pub(super) fn render_active_chips(
        &self,
        ggdeals_key_saved: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (primary, success, warning) = {
            let theme = cx.theme();
            (theme.primary, theme.success, theme.warning)
        };
        let mut chips: Vec<AnyElement> = Vec::new();
        if ggdeals_key_saved && self.historical_low_only {
            chips.push(
                tonal_pill_surface("deals-chip-low", true, success, cx)
                    .py_0p5()
                    .child(t("manage.deals.historical_low_filter"))
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.historical_low_only = false;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if self.hide_owned {
            chips.push(
                tonal_pill_surface("deals-chip-owned", true, primary, cx)
                    .py_0p5()
                    .child(t("manage.deals.hide_owned"))
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.hide_owned = false;
                        backend_op(cx, |b| {
                            b.settings.update_app(|s| s.deals_hide_owned = false)
                        });
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if self.library_related {
            chips.push(
                tonal_pill_surface("deals-chip-rel", true, primary, cx)
                    .py_0p5()
                    .child(t("manage.deals.library_related"))
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.library_related = false;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if ggdeals_key_saved && self.shop_filter != ShopFilter::Official {
            let (lbl, tone) = match self.shop_filter {
                ShopFilter::All => (t("manage.deals.shop_type.all"), primary),
                ShopFilter::Keyshops => (t("manage.deals.shop_type.keyshops"), warning),
                ShopFilter::Official => unreachable!(),
            };
            chips.push(
                tonal_pill_surface("deals-chip-shop", true, tone, cx)
                    .py_0p5()
                    .child(lbl)
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.shop_filter = ShopFilter::Official;
                        this.apply_filter_change(w, cx);
                    }))
                    .into_any_element(),
            );
        }
        if !self.hidden_stores.is_empty() {
            let n = self.hidden_stores.len().to_string();
            chips.push(
                tonal_pill_surface("deals-chip-hidden", true, primary, cx)
                    .py_0p5()
                    .child(t_args("manage.deals.stores_menu_hidden", &[("count", &n)]))
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(|this, _, w, cx| this.show_all_stores(w, cx)))
                    .into_any_element(),
            );
        }
        (!chips.is_empty()).then(|| {
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(chips)
                .into_any_element()
        })
    }
}
