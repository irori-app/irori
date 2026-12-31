//! Responsive price comparison dialog
//! showing official store offers, copyable coupons, native GPUI 12-month price
//! history chart, unified Wishlist toggle, and inline Price Alert editor.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, ElementId, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion, format_money};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalBodyFn, ModalFooterFn, ModalShellSpec, Pill, PillTone,
    close_modal_button, modal_footer, open_modal_shell, pill_div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{hover_wash, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{
    cap_btn, capsule_input, muted_xs, notify_info, row_between, tonal_pill_surface, wrapped_tooltip,
};

use super::comparison_chart::render_price_history_chart;
use super::sections::{cover_art_el, mono_xs, render_steam_review_badge};
use super::{
    DealsSection, discount_percent, display_money, is_deal_owned, is_full_price_offer,
    open_deal_url, open_external_url, product_cover_url, store_label, wishlist_entry_for_product,
};

fn render_coupon_pill(
    id: impl Into<ElementId>,
    code: String,
    label: SharedString,
    stop_propagation: bool,
    cx: &App,
) -> AnyElement {
    pill_div(label, PillTone::Warning, Some(IconName::Copy), false, cx)
        .id(id)
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            if stop_propagation {
                cx.stop_propagation();
            }
            cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
            notify_info(
                t_args("manage.deals.coupon_copied", &[("code", &code)]),
                w,
                cx,
            );
        })
        .into_any_element()
}

fn panel_action_pill(
    id: &'static str,
    active_tone: (bool, Hsla),
    icon: IconName,
    label: Option<SharedString>,
    tip: SharedString,
    cx: &App,
) -> Stateful<Div> {
    tonal_pill_surface(id, active_tone.0, active_tone.1, cx)
        .min_h(rems(2.0))
        .px_3()
        .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
        .child(Icon::new(icon).xsmall())
        .when_some(label, |el, lbl| el.child(lbl))
}

enum OfferRowMode {
    Best,
    DiscountedAlt(usize),
    FullPriceAlt(usize),
}

fn store_identity(o: &CatalogProduct, muted: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let name = store_label(o.store, o.store_name.as_deref());
    let key = super::deal_store_key(o.store, o.store_name.as_deref());
    let mark = h_flex()
        .size(rems(1.65))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.fg.opacity(if muted { 0.05 } else { 0.07 }))
        .text_color(if muted { c.muted } else { c.fg });
    let mark = match super::controls::store_chip_icon(&key) {
        Some(icon) => mark.child(icon),
        None => mark
            .text_xs()
            .font_bold()
            .child(name.chars().take(1).collect::<String>().to_uppercase()),
    };
    let label = div().min_w_0().text_sm().truncate().child(name);
    let label = if muted {
        label.font_medium().text_color(c.muted)
    } else {
        label.font_semibold()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(mark)
        .child(label)
}

fn render_offer_row(
    o: &CatalogProduct,
    eff_steam_id: Option<&str>,
    mode: OfferRowMode,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
    let disc = discount_percent(o);
    let (store, url) = (o.store, o.store_link.clone());
    let sid = o
        .steam_app_id
        .clone()
        .or_else(|| eff_steam_id.map(str::to_string));
    let base = row_between().gap_2().px_3();

    match mode {
        OfferRowMode::Best => {
            let primary_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
            let mut buy = cap_btn(
                "deals-buy-best",
                CapsuleBtnVariant::Primary,
                Some(IconName::ExternalLink),
                t("manage.deals.buy_btn"),
                move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx),
            );
            buy.debug_id = Some("deals-buy-best".into());
            let base_txt = (disc > 0 && (!o.price.base.is_empty() || o.price.base_money.is_some()))
                .then(|| display_money(o.price.base_money.as_ref(), &o.price.base))
                .filter(|s| !s.is_empty());
            let price_group = h_flex()
                .gap_1p5()
                .items_baseline()
                .flex_wrap()
                .when_some(base_txt, |r, b| {
                    r.child(mono_xs(b, cx).line_through().text_color(c.muted))
                })
                .child(
                    div()
                        .text_lg()
                        .font_bold()
                        .text_color(primary_fg)
                        .child(price),
                )
                .when(disc > 0, |r| {
                    let tone = if o.is_historical_low {
                        PillTone::Warning
                    } else {
                        PillTone::Success
                    };
                    r.child(Pill::tonal(
                        t_args("manage.deals.discount", &[("percent", &disc.to_string())]),
                        tone,
                    ))
                })
                .when(is_full_price_offer(o), |r| {
                    r.child(
                        muted_xs(t("manage.deals.wishlist.regular_price"), cx)
                            .debug_selector(|| "deals-best-regular-price".into()),
                    )
                });
            let offer = v_flex()
                .gap_2()
                .p_3()
                .rounded(cx.theme().radius_lg)
                .bg(c.primary.opacity(0.09))
                .border_1()
                .border_color(c.primary.opacity(0.32));
            let identity = store_identity(o, false, cx);
            let action = row_between().gap_2().flex_wrap();
            if let Some(code) = o.voucher.as_ref().filter(|s| !s.is_empty()) {
                let coupon = render_coupon_pill(
                    "deals-best-coupon",
                    code.clone(),
                    t_args("manage.deals.coupon_label", &[("code", code)]),
                    false,
                    cx,
                );
                offer
                    .child(row_between().gap_2().child(identity).child(price_group))
                    .child(action.child(coupon).child(buy))
            } else {
                offer
                    .child(identity)
                    .child(action.child(price_group).child(buy))
            }
            .into_any_element()
        }
        OfferRowMode::DiscountedAlt(ix) => {
            let hover = hover_wash(cx);
            let tone = if o.is_historical_low {
                PillTone::Warning
            } else {
                PillTone::Success
            };
            base.id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                .debug_selector(move || format!("deals-alt-offer-{ix}"))
                .py_1p5()
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx))
                .child(store_identity(o, false, cx))
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .flex_shrink_0()
                        .when_some(o.voucher.as_ref(), |r, code| {
                            r.child(render_coupon_pill(
                                ElementId::Name(format!("deals-alt-coupon-{ix}").into()),
                                code.clone(),
                                code.clone().into(),
                                true,
                                cx,
                            ))
                        })
                        .when(disc > 0, |r| {
                            r.child(
                                pill_div(
                                    t_args(
                                        "manage.deals.discount",
                                        &[("percent", &disc.to_string())],
                                    ),
                                    tone,
                                    None,
                                    false,
                                    cx,
                                )
                                .debug_selector(move || format!("deals-alt-discount-{ix}")),
                            )
                        })
                        .child(mono_xs(price, cx).font_bold())
                        .child(
                            Icon::new(IconName::ExternalLink)
                                .xsmall()
                                .text_color(c.muted),
                        ),
                )
                .into_any_element()
        }
        OfferRowMode::FullPriceAlt(ix) => {
            let hover = hover_wash(cx);
            base.id(ElementId::Name(
                format!("deals-full-price-offer-{ix}").into(),
            ))
            .debug_selector(move || format!("deals-full-price-offer-{ix}"))
            .py_1p5()
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx))
            .child(store_identity(o, true, cx))
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .child(mono_xs(price, cx).text_color(c.muted))
                    .child(
                        Icon::new(IconName::ExternalLink)
                            .xsmall()
                            .text_color(c.muted.opacity(0.7)),
                    ),
            )
            .into_any_element()
        }
    }
}

impl DealsSection {
    fn render_panel_hero(
        p: &CatalogProduct,
        is_owned: bool,
        proton_badge: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let height =
            (irori_ui::style::visible_size(window).height / window.rem_size() * 0.16).clamp(5., 9.);
        let url = product_cover_url(p);
        let art = div()
            .relative()
            .w_full()
            .h(rems(height))
            .flex_shrink_0()
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .bg(c.secondary)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(cover_art_el(
                        url,
                        (28., 960),
                        (IconName::Tag, c.primary, 1.8),
                        window,
                        cx,
                    )),
            )
            .child(crate::common::scrim_overlay(
                180.,
                gpui_kit::black().opacity(0.02),
                gpui_kit::black().opacity(0.94),
                1.,
            ))
            .child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_3()
                    .right_3()
                    .text_lg()
                    .font_bold()
                    .text_color(gpui_kit::white())
                    .line_clamp(2)
                    .child(p.title.clone()),
            );
        let discount = super::discount_percent(p);
        let signals = h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .when(is_owned, |row| {
                row.child(
                    pill_div(
                        t("manage.deals.owned"),
                        PillTone::Success,
                        Some(IconName::CircleCheck),
                        false,
                        cx,
                    )
                    .debug_selector(|| "deals-panel-owned".into()),
                )
            })
            .when(discount > 0, |row| {
                row.child(Pill::tonal(
                    t_args(
                        "manage.deals.discount",
                        &[("percent", &discount.to_string())],
                    ),
                    PillTone::Success,
                ))
            })
            .when_some(p.steam_review_pct, |row, pct| {
                row.child(render_steam_review_badge(pct, cx))
            })
            .children(proton_badge)
            .when(p.is_historical_low, |row| {
                row.child(
                    Pill::tonal(t("manage.deals.historical_low"), PillTone::Warning)
                        .icon(IconName::TrendingDown),
                )
            });
        v_flex()
            .gap_2()
            .child(art)
            .child(signals)
            .into_any_element()
    }

    fn render_alert_editor(
        &self,
        p: &CatalogProduct,
        eff_steam_id: Option<&str>,
        wishlist_key: Option<String>,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (p_save, sid_save) = (p.clone(), eff_steam_id.map(str::to_string));
        let save_btn = cap_btn(
            "deals-alert-save",
            CapsuleBtnVariant::Primary,
            None,
            t("manage.deals.alert.save"),
            cx.listener(move |this, _, w, cx| {
                this.save_price_alert(&p_save, sid_save.as_deref(), region, w, cx);
            }),
        );
        let remove_btn = wishlist_key.map(|key| CapsuleBtn {
            size: Size::XSmall,
            icon: Some(IconName::Close),
            on_click: Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.remove_price_alert(&key, w, cx);
            }))),
            ..CapsuleBtn::new("deals-alert-remove".into(), CapsuleBtnVariant::Ghost)
        });
        surface_inset(cx)
            .rounded(cx.theme().radius_lg)
            .p_3()
            .gap_2()
            .border_color(c.info.opacity(0.48))
            .child(div().text_xs().font_semibold().child(t_args(
                "manage.deals.alert.target_label",
                &[("currency", region.currency_code)],
            )))
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(capsule_input(
                        &self.alert_input,
                        None,
                        true,
                        false,
                        window,
                        cx,
                    )))
                    .child(save_btn)
                    .children(remove_btn),
            )
            .child(
                row_between()
                    .gap_2()
                    .child(muted_xs(t("manage.deals.alert.on_low"), cx))
                    .child(
                        Switch::new("deals-alert-low-sw")
                            .small()
                            .checked(self.alert_on_low)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.alert_on_low = !this.alert_on_low;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_full_price_toggle(
        &self,
        full_price_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sw = Switch::new("deals-panel-full-price-sw")
            .small()
            .checked(self.filters.include_full_price)
            .on_click(cx.listener(|this, _, w, cx| {
                this.filters.include_full_price = !this.filters.include_full_price;
                this.apply_filter_change(w, cx);
            }));
        row_between()
            .id("deals-panel-full-price-row")
            .gap_2()
            .px_3()
            .py_1p5()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .min_w_0()
                    .child(muted_xs(t("manage.deals.include_full_price"), cx).truncate())
                    .child(Pill::neutral(full_price_count.to_string().into())),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .debug_selector(|| "deals-panel-full-price-sw".into())
                    .child(sw),
            )
            .into_any_element()
    }

    fn render_alternatives_panel(
        &self,
        secondary_discounted: &[&CatalogProduct],
        full_price_offers: &[&CatalogProduct],
        show_full_price: bool,
        show_toggle: bool,
        eff_steam_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let visible_count = secondary_discounted.len()
            + if show_full_price {
                full_price_offers.len()
            } else {
                0
            };
        let has_discounted = !secondary_discounted.is_empty();
        v_flex()
            .p_1()
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .bg(c.secondary.opacity(0.48))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted)
                    .child(Icon::new(IconName::ShoppingBag).xsmall())
                    .child(t("manage.deals.stores_official_title"))
                    .child(Pill::neutral(visible_count.to_string().into())),
            )
            .children(secondary_discounted.iter().enumerate().map(|(ix, o)| {
                render_offer_row(o, eff_steam_id, OfferRowMode::DiscountedAlt(ix), cx)
            }))
            .when(show_toggle && !full_price_offers.is_empty(), |el| {
                el.child(
                    div()
                        .when(has_discounted, |d| {
                            d.mt_1().pt_1().border_t_1().border_color(c.hairline)
                        })
                        .child(self.render_full_price_toggle(full_price_offers.len(), cx)),
                )
            })
            .when(show_full_price && !full_price_offers.is_empty(), |el| {
                el.child(
                    div()
                        .debug_selector(|| "deals-regular-price-header".into())
                        .px_3()
                        .pt_1p5()
                        .pb_1()
                        .when(has_discounted && !show_toggle, |d| {
                            d.mt_1().border_t_1().border_color(c.hairline)
                        })
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted)
                        .child(t("manage.deals.wishlist.regular_price")),
                )
                .children(full_price_offers.iter().enumerate().map(|(ix, o)| {
                    render_offer_row(o, eff_steam_id, OfferRowMode::FullPriceAlt(ix), cx)
                }))
            })
            .into_any_element()
    }

    pub(super) fn render_comparison_panel(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        hover: Rc<Cell<Option<usize>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let alt_slice = self
            .alt_offers
            .get(&p.id)
            .map(Vec::as_slice)
            .filter(|v| !v.is_empty());
        let best_offer = alt_slice.and_then(|s| s.first()).unwrap_or(p);
        let secondary_all = alt_slice.and_then(|s| s.get(1..)).unwrap_or(&[]);
        let secondary_discounted: Vec<&CatalogProduct> = secondary_all
            .iter()
            .filter(|o| !is_full_price_offer(o))
            .collect();
        let full_price_offers: Vec<&CatalogProduct> = secondary_all
            .iter()
            .filter(|o| is_full_price_offer(o))
            .collect();
        let best_is_full_price = is_full_price_offer(best_offer);
        let show_full_price = self.filters.include_full_price || best_is_full_price;
        let show_toggle = !best_is_full_price && !full_price_offers.is_empty();
        let has_alternatives_panel =
            !secondary_discounted.is_empty() || (show_full_price && !full_price_offers.is_empty());
        let chart_currency = best_offer
            .price
            .final_money
            .as_ref()
            .map(|m| m.currency.as_str())
            .filter(|cur| !cur.is_empty())
            .unwrap_or(region.currency_code);

        let is_owned = is_deal_owned(p, &self.owned);
        let (eff_steam_id, proton_badge) = self.deal_proton_info(p, cx);
        let chart_el = {
            let cache = self.cache.read(cx);
            let history = p
                .itad_id
                .as_deref()
                .and_then(|id| cache.history.get(id))
                .or_else(|| {
                    eff_steam_id
                        .as_deref()
                        .and_then(|id| cache.history.get(&format!("steam:{id}")))
                })
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            render_price_history_chart(history, chart_currency, p.is_historical_low, hover, cx)
        };

        let wish_entry = self.wishlist_entry_for(p, eff_steam_id.as_deref(), cx);
        let in_wishlist = wish_entry.is_some();
        let active_alert = wish_entry.as_ref().and_then(|e| e.alert.clone());
        let wishlist_key = wish_entry.map(|e| e.key);
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let itad_url = discounts::itad_search_url(&p.title);

        let alert_label = active_alert.as_ref().map(|a| match a.target_cents {
            Some(cents) => {
                let cur = if a.currency.is_empty() {
                    region.currency_code
                } else {
                    a.currency.as_str()
                };
                format_money(cents as f64 / 100.0, cur).into()
            }
            None => t("manage.deals.alert.active_low"),
        });
        let alert_active = active_alert.is_some();
        let (p_wish, sid_wish) = (p.clone(), eff_steam_id.clone());

        let header = h_flex()
            .flex_wrap()
            .gap_1p5()
            .items_center()
            .flex_shrink_0()
            .child(
                panel_action_pill(
                    "deals-panel-alert",
                    (alert_active || self.editing_alert, c.info),
                    IconName::Bell,
                    Some(alert_label.unwrap_or_else(|| t("manage.deals.alert.button"))),
                    t("manage.deals.alert.button"),
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_alert_editor(active_alert.as_ref(), w, cx);
                })),
            )
            .child(
                panel_action_pill(
                    "deals-panel-wishlist",
                    (in_wishlist, c.warning),
                    IconName::Heart,
                    Some(t("manage.deals.wishlist.button")),
                    t("manage.deals.wishlist.button"),
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.toggle_wishlist_entry(
                        wishlist_entry_for_product(&p_wish, sid_wish.as_deref()),
                        w,
                        cx,
                    );
                })),
            );
        let best = render_offer_row(best_offer, eff_steam_id.as_deref(), OfferRowMode::Best, cx);
        let inline_toggle = (!has_alternatives_panel && show_toggle).then(|| {
            surface_inset(cx)
                .rounded(cx.theme().radius_lg)
                .p_0p5()
                .child(self.render_full_price_toggle(full_price_offers.len(), cx))
        });
        let alternatives = has_alternatives_panel.then(|| {
            self.render_alternatives_panel(
                &secondary_discounted,
                &full_price_offers,
                show_full_price,
                show_toggle,
                eff_steam_id.as_deref(),
                cx,
            )
        });
        let history_el = chart_el.unwrap_or_else(|| {
            surface_inset(cx)
                .id("deals-itad-history-fallback")
                .px_3()
                .py_2()
                .cursor_pointer()
                .hover(move |s| s.bg(hover).border_color(c.primary.opacity(0.45)))
                .on_click(move |_, _, cx| open_external_url(&itad_url, cx))
                .child(
                    row_between()
                        .gap_2()
                        .text_xs()
                        .text_color(c.muted)
                        .child(t("manage.deals.chart.open_itad"))
                        .child(Icon::new(IconName::ExternalLink).xsmall()),
                )
                .into_any_element()
        });

        let summary = v_flex()
            .gap_2p5()
            .child(Self::render_panel_hero(
                p,
                is_owned,
                proton_badge,
                window,
                cx,
            ))
            .child(header)
            .child(best)
            .children(inline_toggle)
            .children(self.editing_alert.then(|| {
                self.render_alert_editor(
                    p,
                    eff_steam_id.as_deref(),
                    wishlist_key,
                    region,
                    window,
                    cx,
                )
            }))
            .child(history_el);
        let split = alternatives.is_some()
            && irori_ui::style::visible_size(window).width / window.rem_size() >= 50.;
        let panel = if split {
            h_flex()
                .items_start()
                .gap_4()
                .child(summary.flex_1().min_w_0())
                .children(alternatives.map(|el| div().flex_1().min_w_0().child(el)))
        } else {
            v_flex().gap_2().child(summary).children(alternatives)
        };
        panel
            .id("deals-comparison-panel")
            .w_full()
            .into_any_element()
    }

    pub(super) fn open_compact_comparison_dialog(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, product) = (cx.entity().downgrade(), p.clone());
        let chart_hover = Rc::new(Cell::new(None));
        let body: ModalBodyFn = Rc::new(move |window, cx| {
            view.upgrade()
                .map(|e| {
                    e.update(cx, |this, cx| {
                        this.render_comparison_panel(
                            &product,
                            region,
                            chart_hover.clone(),
                            window,
                            cx,
                        )
                    })
                })
                .unwrap_or_else(|| div().into_any_element())
        });
        let footer: ModalFooterFn = Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "deals-compact-close",
                    t("manage.deals.close"),
                )],
                cx,
            )
        });
        let wide_modal = self.alt_offers.get(&p.id).is_some_and(|offers| {
            let best_full = offers.first().is_some_and(is_full_price_offer);
            let rest = offers.get(1..).unwrap_or(&[]);
            rest.iter().any(|o| !is_full_price_offer(o))
                || ((self.filters.include_full_price || best_full) && !rest.is_empty())
        });
        let spec = ModalShellSpec {
            scroll: Some(("deals-compact-scroll".into(), 52.0)),
            ..ModalShellSpec::new(
                t("manage.deals.panel.title"),
                if wide_modal { 56. } else { 32. },
            )
        };
        open_modal_shell(spec, body, Some(footer), window, cx);
    }
}

#[cfg(test)]
mod tests;
