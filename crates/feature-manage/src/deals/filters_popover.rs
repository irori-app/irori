//! Unified playful Filters popover for `Stores -> Deals`: regional currency,
//! continuous max-price slider (`0` = Any) with quick low/high price sort,
//! multi-select official store pills with bundled brand SVGs, and semantic
//! toggle switches.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_extras::discounts::{self, DealsRegion};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo, surface_inset};

use crate::common::{capsule_select, tonal_pill_surface, wrapped_tooltip};
use crate::popovers::popover_trigger_pill;

use super::*;

fn format_money_clean(amount_major: u64, currency: &str) -> String {
    let price = discounts::format_money(amount_major as f64, currency);
    price
        .trim_end_matches(",00")
        .trim_end_matches(".00")
        .to_string()
}

pub(super) fn format_cap_label(cap_major: u64, currency: &str) -> SharedString {
    let clean = format_money_clean(cap_major, currency);
    t_args("manage.deals.price_cap.under", &[("price", &clean)])
}

fn store_chip_icon(key: &str) -> Option<Icon> {
    let logo = match key {
        "steam" => StoreLogo::Steam,
        "gog" => StoreLogo::Gog,
        "epic" => StoreLogo::EpicGames,
        "ubisoft" => StoreLogo::Ubisoft,
        _ => return None,
    };
    Some(logo.icon().xsmall())
}

#[allow(clippy::too_many_arguments)]
fn deals_switch_row(
    id: &'static str,
    switch_id: &'static str,
    icon: Icon,
    tone: Hsla,
    label: SharedString,
    checked: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .px_2p5()
        .py_1p5()
        .rounded(theme.radius)
        .bg(if checked {
            tone.opacity(0.08)
        } else {
            theme.secondary.opacity(0.55)
        })
        .border_1()
        .border_color(if checked {
            tone.opacity(0.36)
        } else {
            hairline_color(cx)
        })
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .min_w_0()
                .child(
                    h_flex()
                        .size(rems(1.45))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(tone.opacity(if checked { 0.18 } else { 0.11 }))
                        .text_color(tone)
                        .child(icon.xsmall()),
                )
                .child(div().text_xs().font_medium().truncate().child(label)),
        )
        .child(
            div().debug_selector(move || switch_id.to_string()).child(
                Switch::new(switch_id)
                    .small()
                    .checked(checked)
                    .on_click(on_toggle),
            ),
        )
        .into_any_element()
}

impl DealsSection {
    pub(super) fn render_filters_popover(
        &self,
        region: &'static DealsRegion,
        available_stores: Vec<(String, String)>,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let selected_stores = self.selected_stores.clone();
        let max_price_step = self.max_price_step;
        let price_slider = self.price_slider.clone();
        let current_sort = self.sort;
        let hide_owned = self.hide_owned;
        let base_only = self.base_only;
        let proton_only = self.proton_only;
        let hidden = self.hidden_stores.clone();
        let region_select = self.region_select.clone();

        let active_count = selected_stores.len()
            + usize::from(max_price_step > 0)
            + usize::from(proton_only)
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

        let (primary, success, warning, info, muted, mono) = {
            let theme = cx.theme();
            (
                theme.primary,
                theme.success,
                theme.warning,
                theme.info,
                theme.muted_foreground,
                theme.mono_font_family.clone(),
            )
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
                let v_proton = view.clone();
                let v_price_sort = view.clone();
                let v_cap_any = view.clone();
                let v_cap_mid = view.clone();
                let v_cap_max = view.clone();
                let v_cap_badge = view.clone();
                let show_reset = active_count > 0;
                let hairline = hairline_color(cx);
                let mid_step = PRICE_SLIDER_STEPS / 2;
                let max_cap_major = price_step_to_major(PRICE_SLIDER_STEPS, region).unwrap_or(1);
                let mid_cap_major = price_step_to_major(mid_step, region).unwrap_or(1);
                let active_cap = price_step_to_major(max_price_step, region);
                let cap_badge_lbl: SharedString = match active_cap {
                    Some(amt) => format_cap_label(amt, region.currency_code),
                    None => t("manage.deals.price_cap.any"),
                };
                let mid_lbl = format_money_clean(mid_cap_major, region.currency_code);
                let max_lbl = format_money_clean(max_cap_major, region.currency_code);

                v_flex()
                    .w(rems(22.5))
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(icon_halo(
                                        IconName::SlidersHorizontal,
                                        primary,
                                        rems(1.5),
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("manage.deals.filters_title")),
                                    ),
                            )
                            .when(show_reset, |row| {
                                row.child(
                                    Button::new("deals-pop-reset")
                                        .ghost()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::RotateCcw)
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
                    // Playful regional max-price slider + quick price order toggle (low ↔ high)
                    .child(
                        v_flex()
                            .gap_2()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child({
                                let (price_icon, price_lbl, price_tip, next_sort, price_active) =
                                    match current_sort {
                                        DealSort::LowestPrice => (
                                            IconName::ArrowUp,
                                            Some(t("manage.deals.sort.lowest_price")),
                                            t("manage.deals.sort.highest_price"),
                                            DealSort::HighestPrice,
                                            true,
                                        ),
                                        DealSort::HighestPrice => (
                                            IconName::ArrowDown,
                                            Some(t("manage.deals.sort.highest_price")),
                                            t("manage.deals.sort.lowest_price"),
                                            DealSort::LowestPrice,
                                            true,
                                        ),
                                        _ => (
                                            IconName::ArrowDownUp,
                                            None,
                                            t("manage.deals.sort.lowest_price"),
                                            DealSort::LowestPrice,
                                            false,
                                        ),
                                    };
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(
                                                Icon::new(IconName::Tag)
                                                    .xsmall()
                                                    .text_color(primary),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .text_color(muted)
                                                    .child(t("manage.deals.price_cap.title")),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(
                                                tonal_pill_surface(
                                                    "deals-pop-cap-live",
                                                    active_cap.is_some(),
                                                    primary,
                                                    cx,
                                                )
                                                .h(rems(1.5))
                                                .px_2()
                                                .font_family(mono.clone())
                                                .child(cap_badge_lbl)
                                                .when(active_cap.is_some(), |el| {
                                                    el.child(Icon::new(IconName::Close).xsmall())
                                                        .on_click(move |_, w, cx| {
                                                            let _ = v_cap_badge.update(
                                                                cx,
                                                                |this, cx| {
                                                                    this.set_max_price_step(
                                                                        0, w, cx,
                                                                    );
                                                                },
                                                            );
                                                        })
                                                }),
                                            )
                                            .child(
                                                tonal_pill_surface(
                                                    "deals-pop-price-sort",
                                                    price_active,
                                                    info,
                                                    cx,
                                                )
                                                .h(rems(1.5))
                                                .px_2()
                                                .tooltip(move |w, cx| {
                                                    wrapped_tooltip(price_tip.clone(), w, cx)
                                                })
                                                .child(Icon::new(price_icon).xsmall())
                                                .when_some(price_lbl, |el, lbl| el.child(lbl))
                                                .on_click(move |_, w, cx| {
                                                    let _ = v_price_sort.update(cx, |this, cx| {
                                                        this.sort = next_sort;
                                                        this.apply_filter_change(w, cx);
                                                    });
                                                }),
                                            ),
                                    )
                            })
                            .child(
                                surface_inset(cx)
                                    .px_3()
                                    .py_2()
                                    .gap_1p5()
                                    .child(Slider::new(&price_slider))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .child(
                                                div()
                                                    .id("deals-slider-mark-any")
                                                    .cursor_pointer()
                                                    .text_color(if max_price_step == 0 {
                                                        primary
                                                    } else {
                                                        muted
                                                    })
                                                    .on_click(move |_, w, cx| {
                                                        let _ = v_cap_any.update(cx, |this, cx| {
                                                            this.set_max_price_step(0, w, cx);
                                                        });
                                                    })
                                                    .child(t("manage.deals.price_cap.any")),
                                            )
                                            .child(
                                                div()
                                                    .id("deals-slider-mark-mid")
                                                    .cursor_pointer()
                                                    .text_color(if max_price_step == mid_step {
                                                        primary
                                                    } else {
                                                        muted
                                                    })
                                                    .on_click(move |_, w, cx| {
                                                        let _ = v_cap_mid.update(cx, |this, cx| {
                                                            this.set_max_price_step(
                                                                mid_step, w, cx,
                                                            );
                                                        });
                                                    })
                                                    .child(mid_lbl),
                                            )
                                            .child(
                                                div()
                                                    .id("deals-slider-mark-max")
                                                    .cursor_pointer()
                                                    .text_color(
                                                        if max_price_step == PRICE_SLIDER_STEPS {
                                                            primary
                                                        } else {
                                                            muted
                                                        },
                                                    )
                                                    .on_click(move |_, w, cx| {
                                                        let _ = v_cap_max.update(cx, |this, cx| {
                                                            this.set_max_price_step(
                                                                PRICE_SLIDER_STEPS,
                                                                w,
                                                                cx,
                                                            );
                                                        });
                                                    })
                                                    .child(max_lbl),
                                            ),
                                    ),
                            ),
                    )
                    // Official store multi-select pills with bundled brand SVGs
                    .child(
                        v_flex()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::ShoppingBag).xsmall().text_color(info),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(muted)
                                            .child(t("manage.deals.stores_official_title")),
                                    ),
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
                                        .child(Icon::new(IconName::Layers).xsmall())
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
                                        let brand_icon = store_chip_icon(key);
                                        let has_brand = brand_icon.is_some();
                                        tonal_pill_surface(
                                            ElementId::Name(format!("deals-pop-st-{key}").into()),
                                            selected,
                                            primary,
                                            cx,
                                        )
                                        .when(is_hidden, |el| el.opacity(0.45))
                                        .when_some(brand_icon, |el, ic| el.child(ic))
                                        .when(selected && !has_brand, |el| {
                                            el.child(Icon::new(IconName::Check).xsmall())
                                        })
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
                    // Playful semantic boolean preference switches
                    .child(
                        v_flex()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline)
                            .child(deals_switch_row(
                                "deals-pop-owned-row",
                                "deals-pop-owned-sw",
                                Icon::new(IconName::CircleCheck),
                                success,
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
                            .child(deals_switch_row(
                                "deals-pop-base-row",
                                "deals-pop-base-sw",
                                Icon::new(IconName::Gamepad2),
                                primary,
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
                            .child(deals_switch_row(
                                "deals-pop-proton-row",
                                "deals-pop-proton-sw",
                                Icon::empty().data(PROTONDB_SVG),
                                warning,
                                t("manage.deals.proton_only"),
                                proton_only,
                                move |_, w, cx| {
                                    let _ = v_proton.update(cx, |this, cx| {
                                        this.proton_only = !this.proton_only;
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
}
