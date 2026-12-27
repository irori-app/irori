//! Card grids and shared visual primitives (badges, covers, price groups,
//! empty states) for `Stores -> Deals`: deal cards, freebies, and bundles.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement as _,
    ObjectFit, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, WeakEntity, Window, black, div, rems, white,
};
use irori_core::sort_key;
use irori_core::util::parse_rfc3339;
use irori_extras::discounts::{self, CatalogProduct, DealBundle, DealsRegion, FreeGame, FreeStore};
use irori_extras::wiki::ProtonDbTier;
use irori_services_discover::deals_wishlist::WishlistSource;
use irori_ui::components::{
    CapsuleBtnVariant, Pill, StoreLogo, art_img, physical_width, protondb_icon, protondb_tier_fg,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, card, muted_xs, row_between, title_sm, wrapped_tooltip};

use super::{
    DealsScopeTab, DealsSection, discount_percent, display_money, has_divergent_currency,
    is_deal_owned, open_external_url, open_free_url, product_cover_url, store_short_label,
};

const PREVIEW_GAMES: usize = 4;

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

pub(super) fn mono_xs(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .text_xs()
        .child(label.into())
}

pub(super) fn cover_art_el(
    url: Option<&str>,
    size_cap: (f32, u32),
    fallback: (IconName, Hsla, f32),
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let px_w = physical_width(rems(size_cap.0), window).min(size_cap.1);
    match url.and_then(|u| art_img(u, px_w, false, cx)) {
        Some(img) => img
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => icon_halo(fallback.0, fallback.1, rems(fallback.2), cx).into_any_element(),
    }
}

pub(super) fn empty_state_box(
    icon: IconName,
    message: SharedString,
    action: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let muted = UiColors::of(cx).muted;
    v_flex()
        .w_full()
        .py_8()
        .items_center()
        .gap_2p5()
        .child(icon_halo(icon, muted, rems(2.5), cx))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(muted)
                .child(message),
        )
        .children(action)
        .into_any_element()
}

fn signal_tag(icon: Icon, label: impl Into<SharedString>, color: Hsla) -> AnyElement {
    h_flex()
        .gap_1()
        .items_center()
        .flex_shrink_0()
        .text_xs()
        .font_semibold()
        .text_color(color)
        .child(icon.size(rems(0.75)))
        .child(label.into())
        .into_any_element()
}

pub(super) fn render_steam_review_badge(pct: u8, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let col = match pct {
        70.. => c.success,
        40.. => c.warning,
        _ => c.danger,
    };
    signal_tag(StoreLogo::Steam.icon(), format!("{pct}%"), col)
}

pub(super) fn render_proton_badge(tier: ProtonDbTier, cx: &App) -> Option<AnyElement> {
    if matches!(tier, ProtonDbTier::Pending | ProtonDbTier::Unknown) {
        return None;
    }
    let c = UiColors::of(cx);
    let col = protondb_tier_fg(tier.label(), &[c.bg, c.secondary], cx);
    Some(signal_tag(protondb_icon(), tier.label(), col))
}

fn art_overlay_pill(border: Hsla, fg: Hsla, bold: bool) -> Div {
    let p = h_flex()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(black().opacity(0.84))
        .border_1()
        .border_color(border)
        .text_xs()
        .text_color(fg);
    if bold {
        p.font_bold()
    } else {
        p.font_semibold()
    }
}

fn tonal_link_button(
    id: ElementId,
    tone: Hsla,
    label: SharedString,
    small: bool,
    cx: &App,
) -> Button {
    let t = cx.theme();
    let fg = legible(
        tone,
        &[t.background, t.secondary, t.popover],
        TEXT_CONTRAST,
        cx,
    );
    let v = ButtonCustomVariant::new(cx)
        .color(tone.opacity(0.16))
        .foreground(fg)
        .hover(tone.opacity(0.24))
        .active(tone.opacity(0.30))
        .shadow(false);
    let b = Button::new(id)
        .rounded_full()
        .custom(v)
        .border_1()
        .border_color(tone.opacity(if small { 0.55 } else { 0.45 }))
        .icon(IconName::ExternalLink)
        .label(label);
    if small { b.small() } else { b.xsmall() }
}

fn render_price_group(p: &CatalogProduct, div_cur: Option<String>, cx: &App) -> Div {
    let c = UiColors::of(cx);
    let mono = cx.theme().mono_font_family.clone();
    let final_txt = display_money(p.price.final_money.as_ref(), &p.price.r#final);
    let base_txt = (!p.price.base.is_empty() || p.price.base_money.is_some())
        .then(|| display_money(p.price.base_money.as_ref(), &p.price.base))
        .filter(|s| !s.is_empty());
    h_flex()
        .gap_1p5()
        .items_baseline()
        .flex_shrink_0()
        .when_some(base_txt, |r, b| {
            r.child(mono_xs(b, cx).line_through().text_color(c.muted))
        })
        .child(
            div()
                .font_family(mono)
                .text_sm()
                .font_bold()
                .child(final_txt),
        )
        .when_some(div_cur, |r, cur| r.child(Pill::neutral(cur.into())))
}

fn format_free_ends(raw: &str) -> (SharedString, bool) {
    let now = i64::try_from(irori_core::util::unix_now()).unwrap_or(i64::MAX);
    if let Some(end_ts) = parse_rfc3339(raw.trim()) {
        let secs = end_ts.saturating_sub(now);
        if secs > 0 && secs < 48 * 3600 {
            let (h, m) = (secs / 3600, (secs % 3600) / 60);
            let txt = if h > 0 {
                format!("{h}h {m:02}m")
            } else {
                format!("{}m", m.max(1))
            };
            return (txt.into(), true);
        }
    }
    let day = irori_ui::dates::localized_day(raw);
    (t_args("manage.deals.free.until", &[("date", &day)]), false)
}

fn card_cover_stage(
    url: Option<&str>,
    h_rem: f32,
    fallback: (IconName, Hsla, f32),
    store_badge: impl Into<SharedString>,
    window: &Window,
    cx: &mut App,
) -> Div {
    div()
        .relative()
        .w_full()
        .h(rems(h_rem))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(UiColors::of(cx).secondary)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(cover_art_el(url, (20., 480), fallback, window, cx)),
        )
        .child(
            art_overlay_pill(white().opacity(0.14), white(), false)
                .absolute()
                .bottom_2()
                .left_2()
                .child(store_badge.into()),
        )
}

fn card_divider_footer(cx: &App) -> Div {
    row_between()
        .gap_2()
        .pt_2()
        .border_t_1()
        .border_color(UiColors::of(cx).hairline)
}

fn media_card(id: ElementId, cover: Div, top: AnyElement, footer: Div, cx: &App) -> Stateful<Div> {
    card(cx)
        .id(id)
        .p_0()
        .gap_0()
        .overflow_hidden()
        .cursor_pointer()
        .child(cover)
        .child(
            v_flex()
                .flex_1()
                .p_3()
                .gap_2()
                .justify_between()
                .child(top)
                .child(footer),
        )
}

fn ends_badge((when, urgent): (SharedString, bool), c: &UiColors, cx: &App) -> Div {
    mono_xs(when, cx)
        .font_semibold()
        .text_color(if urgent { c.primary } else { c.muted })
        .truncate()
}

fn deal_discount_overlay(p: &CatalogProduct, percent: u32, c: &UiColors, cx: &App) -> AnyElement {
    let pill = if percent > 0 {
        let tone = if p.is_historical_low {
            c.warning
        } else {
            c.success
        };
        art_overlay_pill(
            tone.opacity(if p.is_historical_low { 0.78 } else { 0.52 }),
            tone,
            true,
        )
        .font_family(cx.theme().mono_font_family.clone())
        .when(p.is_historical_low, |r| {
            r.child(Icon::new(IconName::TrendingDown).xsmall())
        })
        .child(format!("-{percent}%"))
    } else {
        art_overlay_pill(c.warning.opacity(0.75), c.warning, true)
            .px_1p5()
            .child(Icon::new(IconName::TrendingDown).xsmall())
    };
    let badge = if p.is_historical_low {
        let low_tip = t("manage.deals.historical_low");
        pill.id(ElementId::Name(format!("deal-low-{}", p.id).into()))
            .tooltip(move |w, cx| wrapped_tooltip(low_tip.clone(), w, cx))
            .into_any_element()
    } else {
        pill.into_any_element()
    };
    h_flex()
        .absolute()
        .top_2()
        .right_2()
        .items_center()
        .child(badge)
        .into_any_element()
}

fn deal_owned_overlay(p: &CatalogProduct, c: &UiColors) -> AnyElement {
    let owned_tip = t("manage.deals.owned");
    let owned_sel = format!("deal-owned-{}", p.id);
    art_overlay_pill(c.success.opacity(0.65), c.success, true)
        .id(ElementId::Name(owned_sel.clone().into()))
        .debug_selector(move || owned_sel.clone())
        .absolute()
        .bottom_2()
        .right_2()
        .p_1()
        .justify_center()
        .flex_shrink_0()
        .tooltip(move |w, cx| wrapped_tooltip(owned_tip.clone(), w, cx))
        .child(Icon::new(IconName::CircleCheck).xsmall())
        .into_any_element()
}

impl DealsSection {
    pub(super) fn render_deal_grid(
        &self,
        p: &CatalogProduct,
        region: &'static DealsRegion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let percent = discount_percent(p);
        let is_owned = is_deal_owned(p, &self.owned);
        let selected = self.selected_deal_id.as_deref() == Some(p.id.as_str());
        let (eff_steam_id, proton_badge) = self.deal_proton_info(p, cx);
        // Leave room for two rows on shorter desktops, even with the hub toolbar.
        let cover_height = (irori_ui::style::visible_size(window).height / window.rem_size()
            * 0.16)
            .clamp(5.5, 10.0);
        let wish = self.wishlist_entry_for(p, eff_steam_id.as_deref(), cx);
        let wish_source = wish
            .as_ref()
            .filter(|_| self.scope_tab == DealsScopeTab::Wishlist)
            .map(|e| e.source);
        let wish_entry = super::wishlist_entry_for_product(p, eff_steam_id.as_deref());
        let wish_btn = crate::common::cap_icon_btn(
            ElementId::Name(format!("deal-wish-{}", p.id).into()),
            gpui_kit::component::Size::Small,
            IconName::Heart,
            t("manage.deals.wishlist.button"),
            cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.toggle_wishlist_entry(wish_entry.clone(), w, cx);
            }),
        );
        let wish_btn = irori_ui::components::CapsuleBtn {
            variant: if wish.is_some() {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Outline
            },
            compact: true,
            debug_id: Some(format!("deal-wish-{}", p.id).into()),
            toggled: Some(wish.is_some()),
            ..wish_btn
        };
        let (art_sel, p_click) = (format!("deal-grid-art-{}", p.id), p.clone());
        let has_signals = p.steam_review_pct.is_some() || proton_badge.is_some() || p.is_dlc;

        let cover = card_cover_stage(
            product_cover_url(p),
            cover_height,
            (IconName::Tag, c.primary, 2.2),
            store_short_label(p.store, p.store_name.as_deref()),
            window,
            cx,
        )
        .child(div().absolute().bottom_2().right_2().child(wish_btn))
        .when_some(wish_source, |el, src| {
            let lbl = match src {
                WishlistSource::Steam => "Steam",
                WishlistSource::Gog => "GOG",
                WishlistSource::Local => "Local",
            };
            el.child(
                art_overlay_pill(c.warning.opacity(0.55), c.warning, true)
                    .absolute()
                    .top_2()
                    .left_2()
                    .child(Icon::new(IconName::StarFill).xsmall())
                    .child(lbl),
            )
        })
        .when(percent > 0 || p.is_historical_low, |el| {
            el.child(deal_discount_overlay(p, percent, &c, cx))
        })
        .when(is_owned, |el| el.child(deal_owned_overlay(p, &c)));

        let extra = self
            .alt_offers
            .get(&p.id)
            .map_or(0, |v| v.len().saturating_sub(1));
        let note = if extra > 0 {
            Some(t_args(
                "manage.deals.more_stores",
                &[("count", &extra.to_string())],
            ))
        } else if p.product_type == "wishlist_upcoming" {
            Some(t("manage.deals.wishlist.coming_soon"))
        } else if p.product_type == "wishlist_regular" {
            Some(t("manage.deals.wishlist.regular_price"))
        } else {
            None
        };
        let top = v_flex()
            .gap_1()
            .min_w_0()
            .child(title_sm(p.title.clone()).font_bold())
            .when(has_signals, |col| {
                col.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w_0()
                        .text_xs()
                        .text_color(c.muted)
                        .when_some(p.steam_review_pct, |r, pct| {
                            r.child(render_steam_review_badge(pct, cx))
                        })
                        .children(proton_badge)
                        .when(p.is_dlc, |r| r.child("DLC")),
                )
            })
            .into_any_element();
        let footer = card_divider_footer(cx)
            .items_baseline()
            .child(
                div()
                    .text_xs()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .text_color(if selected { c.warning } else { c.muted })
                    .children(note),
            )
            .when(!p.price.r#final.trim().is_empty(), |row| {
                row.child(render_price_group(p, has_divergent_currency(p, region), cx))
            });

        media_card(
            ElementId::Name(format!("deal-grid-{}", p.id).into()),
            cover,
            top,
            footer,
            cx,
        )
        .debug_selector(move || art_sel.clone())
        .h(rems(cover_height + 6.3))
        .when(selected, |el| el.border_color(c.warning.opacity(0.75)))
        .hover(move |s| {
            s.border_color(if selected {
                c.warning.opacity(0.88)
            } else {
                c.primary.opacity(0.52)
            })
        })
        .on_click(cx.listener(move |this, _, w, cx| {
            this.select_deal(&p_click, region, w, cx);
        }))
        .into_any_element()
    }
}

fn card_rows(cards: Vec<AnyElement>, cols: usize) -> AnyElement {
    let stride = cols.max(1);
    let mut iter = cards.into_iter().peekable();
    let mut rows = Vec::new();
    while iter.peek().is_some() {
        let mut row = h_flex().w_full().gap_3().items_stretch();
        let mut count = 0;
        for card in iter.by_ref().take(stride) {
            row = row.child(card);
            count += 1;
        }
        for _ in count..stride {
            row = row.child(div().flex_1().min_w_0());
        }
        rows.push(row.into_any_element());
    }
    v_flex().w_full().gap_3().children(rows).into_any_element()
}

fn render_free_card(g: &FreeGame, window: &Window, cx: &mut App) -> AnyElement {
    let c = UiColors::of(cx);
    let is_prime = g.store == FreeStore::Prime;
    let accent = if is_prime {
        cx.theme().magenta
    } else {
        c.success
    };
    let ends_info = g.ends_at.as_deref().map(format_free_ends);
    let (card_url, claim_url) = (g.claim_url.clone(), g.claim_url.clone());
    let (card_sid, claim_sid) = (g.steam_app_id.clone(), g.steam_app_id.clone());
    let (store, claim_sel) = (g.store, format!("free-claim-{}", g.id));

    let cover = card_cover_stage(
        g.image_url.as_deref(),
        10.0,
        (IconName::Sparkles, accent, 2.3),
        g.store.display_name(),
        window,
        cx,
    )
    .when(is_prime, |el| {
        el.child(
            art_overlay_pill(accent.opacity(0.65), accent, true)
                .absolute()
                .top_2()
                .right_2()
                .px_2p5()
                .child(t("manage.deals.free.prime_badge")),
        )
    });
    let meta = h_flex()
        .gap_1p5()
        .min_w_0()
        .items_center()
        .when_some(g.original_price.as_ref(), |r, p| {
            r.child(
                mono_xs(p.clone(), cx)
                    .line_through()
                    .text_color(c.muted)
                    .flex_shrink_0(),
            )
        })
        .when_some(ends_info, |r, info| r.child(ends_badge(info, &c, cx)));
    let claim_btn = tonal_link_button(
        ElementId::Name(format!("free-claim-{}", g.id).into()),
        accent,
        t("manage.deals.free.claim"),
        true,
        cx,
    )
    .debug_selector(move || claim_sel.clone())
    .on_click(move |_, w, cx| {
        cx.stop_propagation();
        open_free_url(store, &claim_url, claim_sid.as_deref(), w, cx);
    });
    media_card(
        ElementId::Name(format!("free-{}", g.id).into()),
        cover,
        title_sm(g.title.clone()).font_bold().into_any_element(),
        card_divider_footer(cx).child(meta).child(claim_btn),
        cx,
    )
    .flex_1()
    .min_w_0()
    .border_color(accent.opacity(0.38))
    .hover(move |s| s.border_color(accent.opacity(0.72)))
    .on_click(move |_, w, cx| open_free_url(store, &card_url, card_sid.as_deref(), w, cx))
    .into_any_element()
}

pub(super) fn render_free_grid(
    free_games: &[FreeGame],
    cols: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if free_games.is_empty() {
        return empty_state_box(IconName::Sparkles, t("manage.deals.free.empty"), None, cx);
    }
    let cards = free_games
        .iter()
        .map(|g| render_free_card(g, window, cx))
        .collect();
    card_rows(cards, cols)
}

fn render_bundle_card(
    b: &DealBundle,
    expanded: &HashSet<String>,
    view: &WeakEntity<DealsSection>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let price_text = b.min_price_cents.map(|cents| {
        let cur = if b.currency.trim().is_empty() {
            "USD"
        } else {
            b.currency.as_str()
        };
        discounts::format_money(cents as f64 / 100.0, cur)
    });
    let ends_info = b.ends_at.as_deref().map(format_free_ends);
    let (card_url, btn_url) = (b.url.clone(), b.url.clone());
    let is_expanded = expanded.contains(&b.id);
    let shown_n = if is_expanded {
        b.games.len()
    } else {
        b.games.len().min(PREVIEW_GAMES)
    };
    let extra_games = b.total_games.saturating_sub(shown_n);
    let can_toggle = b.games.len() > PREVIEW_GAMES;

    let header = v_flex()
        .gap_1()
        .min_w_0()
        .child(
            row_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(c.primary)
                        .truncate()
                        .child(b.store.clone()),
                )
                .when(b.total_games > 0, |r| {
                    let n = b.total_games.to_string();
                    r.child(
                        Pill::neutral(t_args("manage.deals.bundles.games_count", &[("count", &n)]))
                            .icon(IconName::Package),
                    )
                }),
        )
        .child(
            div()
                .text_sm()
                .font_bold()
                .line_clamp(2)
                .child(b.title.clone()),
        );

    let toggle_el = (can_toggle || extra_games > 0).then(|| {
        let lbl = if is_expanded {
            t("manage.deals.bundles.show_less")
        } else {
            t_args(
                "manage.deals.bundles.more_games",
                &[("count", &extra_games.to_string())],
            )
        };
        let (toggle_id, v_toggle) = (b.id.clone(), view.clone());
        div()
            .id(ElementId::Name(format!("bundle-toggle-{}", b.id).into()))
            .pl_3()
            .text_xs()
            .font_medium()
            .text_color(if can_toggle { c.primary } else { c.muted })
            .when(can_toggle, |el| {
                el.cursor_pointer().on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let id = toggle_id.clone();
                    let _ = v_toggle.update(cx, |this, cx| {
                        if !this.expanded_bundles.remove(&id) {
                            this.expanded_bundles.insert(id);
                        }
                        cx.notify();
                    });
                })
            })
            .child(lbl)
    });

    let game_list = (!b.games.is_empty()).then(|| {
        v_flex()
            .gap_1()
            .min_w_0()
            .children(b.games.iter().take(shown_n).map(|g| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .size_1()
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(c.primary.opacity(0.60)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.fg.opacity(0.88))
                            .truncate()
                            .child(g.clone()),
                    )
            }))
            .children(toggle_el)
    });

    let price_col = div().children(price_text.map(|price| {
        v_flex()
            .gap_0p5()
            .min_w_0()
            .child(muted_xs(t("manage.deals.bundles.from"), cx))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_sm()
                    .font_bold()
                    .child(price),
            )
    }));
    let view_btn = tonal_link_button(
        ElementId::Name(format!("bundle-open-{}", b.id).into()),
        c.primary,
        t("manage.deals.bundles.view"),
        false,
        cx,
    )
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        open_external_url(&btn_url, cx);
    });
    let footer = card_divider_footer(cx).pt_2p5().child(price_col).child(
        h_flex()
            .gap_2()
            .items_center()
            .flex_shrink_0()
            .when_some(ends_info, |r, info| r.child(ends_badge(info, &c, cx)))
            .child(view_btn),
    );

    card(cx)
        .id(ElementId::Name(format!("bundle-{}", b.id).into()))
        .flex_1()
        .min_w_0()
        .p_3p5()
        .gap_3()
        .justify_between()
        .cursor_pointer()
        .hover(move |s| s.border_color(c.primary.opacity(0.50)))
        .on_click(move |_, _, cx| open_external_url(&card_url, cx))
        .child(
            v_flex()
                .gap_2p5()
                .min_w_0()
                .child(header)
                .children(game_list),
        )
        .child(footer)
        .into_any_element()
}

pub(super) fn render_bundles_grid(
    bundles: &[DealBundle],
    cols: usize,
    expanded: &HashSet<String>,
    view: WeakEntity<DealsSection>,
    cx: &App,
) -> AnyElement {
    if bundles.is_empty() {
        let browse = cap_btn(
            "deals-bundles-open-itad",
            CapsuleBtnVariant::Outline,
            Some(IconName::ExternalLink),
            t("manage.deals.bundles.browse_itad"),
            |_, _, cx| open_external_url(discounts::itad_browse_url(), cx),
        )
        .into_any_element();
        return empty_state_box(
            IconName::Package,
            t("manage.deals.bundles.empty"),
            Some(browse),
            cx,
        );
    }
    let cards = bundles
        .iter()
        .map(|b| render_bundle_card(b, expanded, &view, cx))
        .collect();
    card_rows(cards, cols)
}
