//! Command-bar controls for `Stores -> Deals`: scope tabs, Sort popover,
//! Filters popover (region, max-price slider, store pills, boolean switches),
//! region choices, and removable active filter chips.

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::select::SelectItem;
use gpui_kit::component::slider::Slider;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::component::{IndexPath, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_extras::discounts::{self, DEALS_REGIONS, DealsRegion};
use irori_ui::components::{CapsuleBtnVariant, StoreLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{icon_halo, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{
    backend_op, cap_btn_xs, capsule_select, heading_xs, row_between, segmented_pill,
    segmented_track, title_sm, tonal_pill_surface,
};
use crate::popovers::{popover_trigger_pill, sort_popover_row};

use super::{
    DealFilters, DealsSection, PRICE_SLIDER_STEPS, PROTONDB_SVG, price_step_to_major,
    store_display_for_key, store_key_hidden,
};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SelectChoice {
    pub(super) value: SharedString,
    pub(super) title: SharedString,
}

impl SelectItem for SelectChoice {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub(super) fn region_items(system_locale: Option<&str>) -> Vec<SelectChoice> {
    let code = discounts::resolve_region("", system_locale).code;
    std::iter::once(SelectChoice {
        value: "".into(),
        title: t_args("manage.deals.region.auto", &[("code", code)]),
    })
    .chain(DEALS_REGIONS.iter().map(|r| SelectChoice {
        value: r.code.into(),
        title: r.label.into(),
    }))
    .collect()
}

pub(super) fn region_selected_index(setting: &str) -> IndexPath {
    let norm = setting.trim();
    let row = if norm.is_empty() || norm.eq_ignore_ascii_case("auto") {
        0
    } else {
        discounts::find_region(norm)
            .and_then(|t| DEALS_REGIONS.iter().position(|r| r.code == t.code))
            .map_or(0, |i| i + 1)
    };
    IndexPath::default().row(row)
}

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

fn format_money_clean(amount_major: u64, currency: &str) -> String {
    discounts::format_money(amount_major as f64, currency)
        .trim_end_matches(",00")
        .trim_end_matches(".00")
        .to_string()
}

fn format_cap_label(cap_major: u64, currency: &str) -> SharedString {
    t_args(
        "manage.deals.price_cap.under",
        &[("price", &format_money_clean(cap_major, currency))],
    )
}

pub(super) fn store_chip_icon(key: &str) -> Option<AnyElement> {
    let logo = match key {
        "steam" => StoreLogo::Steam,
        "gog" => StoreLogo::Gog,
        "epic" => StoreLogo::EpicGames,
        "ubisoft" => StoreLogo::Ubisoft,
        "nuuvem" => StoreLogo::Nuuvem,
        "gamersgate" | "gamers gate" => StoreLogo::GamersGate,
        "gmg" => StoreLogo::GreenManGaming,
        "fanatical" => StoreLogo::Fanatical,
        "humble" => StoreLogo::HumbleBundle,
        "indiegala" | "indie gala" => StoreLogo::IndieGala,
        _ => return None,
    };
    Some(logo.icon().small().into_any_element())
}

fn removable_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    tonal_pill_surface(id, true, tone, cx)
        .child(label.into())
        .child(Icon::new(IconName::Close).xsmall())
        .on_click(on_click)
}

fn section_heading(icon: IconName, tone: Hsla, label: SharedString, cx: &App) -> Div {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(Icon::new(icon).xsmall().text_color(tone))
        .child(heading_xs(label, cx))
}

fn popover_section(cx: &App) -> Div {
    v_flex()
        .pt_2()
        .border_t_1()
        .border_color(UiColors::of(cx).hairline)
}

impl DealsSection {
    fn filter_switch(
        &self,
        ids: (&'static str, &'static str),
        icon: Icon,
        tone_checked: (Hsla, bool),
        label: SharedString,
        toggle: fn(&mut Self, &mut App),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let ((row_id, sw_id), (tone, checked)) = (ids, tone_checked);
        let halo = h_flex()
            .size(rems(1.45))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(tone.opacity(if checked { 0.18 } else { 0.11 }))
            .text_color(tone)
            .child(icon.xsmall());
        let sw = Switch::new(sw_id)
            .small()
            .checked(checked)
            .on_click(cx.listener(move |this, _, w, cx| {
                toggle(this, cx);
                this.apply_filter_change(w, cx);
            }));
        row_between()
            .id(row_id)
            .gap_3()
            .px_2p5()
            .py_1p5()
            .rounded_full()
            .bg(if checked {
                c.primary.opacity(0.08)
            } else {
                c.secondary.opacity(0.55)
            })
            .border_1()
            .border_color(if checked {
                c.primary.opacity(0.28)
            } else {
                c.hairline
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(halo)
                    .child(div().text_xs().font_medium().truncate().child(label)),
            )
            .child(div().debug_selector(move || sw_id.to_string()).child(sw))
            .into_any_element()
    }

    pub(super) fn render_scope_tabs(
        &self,
        counts: (usize, usize, usize),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let active_tab = self.scope_tab;
        let (free_n, wish_n, bundle_n) = counts;
        let tabs = [
            (
                DealsScopeTab::Sales,
                IconName::Tag,
                c.primary,
                t("manage.deals.tab.sales"),
                0,
                "deals-tab-sales",
            ),
            (
                DealsScopeTab::Free,
                IconName::Sparkles,
                c.success,
                t("manage.deals.tab.free"),
                free_n,
                "deals-tab-free",
            ),
            (
                DealsScopeTab::Wishlist,
                IconName::Heart,
                c.warning,
                t("manage.deals.tab.wishlist"),
                wish_n,
                "deals-tab-wishlist",
            ),
            (
                DealsScopeTab::Bundles,
                IconName::Package,
                c.info,
                t("manage.deals.tab.bundles"),
                bundle_n,
                "deals-tab-bundles",
            ),
        ];
        segmented_track(cx)
            .id("deals-scope-tabs")
            .max_w_full()
            .items_center()
            .flex_wrap()
            .children(
                tabs.into_iter()
                    .map(|(tab, icon, tone, label, count, sel_id)| {
                        let selected = tab == active_tab;
                        let hl_free = tab == DealsScopeTab::Free && !selected && count > 0;
                        let active_fg = legible(tone, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
                        let badge = (count > 0).then(|| {
                            div()
                                .px_1p5()
                                .rounded_full()
                                .text_xs()
                                .when(hl_free, |b| {
                                    b.bg(c.success.opacity(0.16))
                                        .border_1()
                                        .border_color(c.success.opacity(0.45))
                                        .text_color(c.success)
                                })
                                .when(!hl_free, |b| b.bg(tone.opacity(0.13)).text_color(active_fg))
                                .child(count.to_string())
                        });
                        segmented_pill(sel_id, selected, tone, cx)
                            .debug_selector(move || sel_id.into())
                            .px_3()
                            .min_h(rems(2.0))
                            .font_semibold()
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
                                tone.opacity(0.85)
                            }))
                            .child(label)
                            .children(badge)
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let trigger = popover_trigger_pill(
            "deals-sort-trigger",
            IconName::ArrowDownUp,
            Some(self.filters.sort.label()),
            self.filters.sort != DealSort::Featured,
            cx,
        )
        .min_h(rems(1.9))
        .px_3()
        .font_semibold()
        .debug_selector(|| "deals-sort-trigger".into());
        Popover::new("deals-sort-popover")
            .appearance(false)
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_, _, cx| {
                let popover = cx.entity().downgrade();
                let Some(e) = view.upgrade() else {
                    return div().into_any_element();
                };
                e.update(cx, |this, cx| {
                    let c = UiColors::of(cx);
                    let items = [
                        (DealSort::Featured, IconName::Flame, c.primary),
                        (DealSort::Discount, IconName::Tag, c.success),
                        (DealSort::LowestPrice, IconName::ArrowDown, c.info),
                        (DealSort::HighestPrice, IconName::ArrowUp, c.info),
                        (DealSort::TopRated, IconName::Star, c.warning),
                    ];
                    v_flex()
                        .popover_style(cx)
                        .rounded(cx.theme().radius_lg)
                        .p_2()
                        .w(rems(16.0))
                        .gap_1()
                        .children(items.into_iter().map(|(sort, icon, tone)| {
                            let popover = popover.clone();
                            sort_popover_row(
                                ElementId::Name(format!("deals-sort-opt-{}", sort.id()).into()),
                                icon,
                                tone,
                                sort.label(),
                                this.filters.sort == sort,
                                cx.listener(move |this, _, w, cx| {
                                    if this.filters.sort != sort {
                                        this.filters.sort = sort;
                                        this.apply_filter_change(w, cx);
                                    }
                                    if let Some(menu) = popover.upgrade() {
                                        menu.update(cx, |state, cx| state.dismiss(w, cx));
                                    }
                                }),
                                cx,
                            )
                            .debug_selector(move || format!("deals-sort-opt-{}", sort.id()))
                            .rounded_full()
                            .min_h(rems(2.0))
                        }))
                        .into_any_element()
                })
            })
            .into_any_element()
    }

    pub(super) fn render_active_chips(
        &self,
        region: &'static DealsRegion,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let primary = UiColors::of(cx).primary;
        let mut sorted_stores: Vec<String> = self.filters.selected_stores.iter().cloned().collect();
        sorted_stores.sort();
        let mut chips: Vec<AnyElement> = sorted_stores
            .into_iter()
            .map(|store_key| {
                let (label, rm_key) = (store_display_for_key(&store_key), store_key.clone());
                removable_chip(
                    ElementId::Name(format!("deals-chip-store-{store_key}").into()),
                    label,
                    primary,
                    cx.listener(move |this, _, w, cx| {
                        this.filters.selected_stores.remove(&rm_key);
                        this.apply_filter_change(w, cx);
                    }),
                    cx,
                )
                .into_any_element()
            })
            .collect();

        if let Some(amt) = price_step_to_major(self.filters.max_price_step, region) {
            chips.push(
                removable_chip(
                    "deals-chip-cap",
                    format_cap_label(amt, region.currency_code),
                    primary,
                    cx.listener(|this, _, w, cx| this.set_max_price_step(0, w, cx)),
                    cx,
                )
                .into_any_element(),
            );
        }
        struct BoolChip(bool, &'static str, SharedString, fn(&mut DealFilters));
        for BoolChip(on, id, label, clear) in [
            BoolChip(
                self.filters.historical_lows_only,
                "deals-chip-lows",
                t("manage.deals.filter.historical_lows"),
                |f| f.historical_lows_only = false,
            ),
            BoolChip(
                self.filters.include_full_price,
                "deals-chip-full-price",
                t("manage.deals.include_full_price"),
                |f| f.include_full_price = false,
            ),
            BoolChip(
                self.filters.proton_only,
                "deals-chip-proton",
                t("manage.deals.proton_only"),
                |f| f.proton_only = false,
            ),
            BoolChip(
                self.filters.include_dlcs,
                "deals-chip-dlc",
                t("manage.deals.including_dlcs"),
                |f| f.include_dlcs = false,
            ),
        ] {
            if on {
                chips.push(
                    removable_chip(
                        id,
                        label,
                        primary,
                        cx.listener(move |this, _, w, cx| {
                            clear(&mut this.filters);
                            this.apply_filter_change(w, cx);
                        }),
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        if !self.filters.hidden_stores.is_empty() {
            let n = self.filters.hidden_stores.len().to_string();
            chips.push(
                removable_chip(
                    "deals-chip-hidden",
                    t_args("manage.deals.hidden_stores_chip", &[("count", &n)]),
                    primary,
                    cx.listener(|this, _, w, cx| this.show_all_stores(w, cx)),
                    cx,
                )
                .into_any_element(),
            );
        }
        (!chips.is_empty()).then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(chips)
                .into_any_element()
        })
    }

    fn render_filters_body(
        &self,
        region: &'static DealsRegion,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let mid_step = PRICE_SLIDER_STEPS / 2;
        let cap_lbl = |step| {
            format_money_clean(
                price_step_to_major(step, region).unwrap_or(1),
                region.currency_code,
            )
            .into()
        };
        let marks: [(&'static str, u32, SharedString); 3] = [
            ("deals-slider-mark-any", 0, t("manage.deals.price_cap.any")),
            ("deals-slider-mark-mid", mid_step, cap_lbl(mid_step)),
            (
                "deals-slider-mark-max",
                PRICE_SLIDER_STEPS,
                cap_lbl(PRICE_SLIDER_STEPS),
            ),
        ];

        let reset_btn = (self.filters.active_count() > 0).then(|| {
            cap_btn_xs(
                "deals-pop-reset",
                CapsuleBtnVariant::Ghost,
                Some(IconName::RotateCcw),
                t("manage.deals.clear_filters"),
                cx.listener(|this, _, w, cx| {
                    this.clear_filters(w, cx);
                    this.show_all_stores(w, cx);
                }),
            )
        });
        let header = row_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon_halo(
                        IconName::SlidersHorizontal,
                        c.primary,
                        rems(1.5),
                        cx,
                    ))
                    .child(title_sm(t("manage.deals.filters_title"))),
            )
            .children(reset_btn);
        let region_row = row_between()
            .gap_2()
            .child(heading_xs(t("manage.deals.region.label"), cx))
            .child(capsule_select(
                &self.region_select,
                IconName::Globe,
                Some(rems(11.5)),
                window,
                cx,
            ));

        let active_badge = price_step_to_major(self.filters.max_price_step, region).map(|amt| {
            removable_chip(
                "deals-pop-cap-live",
                format_cap_label(amt, region.currency_code),
                c.primary,
                cx.listener(|this, _, w, cx| this.set_max_price_step(0, w, cx)),
                cx,
            )
            .h(rems(1.5))
            .px_2()
            .font_family(mono.clone())
        });
        let price_section = popover_section(cx)
            .gap_2()
            .child(
                row_between()
                    .gap_2()
                    .child(section_heading(
                        IconName::Tag,
                        c.primary,
                        t("manage.deals.price_cap.title"),
                        cx,
                    ))
                    .children(active_badge),
            )
            .child(
                surface_inset(cx)
                    .rounded(cx.theme().radius_lg)
                    .px_3()
                    .py_2()
                    .gap_1p5()
                    .child(Slider::new(&self.price_slider))
                    .child(row_between().text_xs().font_family(mono).children(
                        marks.into_iter().map(|(id, step, lbl)| {
                            div()
                                .id(id)
                                .cursor_pointer()
                                .text_color(if self.filters.max_price_step == step {
                                    c.primary
                                } else {
                                    c.muted
                                })
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.set_max_price_step(step, w, cx)
                                }))
                                .child(lbl)
                        }),
                    )),
            );

        let all_pill = tonal_pill_surface(
            "deals-pop-st-all",
            self.filters.selected_stores.is_empty(),
            c.primary,
            cx,
        )
        .child(Icon::new(IconName::Layers).xsmall())
        .child(t("manage.deals.stores_all"))
        .on_click(cx.listener(|this, _, w, cx| {
            if !this.filters.selected_stores.is_empty() {
                this.filters.selected_stores.clear();
                this.apply_filter_change(w, cx);
            }
        }));
        let stores_section = popover_section(cx)
            .gap_1p5()
            .child(section_heading(
                IconName::ShoppingBag,
                c.info,
                t("manage.deals.stores_official_title"),
                cx,
            ))
            .child(
                h_flex().flex_wrap().gap_1p5().child(all_pill).children(
                    self.cached
                        .available_stores
                        .iter()
                        .map(|(key, label, has_offers)| {
                            let selected = self.filters.selected_stores.contains(key);
                            let is_hidden = store_key_hidden(&self.filters.hidden_stores, key);
                            let brand_icon = store_chip_icon(key);
                            let has_brand = brand_icon.is_some();
                            let k_click = key.clone();
                            tonal_pill_surface(
                                ElementId::Name(format!("deals-pop-st-{key}").into()),
                                selected,
                                c.primary,
                                cx,
                            )
                            .when(is_hidden || (!has_offers && !selected), |el| {
                                el.opacity(0.45)
                            })
                            .when_some(brand_icon, |el, ic| el.child(ic))
                            .when(selected && !has_brand, |el| {
                                el.child(Icon::new(IconName::Check).xsmall())
                            })
                            .child(label.clone())
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    if !this.filters.selected_stores.remove(&k_click) {
                                        this.filters.selected_stores.insert(k_click.clone());
                                        if !this.scope_tab.is_deal_tab() {
                                            this.scope_tab = DealsScopeTab::Sales;
                                        }
                                    }
                                    this.apply_filter_change(w, cx);
                                },
                            ))
                        }),
                ),
            );

        let body = v_flex()
            .gap_2p5()
            .child(header)
            .child(region_row)
            .child(price_section)
            .child(stores_section)
            .child(self.render_filter_switches(cx));
        Self::filter_surface(body, window, cx)
    }

    fn render_filter_switches(&self, cx: &mut Context<Self>) -> Div {
        let c = UiColors::of(cx);
        popover_section(cx)
            .gap_1p5()
            .child(self.filter_switch(
                ("deals-pop-owned-row", "deals-pop-owned-sw"),
                Icon::new(IconName::CircleCheck),
                (c.success, self.filters.hide_owned),
                t("manage.deals.hide_owned"),
                |this, cx| {
                    this.filters.hide_owned = !this.filters.hide_owned;
                    let next = this.filters.hide_owned;
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| s.deals_hide_owned = next)
                    });
                },
                cx,
            ))
            .child(self.filter_switch(
                ("deals-pop-base-row", "deals-pop-base-sw"),
                Icon::new(IconName::Gamepad2),
                (c.primary, !self.filters.include_dlcs),
                t("manage.deals.base_games_only"),
                |this, _| this.filters.include_dlcs = !this.filters.include_dlcs,
                cx,
            ))
            .child(self.filter_switch(
                ("deals-pop-lows-row", "deals-pop-lows-sw"),
                Icon::new(IconName::TrendingDown),
                (c.warning, self.filters.historical_lows_only),
                t("manage.deals.filter.historical_lows"),
                |this, _| this.filters.historical_lows_only = !this.filters.historical_lows_only,
                cx,
            ))
            .child(self.filter_switch(
                ("deals-pop-full-price-row", "deals-pop-full-price-sw"),
                Icon::new(IconName::ShoppingBag),
                (c.info, self.filters.include_full_price),
                t("manage.deals.include_full_price"),
                |this, _| this.filters.include_full_price = !this.filters.include_full_price,
                cx,
            ))
            .child(self.filter_switch(
                ("deals-pop-proton-row", "deals-pop-proton-sw"),
                Icon::empty().data(PROTONDB_SVG),
                (c.warning, self.filters.proton_only),
                t("manage.deals.proton_only"),
                |this, _| this.filters.proton_only = !this.filters.proton_only,
                cx,
            ))
    }

    fn filter_surface(body: Div, window: &Window, cx: &App) -> AnyElement {
        let size = irori_ui::style::visible_size(window);
        let rem = window.rem_size();
        div()
            .popover_style(cx)
            .rounded(cx.theme().radius_lg)
            .p_3()
            .w((rem * 26.).min(size.width - rem * 2.))
            .child(irori_ui::style::max_h_scroll(
                "deals-filter-scroll",
                (size.height - rem * 10.).max(rem * 10.),
                body,
            ))
            .into_any_element()
    }

    pub(super) fn render_filters_popover(
        &self,
        region: &'static DealsRegion,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let active_count = self.filters.active_count();
        let trigger_label = if active_count > 0 {
            t_args(
                "manage.deals.more_filters_active",
                &[("count", &active_count.to_string())],
            )
        } else {
            t("manage.deals.filters_btn")
        };
        let trigger = popover_trigger_pill(
            "deals-stores-menu",
            IconName::SlidersHorizontal,
            Some(trigger_label),
            active_count > 0,
            cx,
        )
        .min_h(rems(1.9))
        .px_3()
        .font_semibold()
        .debug_selector(|| "deals-stores-menu".into());
        Popover::new("deals-filters-popover")
            .appearance(false)
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_, window, cx| {
                view.upgrade()
                    .map(|e| e.update(cx, |this, cx| this.render_filters_body(region, window, cx)))
                    .unwrap_or_else(|| div().into_any_element())
            })
            .into_any_element()
    }
}
