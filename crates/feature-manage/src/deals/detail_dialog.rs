//! Deal detail & GG.deals price comparison dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_extras::discounts::{self, CatalogProduct, DealStore, DealsRegion, GgDealsPrice};
use irori_extras::wiki::ProtonDbTier;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline, icon_halo, surface_inset};
use irori_ui::tooltip::info_tip;

use crate::common::wrapped_tooltip;

use super::{
    DealsCache, ShopFilter, deal_effective_steam_id, discount_percent, display_money,
    has_divergent_currency, historical_low_pill, is_at_historical_low, open_external_url,
    product_final_cents, render_price_group, render_protondb_badge, store_label, tonal_badge,
    tonal_button_variant,
};

/// Snapshot of data rendered inside the Deal detail & GG.deals comparison dialog.
pub(super) struct DealDetailSnapshot {
    pub product: CatalogProduct,
    pub alt_offers: Vec<CatalogProduct>,
    pub region: &'static DealsRegion,
    pub ggdeals: Option<GgDealsPrice>,
    pub gg_url: String,
    pub steam_app_id: Option<String>,
    pub protondb_tier: Option<ProtonDbTier>,
    pub in_library: bool,
    pub shop_filter: ShopFilter,
}

impl DealDetailSnapshot {
    pub(super) fn from_cache(
        product: &CatalogProduct,
        alt_offers: Vec<CatalogProduct>,
        region: &'static DealsRegion,
        in_library: bool,
        shop_filter: ShopFilter,
        cache: &DealsCache,
    ) -> Self {
        let steam_app_id =
            deal_effective_steam_id(product, &cache.resolved_steam_ids).map(str::to_string);
        let ggdeals = steam_app_id
            .as_deref()
            .and_then(|id| cache.ggdeals.get(id))
            .cloned();
        let gg_url = ggdeals
            .as_ref()
            .and_then(|g| g.url.clone())
            .unwrap_or_else(|| discounts::gg_deals_search_url(&product.title, region));
        let protondb_tier = steam_app_id
            .as_deref()
            .and_then(|id| cache.protondb.get(id).copied());
        Self {
            product: product.clone(),
            alt_offers,
            region,
            ggdeals,
            gg_url,
            steam_app_id,
            protondb_tier,
            in_library,
            shop_filter,
        }
    }
}

fn comparison_row(
    icon: IconName,
    tone: Hsla,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    tip: Option<AnyElement>,
    trailing: AnyElement,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let title: SharedString = title.into();
    surface_inset(cx)
        .px_3()
        .py_2()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(icon, tone, rems(1.65), cx))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div().text_sm().font_semibold().truncate().child(title),
                                        )
                                        .children(tip),
                                )
                                .when_some(subtitle, |col, sub| {
                                    col.child(
                                        div().text_xs().text_color(muted).truncate().child(sub),
                                    )
                                }),
                        ),
                )
                .child(trailing),
        )
        .into_any_element()
}

fn historical_low_caption(low_cents: Option<u64>, low_str: Option<&str>) -> Option<SharedString> {
    if low_cents == Some(0) {
        Some(t("manage.deals.previously_free"))
    } else {
        low_str.map(|price| t_args("manage.deals.low_short", &[("price", price)]))
    }
}

/// Open the frosted Deal detail & GG.deals price comparison dialog.
pub(super) fn open_deal_detail_dialog(
    detail: DealDetailSnapshot,
    window: &mut Window,
    cx: &mut App,
) {
    let thumb_w = rems(6.5);
    let thumb_px = physical_width(thumb_w, window).min(480);
    let mut tiers = std::collections::HashMap::new();
    if let (Some(id), Some(tier)) = (detail.steam_app_id.as_ref(), detail.protondb_tier) {
        tiers.insert(id.clone(), tier);
    }

    window.open_dialog(cx, move |dialog, _, cx| {
        let theme = cx.theme();
        let primary = theme.primary;
        let success = theme.success;
        let warning = theme.warning;
        let info = theme.info;
        let muted = theme.muted_foreground;
        let muted_bg = theme.muted;
        let radius = theme.radius;
        let mono = theme.mono_font_family.clone();

        let p = &detail.product;
        let percent = discount_percent(p);
        let divergent_cur = has_divergent_currency(p, detail.region);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let store_name = store_label(p.store, p.store_name.as_deref());

        let at_low = detail
            .ggdeals
            .as_ref()
            .is_some_and(|info_gg| match detail.shop_filter {
                ShopFilter::Official | ShopFilter::All => is_at_historical_low(
                    product_final_cents(p, &info_gg.currency),
                    info_gg.historical_retail_cents,
                ),
                ShopFilter::Keyshops => is_at_historical_low(
                    info_gg.keyshop_cents,
                    info_gg
                        .historical_keyshop_cents
                        .or(info_gg.historical_retail_cents),
                ),
            });

        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, thumb_px, false, cx));

        let compat = render_protondb_badge(
            &format!("detail-{}", p.id),
            &p.title,
            detail.steam_app_id.as_deref(),
            &tiers,
            false,
            cx,
        );

        let mut rows: Vec<AnyElement> = Vec::new();
        if detail.alt_offers.len() > 1 {
            for (ix, offer) in detail.alt_offers.iter().enumerate() {
                let offer_store = store_label(offer.store, offer.store_name.as_deref());
                let offer_installable = matches!(offer.store, DealStore::Gog | DealStore::Epic);
                let offer_div_cur = has_divergent_currency(offer, detail.region);
                let offer_pct = discount_percent(offer);
                let offer_link = offer.store_link.clone();
                let offer_sub = offer_installable.then(|| t("manage.deals.installable_tooltip"));
                rows.push(comparison_row(
                    IconName::Store,
                    if ix == 0 { success } else { primary },
                    offer_store,
                    offer_sub,
                    None,
                    h_flex()
                        .items_center()
                        .gap_2()
                        .when(offer_pct > 0, |r| {
                            r.child(super::discount_pill(
                                offer_pct,
                                ix == 0 && at_low,
                                false,
                                cx,
                            ))
                        })
                        .child(render_price_group(offer, offer_div_cur, false, cx))
                        .child(
                            Button::new(gpui_kit::ElementId::Name(
                                format!("deal-offer-open-{ix}").into(),
                            ))
                            .xsmall()
                            .rounded_full()
                            .when(ix == 0, |b| b.primary())
                            .when(ix != 0, |b| b.outline())
                            .label(t("manage.deals.detail.open_store_offer"))
                            .on_click(move |_, _, cx| open_external_url(&offer_link, cx)),
                        )
                        .into_any_element(),
                    cx,
                ));
            }
        } else {
            let current_sub = if installable_natively {
                Some(t("manage.deals.installable_tooltip"))
            } else {
                Some(t("manage.deals.detail.current_offer"))
            };
            rows.push(comparison_row(
                IconName::Store,
                primary,
                store_name.clone(),
                current_sub,
                None,
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(at_low, |r| r.child(historical_low_pill(cx)))
                    .child(render_price_group(p, divergent_cur, false, cx))
                    .into_any_element(),
                cx,
            ));
        }

        if let Some(gg) = detail.ggdeals.as_ref() {
            let official_low =
                historical_low_caption(gg.historical_retail_cents, gg.historical_retail.as_deref());
            let official_at_low = is_at_historical_low(gg.retail_cents, gg.historical_retail_cents);
            if let Some(retail) = gg.retail.as_deref() {
                rows.push(comparison_row(
                    IconName::ShieldCheck,
                    success,
                    t("manage.deals.shop_type.official"),
                    official_low,
                    None,
                    h_flex()
                        .items_center()
                        .gap_2()
                        .when(official_at_low, |r| r.child(historical_low_pill(cx)))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_sm()
                                .font_bold()
                                .child(retail.to_string()),
                        )
                        .into_any_element(),
                    cx,
                ));
            } else if let Some(low) = official_low {
                rows.push(comparison_row(
                    IconName::ShieldCheck,
                    success,
                    t("manage.deals.shop_type.official"),
                    Some(low),
                    None,
                    div().into_any_element(),
                    cx,
                ));
            }

            let keyshop_low = historical_low_caption(
                gg.historical_keyshop_cents.or(gg.historical_retail_cents),
                gg.historical_keyshop
                    .as_deref()
                    .or(gg.historical_retail.as_deref()),
            );
            let keyshop_at_low = is_at_historical_low(
                gg.keyshop_cents,
                gg.historical_keyshop_cents.or(gg.historical_retail_cents),
            );
            if let Some(keyshop) = gg.keyshop.as_deref() {
                rows.push(comparison_row(
                    IconName::KeyRound,
                    warning,
                    t("manage.deals.shop_type.keyshops"),
                    keyshop_low,
                    Some(info_tip(
                        "deal-detail-keyshop-tip",
                        t("manage.deals.detail.keyshop_disclaimer"),
                        cx,
                    )),
                    h_flex()
                        .items_center()
                        .gap_2()
                        .when(keyshop_at_low, |r| r.child(historical_low_pill(cx)))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_sm()
                                .font_bold()
                                .child(keyshop.to_string()),
                        )
                        .into_any_element(),
                    cx,
                ));
            }
        }

        let store_link = p.store_link.clone();
        let gg_url = detail.gg_url.clone();
        let install_tip = t("manage.deals.installable_tooltip");

        dialog
            .title(p.title.clone())
            .child(
                v_flex()
                    .gap_3p5()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .w(thumb_w)
                                    .h(rems(3.75))
                                    .flex_shrink_0()
                                    .rounded(radius)
                                    .overflow_hidden()
                                    .bg(muted_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .map(|box_el| match art {
                                        Some(img) => box_el.child(
                                            img.size_full()
                                                .rounded(radius)
                                                .object_fit(ObjectFit::Cover),
                                        ),
                                        None => box_el.child(icon_halo(
                                            IconName::Tag,
                                            primary,
                                            rems(2.1),
                                            cx,
                                        )),
                                    }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .flex_wrap()
                                            .items_center()
                                            .when(percent > 0, |row| {
                                                row.child(super::discount_pill(
                                                    percent, at_low, false, cx,
                                                ))
                                            })
                                            .child(
                                                tonal_badge(primary, cx)
                                                    .id("detail-store-badge")
                                                    .child(store_name)
                                                    .when(installable_natively, |el| {
                                                        el.tooltip(move |w, cx| {
                                                            wrapped_tooltip(
                                                                install_tip.clone(),
                                                                w,
                                                                cx,
                                                            )
                                                        })
                                                        .child(
                                                            Icon::new(IconName::Download)
                                                                .xsmall()
                                                                .text_color(success),
                                                        )
                                                    }),
                                            )
                                            .when(detail.in_library, |row| {
                                                row.child(
                                                    tonal_badge(info, cx)
                                                        .child(
                                                            Icon::new(IconName::LibraryBig)
                                                                .xsmall(),
                                                        )
                                                        .child(t("manage.deals.in_library")),
                                                )
                                            })
                                            .children(compat),
                                    )
                                    .child(div().text_xs().text_color(muted).child(display_money(
                                        p.price.final_money.as_ref(),
                                        &p.price.r#final,
                                    ))),
                            ),
                    )
                    .child(hairline(cx))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex().items_center().justify_between().gap_2().child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(muted)
                                                .child(t("manage.deals.detail.price_comparison")),
                                        )
                                        .child(info_tip(
                                            "deal-detail-disclaimer",
                                            t("manage.deals.detail.keyshop_disclaimer"),
                                            cx,
                                        )),
                                ),
                            )
                            .children(rows),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("deal-detail-close")
                            .ghost()
                            .small()
                            .rounded_full()
                            .label(t("manage.deals.detail.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("deal-detail-ggdeals")
                            .outline()
                            .small()
                            .rounded_full()
                            .icon(IconName::ExternalLink)
                            .label(t("manage.deals.detail.open_ggdeals"))
                            .on_click(move |_, _, cx| open_external_url(&gg_url, cx)),
                    )
                    .child(
                        Button::new("deal-detail-open")
                            .custom(tonal_button_variant(primary, cx))
                            .border_1()
                            .border_color(primary.opacity(0.55))
                            .small()
                            .rounded_full()
                            .icon(IconName::ExternalLink)
                            .label(t("manage.deals.detail.open_deal"))
                            .on_click(move |_, _, cx| open_external_url(&store_link, cx)),
                    ),
            )
    });
}
