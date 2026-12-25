//! Contextual right-hand Price Comparison panel (and compact-viewport modal)
//! showing official store offers, copyable coupons, native GPUI 12-month price
//! history chart, unified Wishlist toggle, and inline Price Alert editor.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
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
    cap_btn_xs, capsule_input, heading_xs, muted_xs, notify_info, row_between, tonal_pill_surface,
    wrapped_tooltip,
};

use super::sections::{cover_art_el, mono_xs, render_steam_review_badge};
use super::{
    DealsSection, display_money, is_deal_owned, open_deal_url, open_external_url,
    product_cover_url, store_label, wishlist_entry_for_product,
};

fn render_coupon_pill(
    id: impl Into<ElementId>,
    code: String,
    label: SharedString,
    stop_propagation: bool,
    cx: &App,
) -> AnyElement {
    pill_div(label, PillTone::Warning, None, false, cx)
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
        .h(rems(1.65))
        .px_2()
        .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
        .child(Icon::new(icon).xsmall())
        .when_some(label, |el, lbl| el.child(lbl))
}

fn paint_chart(
    bounds: Bounds<Pixels>,
    values: &[u64],
    (min_cents, max_cents): (u64, u64),
    c: UiColors,
    window: &mut Window,
) {
    let (w, h): (f32, f32) = (bounds.size.width.into(), bounds.size.height.into());
    if w <= 8.0 || h <= 8.0 || values.len() < 2 {
        return;
    }
    let (x0, y0): (f32, f32) = (bounds.origin.x.into(), bounds.origin.y.into());
    let (pad_x, pad_y) = (5.0_f32, 8.0_f32);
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
    let chart_canvas = canvas(
        |_, _, _| (),
        move |bounds, _, w, _| paint_chart(bounds, &values, (min_cents, max_cents), c, w),
    )
    .w_full()
    .h(rems(5.2));
    Some(
        surface_inset(cx)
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
                            .child(low_caption),
                    )
                    .child(
                        mono_xs(cur_lbl, cx)
                            .font_bold()
                            .text_color(c.primary)
                            .flex_shrink_0(),
                    ),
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

fn render_offer_row(
    o: &CatalogProduct,
    eff_steam_id: Option<&str>,
    alt_ix: Option<usize>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let name = store_label(o.store, o.store_name.as_deref());
    let price = display_money(o.price.final_money.as_ref(), &o.price.r#final);
    let (store, url) = (o.store, o.store_link.clone());
    let sid = o
        .steam_app_id
        .clone()
        .or_else(|| eff_steam_id.map(str::to_string));
    let base = row_between()
        .gap_2()
        .px_3()
        .rounded(cx.theme().radius)
        .border_1();

    match alt_ix {
        None => {
            let primary_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
            let mut buy = cap_btn_xs(
                "deals-buy-best",
                CapsuleBtnVariant::Primary,
                None,
                t("manage.deals.buy_btn"),
                move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx),
            );
            buy.debug_id = Some("deals-buy-best".into());
            let left = v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_xs().font_bold().truncate().child(name))
                .when_some(o.voucher.as_ref(), |col, code| {
                    col.child(render_coupon_pill(
                        "deals-best-coupon",
                        code.clone(),
                        t_args("manage.deals.coupon_label", &[("code", code)]),
                        false,
                        cx,
                    ))
                });
            let price_el = div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_sm()
                .font_bold()
                .text_color(primary_fg)
                .child(price);
            base.py_2p5()
                .bg(c.primary.opacity(0.14))
                .border_color(c.primary.opacity(0.55))
                .child(left)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_shrink_0()
                        .child(price_el)
                        .child(buy),
                )
                .into_any_element()
        }
        Some(ix) => {
            let hover = hover_wash(cx);
            base.id(ElementId::Name(format!("deals-alt-offer-{ix}").into()))
                .py_2()
                .bg(c.secondary.opacity(0.65))
                .border_color(c.hairline)
                .cursor_pointer()
                .hover(move |s| s.bg(hover).border_color(c.primary.opacity(0.45)))
                .on_click(move |_, w, cx| open_deal_url(store, &url, sid.as_deref(), w, cx))
                .child(div().text_xs().font_semibold().truncate().child(name))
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
        is_owned: bool,
        proton_badge: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let thumb = div()
            .size(rems(3.8))
            .flex_shrink_0()
            .rounded(cx.theme().radius)
            .overflow_hidden()
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
            .child(cover_art_el(
                product_cover_url(p),
                (4.2, 240),
                (IconName::Tag, c.primary, 1.8),
                window,
                cx,
            ));
        let info = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_bold()
                    .line_clamp(2)
                    .child(p.title.clone()),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_wrap()
                    .when_some(p.steam_review_pct, |r, pct| {
                        r.child(render_steam_review_badge(pct, cx))
                    })
                    .children(proton_badge),
            )
            .when(is_owned || p.is_historical_low, |col| {
                col.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .flex_wrap()
                        .when(is_owned, |r| {
                            r.child(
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
                        .when(p.is_historical_low, |r| {
                            r.child(
                                Pill::tonal(t("manage.deals.historical_low"), PillTone::Warning)
                                    .icon(IconName::TrendingDown),
                            )
                        }),
                )
            });
        h_flex()
            .gap_3()
            .items_center()
            .min_w_0()
            .child(thumb)
            .child(info)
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
        let save_btn = cap_btn_xs(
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
        in_modal: bool,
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
            render_price_history_chart(history, chart_currency, p.is_historical_low, cx)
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

        let header = row_between()
            .gap_2()
            .child(heading_xs(t("manage.deals.panel.title"), cx).font_bold())
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        panel_action_pill(
                            "deals-panel-alert",
                            (alert_active || self.editing_alert, c.info),
                            IconName::Target,
                            alert_label,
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
                            if in_wishlist {
                                IconName::StarFill
                            } else {
                                IconName::Star
                            },
                            None,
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
                    ),
            );
        let offers = v_flex()
            .gap_1p5()
            .child(render_offer_row(
                best_offer,
                eff_steam_id.as_deref(),
                None,
                cx,
            ))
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

        let panel = v_flex()
            .id("deals-comparison-panel")
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(c.hairline)
            .p_3p5()
            .gap_3()
            .child(header)
            .child(Self::render_panel_hero(
                p,
                is_owned,
                proton_badge,
                window,
                cx,
            ))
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
            .child(offers)
            .child(history_el);
        if in_modal {
            panel.w_full().into_any_element()
        } else {
            panel
                .w(rems(20.5))
                .flex_shrink_0()
                .h_full()
                .min_h_0()
                .overflow_y_scrollbar()
                .into_any_element()
        }
    }

    pub(super) fn open_compact_comparison_dialog(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (view, product) = (cx.entity().downgrade(), p.clone());
        let body: ModalBodyFn = Rc::new(move |window, cx| {
            view.upgrade()
                .map(|e| {
                    e.update(cx, |this, cx| {
                        this.render_comparison_panel(&product, region, true, window, cx)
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
            scroll: Some(("deals-compact-scroll".into(), 32.0)),
            ..ModalShellSpec::new(p.title.clone().into(), 24.)
        };
        open_modal_shell(spec, body, Some(footer), window, cx);
    }
}
