//! Deal grid/list rendering, stores menu, and filter popovers for [`DealsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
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
        let snapshot = DealDetailSnapshot::from_cache(
            p,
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

    pub(super) fn render_stores_menu_button(
        &self,
        dynamic_extras: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (view, hidden, active) = (
            cx.entity().downgrade(),
            self.hidden_stores.clone(),
            self.store_filter.clone(),
        );
        let hidden_n = hidden.len().to_string();
        let label = if hidden.is_empty() {
            t("manage.deals.stores_menu")
        } else {
            t_args("manage.deals.stores_menu_hidden", &[("count", &hidden_n)])
        };
        let extra_active = active.as_deref().is_some_and(|a| {
            !TOP_DEAL_STORES
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case(a))
        });
        let mut extras: Vec<(String, String)> = extra_deal_stores()
            .map(|(k, l)| (k.to_string(), l.to_string()))
            .chain(dynamic_extras)
            .collect();
        for h in &hidden {
            let hk = h.trim().to_ascii_lowercase();
            if !hk.is_empty()
                && !TOP_DEAL_STORES.iter().any(|(k, _)| *k == hk)
                && !extras.iter().any(|(ek, _)| *ek == hk)
            {
                extras.push((hk.clone(), store_display_for_key(&hk)));
            }
        }
        let btn_active = extra_active || !hidden.is_empty();
        dropdown_capsule_btn(
            "deals-stores-menu",
            IconName::SlidersHorizontal,
            label,
            btn_active,
            cx,
        )
        .dropdown_menu(move |mut menu, window, cx| {
            let primary = cx.theme().primary;
            let add_toggle =
                |menu: PopupMenu, key: String, name: String| {
                    let (checked, v) = (!store_key_hidden(&hidden, &key), view.clone());
                    menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                        move |_, w, cx| {
                            let _ = v.update(cx, |this, cx| {
                                this.toggle_store_hidden(key.clone(), w, cx)
                            });
                        },
                    ))
                };
            for (k, n) in TOP_DEAL_STORES {
                menu = add_toggle(menu, (*k).into(), (*n).into());
            }
            menu = menu.separator();
            for (k, n) in &extras {
                menu = add_toggle(menu, k.clone(), n.clone());
            }
            let visible: Vec<_> = extras
                .iter()
                .filter(|(k, _)| !store_key_hidden(&hidden, k))
                .cloned()
                .collect();
            if !visible.is_empty() {
                let (v_sub, active_sub) = (view.clone(), active.clone());
                let icon = Some(Icon::new(IconName::Store));
                let lbl = t("manage.deals.stores_filter_other");
                menu = menu.separator().submenu_with_icon(
                    icon,
                    lbl,
                    window,
                    cx,
                    move |mut sub, _, _| {
                        for (k, name) in &visible {
                            let (k, v) = (k.clone(), v_sub.clone());
                            let sel = active_sub
                                .as_deref()
                                .is_some_and(|a| a.eq_ignore_ascii_case(&k));
                            sub = sub.item(PopupMenuItem::new(name.clone()).checked(sel).on_click(
                                move |_, w, cx| {
                                    let _ = v.update(cx, |this, cx| {
                                        this.store_filter = Some(k.clone());
                                        this.apply_filter_change(w, cx);
                                    });
                                },
                            ));
                        }
                        sub
                    },
                );
            }
            if !hidden.is_empty() {
                let v = view.clone();
                let lbl = t("manage.deals.show_all_stores");
                menu = menu.separator().item(
                    PopupMenuItem::new(lbl)
                        .icon(Icon::new(IconName::Eye).xsmall().text_color(primary))
                        .on_click(move |_, w, cx| {
                            let _ = v.update(cx, |this, cx| this.show_all_stores(w, cx));
                        }),
                );
            }
            menu
        })
        .into_any_element()
    }

    pub(super) fn render_more_filters_button(
        &self,
        ggdeals_key_saved: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (view, lib_rel, shop) = (
            cx.entity().downgrade(),
            self.library_related,
            self.shop_filter,
        );
        let active =
            usize::from(lib_rel) + usize::from(ggdeals_key_saved && shop != ShopFilter::Official);
        let n = active.to_string();
        let label = if active > 0 {
            t_args("manage.deals.more_filters_active", &[("count", &n)])
        } else {
            t("manage.deals.more_filters")
        };
        dropdown_capsule_btn(
            "deals-more-filters",
            IconName::ListFilter,
            label,
            active > 0,
            cx,
        )
        .dropdown_menu(move |mut menu, _, _| {
            let v = view.clone();
            menu = menu.item(
                PopupMenuItem::new(t("manage.deals.library_related"))
                    .checked(lib_rel)
                    .on_click(move |_, w, cx| {
                        let _ = v.update(cx, |this, cx| {
                            this.library_related = !this.library_related;
                            this.apply_filter_change(w, cx);
                        });
                    }),
            );
            if ggdeals_key_saved {
                menu = menu.separator();
                for (opt, lbl) in [
                    (ShopFilter::Official, t("manage.deals.shop_type.official")),
                    (ShopFilter::All, t("manage.deals.shop_type.all")),
                    (ShopFilter::Keyshops, t("manage.deals.shop_type.keyshops")),
                ] {
                    let v = view.clone();
                    menu = menu.item(PopupMenuItem::new(lbl).checked(shop == opt).on_click(
                        move |_, w, cx| {
                            let _ = v.update(cx, |this, cx| {
                                this.shop_filter = opt;
                                this.apply_filter_change(w, cx);
                            });
                        },
                    ));
                }
            }
            menu
        })
        .into_any_element()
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let hover = hover_wash(cx);
        let tip = t("manage.deals.ggdeals.compare_tooltip");
        let product = p.clone();
        div()
            .id(ElementId::Name(
                format!("deal-detail-{mode}-{}", p.id).into(),
            ))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(rems(1.5))
            .rounded_full()
            .border_1()
            .border_color(hairline_color(cx))
            .text_color(muted)
            .cursor_pointer()
            .hover(move |s| s.bg(hover).text_color(fg))
            .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_detail_for(&product, region, in_library, window, cx);
            }))
            .child(Icon::new(IconName::ArrowDownUp).xsmall())
            .into_any_element()
    }

    pub(super) fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = rems(18.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (muted_bg, hover_border, success, info) = {
            let theme = cx.theme();
            (
                theme.muted,
                theme.primary.opacity(0.48),
                theme.success,
                theme.info,
            )
        };
        let percent = discount_percent(p);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let (compat, gg_line, at_low) =
            self.resolve_deal_meta("grid", true, p, region, in_library, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
        let art_selector = format!("deal-grid-art-{}", p.id);
        let title_el = deal_title_link(
            p,
            div()
                .text_sm()
                .font_semibold()
                .line_clamp(2)
                .min_h(rems(2.5))
                .child(p.title.clone())
                .into_any_element(),
        );
        let install_tip = t("manage.deals.installable_tooltip");
        let owned_tip = t("manage.deals.in_library");
        let has_gg = gg_line.is_some();
        let compare_btn =
            (!has_gg).then(|| self.render_compare_trigger("grid", p, region, in_library, cx));

        card(cx)
            .id(ElementId::Name(format!("deal-grid-{}", p.id).into()))
            .p_0()
            .gap_0()
            .overflow_hidden()
            .hover(move |s| s.border_color(hover_border))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(9.5))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(muted_bg)
                    .child(
                        div()
                            .id(ElementId::Name(format!("grid-art-{}", p.id).into()))
                            .debug_selector(move || art_selector.clone())
                            .absolute()
                            .inset_0()
                            .cursor_pointer()
                            .when_some(art, |this, img| {
                                this.child(img.size_full().object_fit(ObjectFit::Cover))
                            })
                            .on_click(move |_, _, cx| open_external_url(&cover_link, cx)),
                    )
                    .child(
                        h_flex()
                            .id(ElementId::Name(format!("grid-store-{}", p.id).into()))
                            .absolute()
                            .top_2()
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
                    })
                    .when(in_library, |this| {
                        this.child(
                            h_flex()
                                .id(ElementId::Name(format!("grid-owned-{}", p.id).into()))
                                .absolute()
                                .bottom_2()
                                .left_2()
                                .gap_1()
                                .items_center()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(black().opacity(0.78))
                                .border_1()
                                .border_color(info.opacity(0.60))
                                .text_color(white())
                                .tooltip(move |window, cx| {
                                    wrapped_tooltip(owned_tip.clone(), window, cx)
                                })
                                .child(Icon::new(IconName::LibraryBig).xsmall().text_color(info)),
                        )
                    })
                    .when_some(compat, |this, badges| {
                        this.child(div().absolute().bottom_2().right_2().child(badges))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .p_3()
                    .gap_2p5()
                    .justify_between()
                    .child(title_el)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .items_center()
                                    .children(gg_line)
                                    .children(compare_btn),
                            )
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
        let compare_btn = self.render_compare_trigger("list", p, region, in_library, cx);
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
