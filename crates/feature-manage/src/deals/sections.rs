//! Deal grid/list rendering, stores menu, and filter popovers for [`DealsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, black,
    div, rems, white,
};
use irori_extras::discounts::{CatalogProduct, DealStore, DealsRegion, GgDealsPrice};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash};

use crate::common::{card, wrapped_tooltip};

use super::detail_dialog::{DealDetailSnapshot, open_deal_detail_dialog};
use super::*;

impl DealsSection {
    fn open_detail_for(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        in_library: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let alt_offers = self.alt_offers.get(&p.id).cloned().unwrap_or_default();
        let snapshot = DealDetailSnapshot::from_cache(
            p,
            alt_offers,
            region,
            in_library,
            self.shop_filter,
            self.cache.read(cx),
        );
        open_deal_detail_dialog(snapshot, window, cx);
    }

    fn resolve_deal_meta(
        &self,
        mode: &str,
        over_art: bool,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        in_library: bool,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>, bool) {
        let cache = self.cache.read(cx);
        let eff_steam_id =
            deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
        let compat = render_protondb_badge(
            &format!("{mode}-{}", p.id),
            &p.title,
            eff_steam_id.as_deref(),
            &cache.protondb,
            over_art,
            cx,
        );
        let gg_info = eff_steam_id
            .as_deref()
            .and_then(|id| cache.ggdeals.get(id))
            .cloned();
        let (gg_line, at_low) = gg_info
            .as_ref()
            .and_then(|info| self.render_ggdeals_line(mode, p, region, in_library, info, cx))
            .map_or((None, false), |(el, low)| (Some(el), low));
        (compat, gg_line, at_low)
    }

    fn render_ggdeals_line(
        &self,
        mode: &str,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        in_library: bool,
        info: &GgDealsPrice,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, bool)> {
        let muted = cx.theme().muted_foreground;
        let card_cents = product_final_cents(p, &info.currency);
        let muted_xs = |text: SharedString| div().text_xs().text_color(muted).child(text);
        let low_part = |low_cents: Option<u64>, low_str: Option<&str>, at_low: bool| {
            if low_cents == Some(0) {
                Some(
                    muted_xs(t("manage.deals.previously_free"))
                        .italic()
                        .into_any_element(),
                )
            } else if at_low {
                Some(historical_low_pill(cx).into_any_element())
            } else {
                low_str.map(|l| {
                    muted_xs(t_args("manage.deals.low_short", &[("price", l)])).into_any_element()
                })
            }
        };
        let keyshop_el = info.keyshop.as_deref().map(|k| {
            muted_xs(t_args(
                "manage.deals.ggdeals.keyshop_price",
                &[("price", k)],
            ))
        });
        let (at_low, content): (bool, AnyElement) = match self.shop_filter {
            ShopFilter::Official => {
                let low = is_at_historical_low(card_cents, info.historical_retail_cents);
                (
                    low,
                    low_part(
                        info.historical_retail_cents,
                        info.historical_retail.as_deref(),
                        low,
                    )?,
                )
            }
            ShopFilter::Keyshops => {
                let lc = info
                    .historical_keyshop_cents
                    .or(info.historical_retail_cents);
                let low = is_at_historical_low(info.keyshop_cents, lc);
                let ls = info
                    .historical_keyshop
                    .as_deref()
                    .or(info.historical_retail.as_deref());
                let lp = low_part(lc, ls, low);
                if keyshop_el.is_none() && lp.is_none() {
                    return None;
                }
                let row = h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(keyshop_el)
                    .children(lp);
                (low, row.into_any_element())
            }
            ShopFilter::All => {
                let low = is_at_historical_low(card_cents, info.historical_retail_cents);
                let retail_el = if low {
                    Some(historical_low_pill(cx).into_any_element())
                } else {
                    info.retail
                        .as_deref()
                        .filter(|_| info.retail_cents != card_cents)
                        .map(|r| {
                            muted_xs(t_args(
                                "manage.deals.ggdeals.official_price",
                                &[("price", r)],
                            ))
                            .into_any_element()
                        })
                };
                if retail_el.is_none() && keyshop_el.is_none() {
                    return None;
                }
                let row = h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(retail_el)
                    .children(keyshop_el);
                (low, row.into_any_element())
            }
        };
        let tip = t("manage.deals.ggdeals.compare_tooltip");
        let product_for_dialog = p.clone();
        let el = div()
            .id(ElementId::Name(format!("ggline-{mode}-{}", p.id).into()))
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_detail_for(&product_for_dialog, region, in_library, window, cx);
            }))
            .child(content)
            .into_any_element();
        Some((el, at_low))
    }

    fn render_compare_trigger(
        &self,
        mode: &str,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        in_library: bool,
        extra_stores: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let primary = theme.primary;
        let hover = hover_wash(cx);
        let tip = t("manage.deals.ggdeals.compare_tooltip");
        let product = p.clone();
        let label = if extra_stores > 0 {
            let n = extra_stores.to_string();
            t_args("manage.deals.more_stores", &[("count", &n)])
        } else {
            t("manage.deals.compare_btn")
        };
        let has_extra = extra_stores > 0;
        let active_fg = legible(
            primary,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );
        h_flex()
            .id(ElementId::Name(
                format!("deal-detail-{mode}-{}", p.id).into(),
            ))
            .flex_none()
            .items_center()
            .justify_center()
            .gap_1()
            .h(rems(1.55))
            .px_2()
            .rounded_full()
            .border_1()
            .text_xs()
            .cursor_pointer()
            .when(has_extra, |el| {
                el.bg(primary.opacity(0.14))
                    .border_color(primary.opacity(0.45))
                    .font_semibold()
                    .text_color(active_fg)
            })
            .when(!has_extra, |el| {
                el.border_color(hairline_color(cx))
                    .font_medium()
                    .text_color(muted)
                    .hover(move |s| s.bg(hover).text_color(fg))
            })
            .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_detail_for(&product, region, in_library, window, cx);
            }))
            .child(Icon::new(IconName::ArrowDownUp).xsmall())
            .child(label)
            .into_any_element()
    }

    pub(super) fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = rems(20.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (secondary, primary, hover_border, success, info) = {
            let theme = cx.theme();
            (
                theme.secondary,
                theme.primary,
                theme.primary.opacity(0.48),
                theme.success,
                theme.info,
            )
        };
        let percent = discount_percent(p);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let (compat, gg_line, at_low) =
            self.resolve_deal_meta("grid", false, p, region, in_library, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
        let art_selector = format!("deal-grid-art-{}", p.id);
        let extra_stores = self
            .alt_offers
            .get(&p.id)
            .map_or(0, |v| v.len().saturating_sub(1));
        let title_el = deal_title_link(
            p,
            div()
                .text_sm()
                .font_semibold()
                .line_clamp(2)
                .min_h(rems(2.3))
                .child(p.title.clone())
                .into_any_element(),
        );
        let install_tip = t("manage.deals.installable_tooltip");
        let compare_btn =
            self.render_compare_trigger("grid", p, region, in_library, extra_stores, cx);
        let has_meta = compat.is_some() || gg_line.is_some() || in_library;

        card(cx)
            .id(ElementId::Name(format!("deal-grid-{}", p.id).into()))
            .h(rems(19.2))
            .p_0()
            .gap_0()
            .overflow_hidden()
            .when(at_low, |c| c.border_color(success.opacity(0.35)))
            .hover(move |s| s.border_color(hover_border))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(10.2))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(secondary)
                    .child(
                        div()
                            .id(ElementId::Name(format!("grid-art-{}", p.id).into()))
                            .debug_selector(move || art_selector.clone())
                            .absolute()
                            .inset_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|el| match art {
                                Some(img) => el.child(img.size_full().object_fit(ObjectFit::Cover)),
                                None => el.child(icon_halo(IconName::Tag, primary, rems(2.3), cx)),
                            })
                            .on_click(move |_, _, cx| open_external_url(&cover_link, cx)),
                    )
                    // Bottom-left subtle store badge (only 1 store chip + 1 top-right discount pill on artwork)
                    .child(
                        h_flex()
                            .id(ElementId::Name(format!("grid-store-{}", p.id).into()))
                            .absolute()
                            .bottom_2()
                            .left_2()
                            .gap_1()
                            .items_center()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(black().opacity(0.78))
                            .border_1()
                            .border_color(white().opacity(0.14))
                            .text_xs()
                            .font_semibold()
                            .text_color(white())
                            .child(store_short_label(p.store, p.store_name.as_deref()))
                            .when(installable_natively, |r| {
                                r.tooltip(move |window, cx| {
                                    wrapped_tooltip(install_tip.clone(), window, cx)
                                })
                                .child(Icon::new(IconName::Download).xsmall().text_color(success))
                            }),
                    )
                    .when(percent > 0, |this| {
                        this.child(
                            discount_pill(percent, at_low, true, cx)
                                .absolute()
                                .top_2()
                                .right_2(),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .p_3()
                    .gap_2()
                    .justify_between()
                    .child(v_flex().gap_1p5().child(title_el).when(has_meta, |col| {
                        col.child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .when(in_library, |r| {
                                    r.child(
                                        tonal_badge(info, cx)
                                            .child(Icon::new(IconName::LibraryBig).xsmall())
                                            .child(t("manage.deals.in_library")),
                                    )
                                })
                                .children(compat)
                                .children(gg_line),
                        )
                    }))
                    .child(
                        h_flex()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .min_w_0()
                            .child(compare_btn)
                            .child(render_price_group(p, divergent_cur, false, cx)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_deal_list(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = rems(10.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (muted_bg, radius, group_box, hover_border, success, info) = {
            let theme = cx.theme();
            (
                theme.muted,
                theme.radius_lg,
                theme.secondary,
                theme.primary.opacity(0.48),
                theme.success,
                theme.info,
            )
        };
        let border = hairline_color(cx);
        let percent = discount_percent(p);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let (compat, gg_line, at_low) =
            self.resolve_deal_meta("list", false, p, region, in_library, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
        let install_tip = t("manage.deals.installable_tooltip");
        let extra_stores = self
            .alt_offers
            .get(&p.id)
            .map_or(0, |v| v.len().saturating_sub(1));
        let compare_btn =
            self.render_compare_trigger("list", p, region, in_library, extra_stores, cx);
        let title_el = deal_title_link(
            p,
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(p.title.clone())
                .into_any_element(),
        );

        h_flex()
            .id(ElementId::Name(format!("deal-list-{}", p.id).into()))
            .w_full()
            .h(rems(6.8))
            .overflow_hidden()
            .items_center()
            .gap_4()
            .px_4()
            .py_3()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(group_box)
            .hover(move |s| s.border_color(hover_border))
            .child(
                div()
                    .id(ElementId::Name(format!("list-art-{}", p.id).into()))
                    .w(width)
                    .h(rems(5.2))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .rounded(radius)
                    .overflow_hidden()
                    .bg(muted_bg)
                    .when_some(art, |this, img| {
                        this.child(img.size_full().rounded(radius).object_fit(ObjectFit::Cover))
                    })
                    .on_click(move |_, _, cx| open_external_url(&cover_link, cx)),
            )
            .child(
                v_flex().flex_1().min_w_0().gap_1p5().child(title_el).child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .items_center()
                        .child(
                            neutral_badge(cx)
                                .id(ElementId::Name(format!("list-store-{}", p.id).into()))
                                .child(store_label(p.store, p.store_name.as_deref()))
                                .when(installable_natively, |r| {
                                    r.tooltip(move |window, cx| {
                                        wrapped_tooltip(install_tip.clone(), window, cx)
                                    })
                                    .child(
                                        Icon::new(IconName::Download).xsmall().text_color(success),
                                    )
                                }),
                        )
                        .when(in_library, |r| {
                            r.child(
                                tonal_badge(info, cx)
                                    .child(Icon::new(IconName::LibraryBig).xsmall())
                                    .child(t("manage.deals.in_library")),
                            )
                        })
                        .children(compat)
                        .children(gg_line),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_shrink_0()
                    .items_center()
                    .child(compare_btn)
                    .when(percent > 0, |this| {
                        this.child(discount_pill(percent, at_low, false, cx))
                    })
                    .child(render_price_group(p, divergent_cur, true, cx)),
            )
            .into_any_element()
    }
}

pub(super) fn owned_titles(cx: &App) -> HashSet<String> {
    models(cx)
        .library
        .read(cx)
        .snapshot
        .games
        .iter()
        .map(|g| sort_key(&g.title))
        .collect()
}
