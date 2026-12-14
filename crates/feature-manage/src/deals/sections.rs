//! Clean 16:9 deal card rendering and owned-title helpers for [`DealsSection`].
//! Matches the post-review Less-is-More spec:
//! - Cover: `-XX%` + compact trophy icon (tooltip) top-right, store pill bottom-left
//! - Body: 1-line title + single signal row (`XX% Steam · Deck/Proton` + `DLC` only if DLC)
//! - Footer: `+N stores` left (omitted when 1 store) + strikethrough base + bold final price

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, black, div, rems, white,
};
use irori_core::sort_key;
use irori_extras::discounts::{CatalogProduct, DealsRegion};
use irori_extras::wiki::{ProtonDbTier, SteamDeckCompat};
use irori_services::deals_wishlist::WishlistSource;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::{card, wrapped_tooltip};

use super::*;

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

fn card_compat_label(
    deck: Option<SteamDeckCompat>,
    proton: Option<ProtonDbTier>,
) -> Option<(SharedString, bool)> {
    if let Some(d) = deck {
        match d {
            SteamDeckCompat::Verified => return Some((t("manage.deals.deck_short"), true)),
            SteamDeckCompat::Playable => return Some((t("manage.deals.deck_playable"), true)),
            _ => {}
        }
    }
    if let Some(tier) = proton
        && !matches!(tier, ProtonDbTier::Unknown | ProtonDbTier::Pending)
    {
        return Some((
            format!("Proton {}", tier.label()).into(),
            matches!(tier, ProtonDbTier::Native | ProtonDbTier::Platinum),
        ));
    }
    None
}

impl DealsSection {
    pub(super) fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        compact_modal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = rems(20.);
        let art = p
            .cover_horizontal
            .clone()
            .or_else(|| p.cover_vertical.clone())
            .and_then(|url| art_img(&url, physical_width(width, window).min(480), false, cx));
        let (secondary, primary, warning, success, muted) = {
            let theme = cx.theme();
            (
                theme.secondary,
                theme.primary,
                theme.warning,
                theme.success,
                theme.muted_foreground,
            )
        };

        let percent = discount_percent(p);
        let selected = self.selected_deal_id.as_deref() == Some(p.id.as_str());
        let cache = self.cache.read(cx);
        let eff_steam_id =
            deal_effective_steam_id(p, &cache.resolved_steam_ids).map(str::to_string);
        let proton = eff_steam_id
            .as_deref()
            .and_then(|id| cache.protondb.get(id).copied());
        let deck = eff_steam_id
            .as_deref()
            .and_then(|id| cache.steam_deck.get(id).copied());
        let compat = card_compat_label(deck, proton);
        let wish_source = (self.scope_tab == DealsScopeTab::Wishlist)
            .then(|| {
                self.wishlist_entry_for(p, eff_steam_id.as_deref(), cx)
                    .map(|e| e.source)
            })
            .flatten();

        let divergent_cur = has_divergent_currency(p, region);
        let extra_stores = self
            .alt_offers
            .get(&p.id)
            .map_or(0, |v| v.len().saturating_sub(1));
        let is_low = p.is_historical_low;
        let art_selector = format!("deal-grid-art-{}", p.id);
        let p_click = p.clone();
        let low_tip = t("manage.deals.historical_low");

        let has_signals = p.steam_review_pct.is_some() || compat.is_some() || p.is_dlc;

        card(cx)
            .id(ElementId::Name(format!("deal-grid-{}", p.id).into()))
            .debug_selector(move || art_selector.clone())
            .h(rems(17.2))
            .p_0()
            .gap_0()
            .overflow_hidden()
            .cursor_pointer()
            .when(selected, |c| c.border_color(warning.opacity(0.75)))
            .hover(move |s| {
                s.border_color(if selected {
                    warning.opacity(0.88)
                } else {
                    primary.opacity(0.52)
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_deal(&p_click, region, compact_modal, window, cx);
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(9.8))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(secondary)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|el| match art {
                                Some(img) => el.child(img.size_full().object_fit(ObjectFit::Cover)),
                                None => el.child(icon_halo(IconName::Tag, primary, rems(2.2), cx)),
                            }),
                    )
                    // Wishlist origin pill only when browsing the Wishlist tab
                    .when_some(wish_source, |el, src| {
                        let lbl = match src {
                            WishlistSource::Steam => "Steam",
                            WishlistSource::Gog => "GOG",
                            WishlistSource::Local => "Local",
                        };
                        el.child(
                            h_flex()
                                .absolute()
                                .top_2()
                                .left_2()
                                .gap_1()
                                .items_center()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(black().opacity(0.82))
                                .border_1()
                                .border_color(warning.opacity(0.55))
                                .text_xs()
                                .font_bold()
                                .text_color(warning)
                                .child(Icon::new(IconName::StarFill).xsmall())
                                .child(lbl),
                        )
                    })
                    // Bottom-left store badge
                    .child(
                        h_flex()
                            .absolute()
                            .bottom_2()
                            .left_2()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .bg(black().opacity(0.80))
                            .border_1()
                            .border_color(white().opacity(0.14))
                            .text_xs()
                            .font_semibold()
                            .text_color(white())
                            .child(store_short_label(p.store, p.store_name.as_deref())),
                    )
                    // Top-right discount pill + compact trophy icon when at historical low
                    .child(
                        h_flex()
                            .absolute()
                            .top_2()
                            .right_2()
                            .gap_1()
                            .items_center()
                            .when(is_low, |row| {
                                row.child(
                                    h_flex()
                                        .id(ElementId::Name(format!("deal-low-{}", p.id).into()))
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(black().opacity(0.86))
                                        .border_1()
                                        .border_color(warning.opacity(0.70))
                                        .text_color(warning)
                                        .tooltip(move |w, cx| {
                                            wrapped_tooltip(low_tip.clone(), w, cx)
                                        })
                                        .child(Icon::new(IconName::Trophy).xsmall()),
                                )
                            })
                            .when(percent > 0, |row| {
                                row.child(discount_pill(percent, is_low, true, cx))
                            }),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .p_3()
                    .gap_1p5()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .truncate()
                                    .child(p.title.clone()),
                            )
                            .when(has_signals, |col| {
                                col.child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(muted)
                                        .when_some(p.steam_review_pct, |r, pct| {
                                            r.child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(success)
                                                    .child(format!("{pct}% Steam")),
                                            )
                                        })
                                        .when_some(compat, |r, (lbl, good)| {
                                            r.child(
                                                div()
                                                    .font_semibold()
                                                    .text_color(if good {
                                                        success
                                                    } else {
                                                        warning
                                                    })
                                                    .truncate()
                                                    .child(lbl),
                                            )
                                        })
                                        .when(p.is_dlc, |r| {
                                            r.child(div().text_color(muted).child("DLC"))
                                        }),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .pt_2()
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if selected { warning } else { muted })
                                    .when(extra_stores > 0, |el| {
                                        let n = extra_stores.to_string();
                                        el.child(t_args(
                                            "manage.deals.more_stores",
                                            &[("count", &n)],
                                        ))
                                    }),
                            )
                            .child(render_price_group(p, divergent_cur, false, cx)),
                    ),
            )
            .into_any_element()
    }
}
