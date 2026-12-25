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
    AnyElement, App, Bounds, ClipboardItem, Context, Corners, Div, ElementId, Hsla,
    InteractiveElement as _, IntoElement as _, ParentElement as _, PathBuilder, Pixels,
    SharedString, Size as GpuiSize, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, fill, point, px, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion, PriceHistoryPoint, format_money};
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

use super::sections::{cover_art_el, mono_xs, render_steam_review_badge};
use super::{
    DealsSection, display_money, open_deal_url, open_external_url, product_cover_url, store_label,
    wishlist_entry_for_product,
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

const CHART_PAD: f32 = 5.;

fn nearest_month(x: f32, width: f32, count: usize) -> Option<usize> {
    if count < 2 || width <= 2. * CHART_PAD {
        return None;
    }
    let t = ((x - CHART_PAD) / (width - 2. * CHART_PAD)).clamp(0., 1.);
    Some((t * (count - 1) as f32).round() as usize)
}

fn paint_chart(
    bounds: Bounds<Pixels>,
    values: &[u64],
    hovered: Option<usize>,
    (min_cents, max_cents): (u64, u64),
    c: UiColors,
    window: &mut Window,
) {
    let (w, h): (f32, f32) = (bounds.size.width.into(), bounds.size.height.into());
    if w <= 8.0 || h <= 8.0 || values.len() < 2 {
        return;
    }
    let (x0, y0): (f32, f32) = (bounds.origin.x.into(), bounds.origin.y.into());
    let (pad_x, pad_y) = (CHART_PAD, 8.0_f32);
    let (inner_w, inner_h) = ((w - pad_x * 2.0).max(1.0), (h - pad_y * 2.0).max(1.0));
    let span = max_cents.saturating_sub(min_cents).max(1) as f32;

    for (y, dashed, color) in [
        (y0 + h * 0.25, false, c.border.opacity(0.55)),
        (y0 + h * 0.6, false, c.border.opacity(0.55)),
        (y0 + pad_y + inner_h, true, c.success.opacity(0.5)),
    ] {
        let mut pb = PathBuilder::stroke(px(1.0));
        if dashed {
            pb = pb.dash_array(&[px(4.0), px(4.0)]);
        }
        pb.move_to(point(px(x0), px(y)));
        pb.line_to(point(px(x0 + w), px(y)));
        if let Ok(path) = pb.build() {
            window.paint_path(path, color);
        }
    }

    let coords: Vec<(f32, f32)> = values
        .iter()
        .enumerate()
        .map(|(i, &cents)| {
            let t = i as f32 / (values.len() - 1) as f32;
            let norm = (cents.saturating_sub(min_cents) as f32 / span).clamp(0.0, 1.0);
            (
                x0 + pad_x + t * inner_w,
                y0 + pad_y + (1.0 - norm) * inner_h,
            )
        })
        .collect();

    if let (Some(&(fx, fy)), Some(&(lx, ly))) = (coords.first(), coords.last()) {
        let (mut area, mut line) = (PathBuilder::fill(), PathBuilder::stroke(px(2.0)));
        area.move_to(point(px(fx), px(fy)));
        line.move_to(point(px(fx), px(fy)));
        for &(cx_p, cy_p) in coords.get(1..).unwrap_or(&[]) {
            area.line_to(point(px(cx_p), px(cy_p)));
            line.line_to(point(px(cx_p), px(cy_p)));
        }
        area.line_to(point(px(lx), px(y0 + h)));
        area.line_to(point(px(fx), px(y0 + h)));
        area.close();
        if let Ok(path) = area.build() {
            window.paint_path(path, c.primary.opacity(0.22));
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, c.primary);
        }
        let active = hovered.and_then(|i| coords.get(i));
        let &(lx, ly) = active.unwrap_or(&(lx, ly));
        if active.is_some() {
            window.paint_quad(fill(
                Bounds::new(point(px(lx), px(y0)), GpuiSize::new(px(1.), px(h))),
                c.primary.opacity(0.55),
            ));
        }
        for (r, color) in [(4.5_f32, c.bg), (3.2_f32, c.primary)] {
            let b = Bounds::new(
                point(px(lx - r), px(ly - r)),
                GpuiSize::new(px(r * 2.), px(r * 2.)),
            );
            window.paint_quad(fill(b, color).corner_radii(Corners::all(px(r))));
        }
    }
}

fn render_price_history_chart(
    points: &[PriceHistoryPoint],
    currency: &str,
    is_at_low_now: bool,
    hover: Rc<Cell<Option<usize>>>,
    cx: &App,
) -> Option<AnyElement> {
    if points.len() < 2 {
        return None;
    }
    let min_cents = points.iter().map(|p| p.price_cents).min()?;
    let max_cents = points.iter().map(|p| p.price_cents).max()?;
    let cur_cents = points.last().map_or(min_cents, |p| p.price_cents);
    let (min_lbl, cur_lbl) = (
        format_money(min_cents as f64 / 100.0, currency),
        format_money(cur_cents as f64 / 100.0, currency),
    );
    let c = UiColors::of(cx);
    let values: Vec<u64> = points.iter().map(|p| p.price_cents).collect();
    let step = (points.len() / 5).max(1);
    let mut months: Vec<String> = (0..points.len())
        .step_by(step)
        .filter_map(|i| points.get(i).map(|p| p.month.clone()))
        .collect();
    if let Some(last) = points.last()
        && months.last().map(String::as_str) != Some(last.month.as_str())
    {
        months.push(last.month.clone());
    }
    let low_caption = if is_at_low_now {
        t_args("manage.deals.chart.low_today", &[("price", &min_lbl)])
    } else {
        t_args("manage.deals.chart.low_value", &[("price", &min_lbl)])
    };
    let count = points.len();
    let selected = hover.get().filter(|&i| i < count);
    let focused = selected.and_then(|i| points.get(i));
    let caption = focused.map_or(low_caption, |p| format!("{} {}", p.month, p.year).into());
    let price = focused.map_or(cur_lbl, |p| {
        format_money(p.price_cents as f64 / 100., currency)
    });
    let rect = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let hit = rect.clone();
    let on_move = hover.clone();
    let chart_canvas = div()
        .id("deals-chart")
        .debug_selector(|| "deals-chart".into())
        .w_full()
        .h(rems(4.2))
        .on_mouse_move(move |event, window, _| {
            let bounds = hit.get();
            let index = nearest_month(
                (event.position.x - bounds.origin.x).into(),
                bounds.size.width.into(),
                count,
            );
            if on_move.replace(index) != index {
                window.refresh();
            }
        })
        .on_hover(move |inside, window, _| {
            if !*inside && hover.take().is_some() {
                window.refresh();
            }
        })
        .child(
            canvas(
                move |bounds, _, _| rect.set(bounds),
                move |bounds, _, w, _| {
                    paint_chart(bounds, &values, selected, (min_cents, max_cents), c, w)
                },
            )
            .size_full(),
        );
    Some(
        surface_inset(cx)
            .rounded(cx.theme().radius_lg)
            .p_3()
            .gap_2()
            .child(
                row_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.success)
                            .truncate()
                            .when_some(focused, |el, p| {
                                el.debug_selector(|| {
                                    format!("chart-sample-{}-{}-{}", p.month, p.year, p.price_cents)
                                })
                            })
                            .child(caption),
                    )
                    .when(selected.is_some() || min_cents != cur_cents, |row| {
                        row.child(
                            mono_xs(price, cx)
                                .font_bold()
                                .text_color(c.primary)
                                .flex_shrink_0(),
                        )
                    }),
            )
            .child(chart_canvas)
            .child(
                h_flex().w_full().justify_between().children(
                    months
                        .into_iter()
                        .map(|m| mono_xs(m, cx).text_color(c.muted)),
                ),
            )
            .into_any_element(),
    )
}

fn store_identity(o: &CatalogProduct, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let name = store_label(o.store, o.store_name.as_deref());
    let key = super::deal_store_key(o.store, o.store_name.as_deref());
    let mark = h_flex()
        .size(rems(1.65))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c.fg.opacity(0.07))
        .text_color(c.fg);
    let mark = match super::controls::store_chip_icon(&key) {
        Some(icon) => mark.child(icon),
        None => mark
            .text_xs()
            .font_bold()
            .child(name.chars().take(1).collect::<String>().to_uppercase()),
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(mark)
        .child(
            div()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .truncate()
                .child(name),
        )
}

fn render_offer_row(
    o: &CatalogProduct,
    eff_steam_id: Option<&str>,
    alt_ix: Option<usize>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
    let (store, url) = (o.store, o.store_link.clone());
    let sid = o
        .steam_app_id
        .clone()
        .or_else(|| eff_steam_id.map(str::to_string));
    let base = row_between().gap_2().px_3();

    match alt_ix {
        None => {
            let primary_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
            let mut buy = cap_btn(
                "deals-buy-best",
                CapsuleBtnVariant::Primary,
                Some(IconName::ExternalLink),
                t("manage.deals.buy_btn"),
                move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx),
            );
            buy.debug_id = Some("deals-buy-best".into());
            let price = div()
                .text_lg()
                .font_bold()
                .text_color(primary_fg)
                .child(price);
            let offer = v_flex()
                .gap_2()
                .p_3()
                .rounded(cx.theme().radius_lg)
                .bg(c.primary.opacity(0.09))
                .border_1()
                .border_color(c.primary.opacity(0.32));
            let identity = store_identity(o, cx);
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
                    .child(row_between().gap_2().child(identity).child(price))
                    .child(action.child(coupon).child(buy))
            } else {
                offer.child(identity).child(action.child(price).child(buy))
            }
            .into_any_element()
        }
        Some(ix) => {
            let hover = hover_wash(cx);
            base.id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                .debug_selector(move || format!("deals-alt-offer-{ix}"))
                .py_1p5()
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx))
                .child(store_identity(o, cx))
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
                        .child(mono_xs(price, cx).font_bold())
                        .child(
                            Icon::new(IconName::ExternalLink)
                                .xsmall()
                                .text_color(c.muted),
                        ),
                )
                .into_any_element()
        }
    }
}

impl DealsSection {
    fn render_panel_hero(
        p: &CatalogProduct,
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
        let secondary_offers = alt_slice.and_then(|s| s.get(1..)).unwrap_or(&[]);
        let chart_currency = best_offer
            .price
            .final_money
            .as_ref()
            .map(|m| m.currency.as_str())
            .filter(|cur| !cur.is_empty())
            .unwrap_or(region.currency_code);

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
        let best = render_offer_row(best_offer, eff_steam_id.as_deref(), None, cx);
        let alternatives = v_flex()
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
                    .child(Pill::neutral(secondary_offers.len().to_string().into())),
            )
            .children(
                secondary_offers
                    .iter()
                    .enumerate()
                    .map(|(ix, o)| render_offer_row(o, eff_steam_id.as_deref(), Some(ix), cx)),
            );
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
            .child(Self::render_panel_hero(p, proton_badge, window, cx))
            .child(header)
            .child(best)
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
        let split = !secondary_offers.is_empty()
            && irori_ui::style::visible_size(window).width / window.rem_size() >= 50.;
        let panel = if split {
            h_flex()
                .items_start()
                .gap_4()
                .child(summary.flex_1().min_w_0())
                .child(alternatives.flex_1().min_w_0())
        } else {
            v_flex()
                .gap_2()
                .child(summary)
                .when(!secondary_offers.is_empty(), |el| el.child(alternatives))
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
        let spec = ModalShellSpec {
            scroll: Some(("deals-compact-scroll".into(), 52.0)),
            ..ModalShellSpec::new(
                t("manage.deals.panel.title"),
                if self
                    .alt_offers
                    .get(&p.id)
                    .is_some_and(|offers| offers.len() > 1)
                {
                    56.
                } else {
                    32.
                },
            )
        };
        open_modal_shell(spec, body, Some(footer), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_tests::{draw, open_root_window};
    use gpui_kit::{Modifiers, TestAppContext};

    #[gpui_kit::test]
    fn deals_chart_mouse_tracks_period_and_resets_on_exit(cx: &mut TestAppContext) {
        crate::ui_tests::setup(cx);
        let _guard = crate::ui_tests::write_settings_lock();
        cx.update(|cx| {
            let product = CatalogProduct {
                id: "chart-game".into(),
                title: "Test".into(),
                steam_app_id: Some("123".into()),
                store: irori_extras::discounts::DealStore::Steam,
                price: irori_extras::discounts::CatalogPrice {
                    r#final: "$12".into(),
                    base: "$24".into(),
                    discount: "-50%".into(),
                    ..Default::default()
                },
                ..Default::default()
            };
            super::super::seed_deals_cache_for_test(vec![], vec![product], cx);
            super::super::cache(cx).update(cx, |cache, _| {
                cache.history.insert(
                    "steam:123".into(),
                    ["Jan", "Feb", "Mar"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, m)| PriceHistoryPoint {
                            month: m.into(),
                            year: 2026,
                            price_cents: 1200 + i as u64 * 125,
                        })
                        .collect(),
                );
            });
        });
        let (mut vcx, _view) = open_root_window(cx, 1440., 900., DealsSection::new);
        let tile = vcx.debug_bounds("deal-grid-art-chart-game").unwrap();
        vcx.simulate_click(tile.center(), Modifiers::none());
        draw(&mut vcx);
        let bounds = vcx.debug_bounds("deals-chart").unwrap();
        vcx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
        draw(&mut vcx);
        assert!(vcx.debug_bounds("chart-sample-Feb-2026-1325").is_some());
        vcx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
        draw(&mut vcx);
        assert!(vcx.debug_bounds("chart-sample-Feb-2026-1325").is_none());
    }

    #[test]
    fn deals_chart_snaps_to_actual_samples_including_padded_edges() {
        for (x, expected) in [
            (0., 0),
            (5., 0),
            (9.9, 0),
            (10., 1),
            (65., 6),
            (115., 11),
            (120., 11),
        ] {
            assert_eq!(nearest_month(x, 120., 12), Some(expected));
        }
        assert_eq!(nearest_month(10., 20., 1), None);
        assert_eq!(nearest_month(10., 8., 12), None);
    }
}
