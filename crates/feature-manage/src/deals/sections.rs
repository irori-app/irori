//! Deal grid/list rendering, stores menu, and filter popovers for [`DealsSection`].

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, black,
    div, rems, white,
};
use irori_extras::discounts::{self, CatalogProduct, DealsRegion, GgDealsPrice};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};

use crate::common::{card, wrapped_tooltip};

use super::*;

impl DealsSection {
    fn resolve_deal_meta(
        &self,
        mode: &str,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        cx: &App,
    ) -> (Option<AnyElement>, Option<AnyElement>, bool) {
        let cache = self.cache.read(cx);
        let eff_steam_id =
            deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
        let compat = render_protondb_badge(
            &format!("{mode}-{}", p.id),
            &p.title,
            eff_steam_id.as_deref(),
            &cache.protondb,
        );
        let gg_url = eff_steam_id
            .as_deref()
            .and_then(|id| cache.ggdeals.get(id))
            .and_then(|g| g.url.clone())
            .unwrap_or_else(|| discounts::gg_deals_search_url(&p.title, region));
        let (gg_line, at_low) = self
            .render_ggdeals_line(mode, p, eff_steam_id.as_deref(), gg_url, &cache.ggdeals, cx)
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
        capsule_btn(
            "deals-stores-menu",
            Some(IconName::SlidersHorizontal),
            label,
            btn_active,
        )
        .dropdown_menu(move |mut menu, window, cx| {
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
                menu = menu
                    .separator()
                    .item(PopupMenuItem::new(lbl).on_click(move |_, w, cx| {
                        let _ = v.update(cx, |this, cx| this.show_all_stores(w, cx));
                    }));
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
        capsule_btn(
            "deals-more-filters",
            Some(IconName::ListFilter),
            label,
            active > 0,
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
        steam_app_id: Option<&str>,
        gg_url: String,
        ggdeals: &HashMap<String, GgDealsPrice>,
        cx: &App,
    ) -> Option<(AnyElement, bool)> {
        let info = steam_app_id.and_then(|id| ggdeals.get(id))?;
        let (muted, success) = (cx.theme().muted_foreground, cx.theme().success);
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
                Some(historical_low_pill(success).into_any_element())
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
                    Some(historical_low_pill(success).into_any_element())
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
        let el = div()
            .id(ElementId::Name(format!("ggline-{mode}-{}", p.id).into()))
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |window, cx| wrapped_tooltip(tip.clone(), window, cx))
            .on_click(move |_, _, cx| cx.open_url(&gg_url))
            .child(content)
            .into_any_element();
        Some((el, at_low))
    }

    pub(super) fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = rems(18.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (muted, muted_bg, hover_border, success) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.muted,
                theme.primary.opacity(0.48),
                theme.success,
            )
        };
        let percent = discount_percent(p);
        let (compat, gg_line, at_low) = self.resolve_deal_meta("grid", p, region, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let in_library = is_owned_base_game(&p.title, &self.owned);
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
                            discount_pill(percent, at_low, cx)
                                .absolute()
                                .top_2()
                                .right_2(),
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
                    .child(v_flex().gap_1().child(title_el).when(in_library, |col| {
                        col.child(
                            h_flex()
                                .child(Tag::info().xsmall().child(t("manage.deals.in_library"))),
                        )
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_end()
                            .justify_between()
                            .min_w_0()
                            .child(div().min_w_0().children(gg_line))
                            .child(render_price_group(p, divergent_cur, false, muted)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_deal_list(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = rems(10.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (muted, muted_bg, radius, group_box, hover_border, success) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.muted,
                theme.radius_lg,
                theme.secondary,
                theme.primary.opacity(0.48),
                theme.success,
            )
        };
        let border = irori_ui::surface::hairline_color(cx);
        let percent = discount_percent(p);
        let (compat, gg_line, at_low) = self.resolve_deal_meta("list", p, region, cx);
        let divergent_cur = has_divergent_currency(p, region);
        let in_library = is_owned_base_game(&p.title, &self.owned);
        let installable_natively = matches!(p.store, DealStore::Gog | DealStore::Epic);
        let cover_link = p.store_link.clone();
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
                v_flex().flex_1().min_w_0().gap_1().child(title_el).child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .child(store_label(p.store, p.store_name.as_deref()))
                                .when(installable_natively, |r| {
                                    r.child(
                                        Icon::new(IconName::Download).xsmall().text_color(success),
                                    )
                                }),
                        )
                        .when(in_library, |r| {
                            r.child(Tag::info().xsmall().child(t("manage.deals.in_library")))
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
                    .when(percent > 0, |this| {
                        this.child(discount_pill(percent, at_low, cx))
                    })
                    .child(render_price_group(p, divergent_cur, true, muted)),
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
