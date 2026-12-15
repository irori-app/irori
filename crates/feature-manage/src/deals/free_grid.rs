//! Full-width 16:9 card grid for the `Free` (`Grátis`) sub-tab.
//! Only renders currently claimable freebies (zero "Coming soon" entries)
//! across Epic Games, Steam, GOG, itch.io, and Prime Gaming.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, black, div, rems, white,
};
use irori_core::util::parse_rfc3339;
use irori_extras::discounts::{FreeGame, FreeStore};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::card;

use super::{open_free_url, tonal_button_variant};

/// Format remaining countdown (`18h 42m` when `< 48h`), otherwise localized date.
pub(super) fn format_free_ends(raw: &str) -> (SharedString, bool) {
    let now = i64::try_from(irori_core::util::unix_now()).unwrap_or(i64::MAX);
    if let Some(end_ts) = parse_rfc3339(raw.trim()) {
        let secs = end_ts.saturating_sub(now);
        if secs > 0 && secs < 48 * 3600 {
            let hours = secs / 3600;
            let mins = (secs % 3600) / 60;
            let text = if hours > 0 {
                format!("{hours}h {mins:02}m")
            } else {
                format!("{}m", mins.max(1))
            };
            return (text.into(), true);
        }
    }
    let day = irori_ui::dates::localized_day(raw);
    (t_args("manage.deals.free.until", &[("date", &day)]), false)
}

pub(super) fn render_free_grid(
    free_games: &[FreeGame],
    cols: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (muted, secondary, success, primary, prime_tone, mono) = {
        let theme = cx.theme();
        (
            theme.muted_foreground,
            theme.secondary,
            theme.success,
            theme.primary,
            theme.magenta,
            theme.mono_font_family.clone(),
        )
    };

    if free_games.is_empty() {
        return v_flex()
            .w_full()
            .py_8()
            .items_center()
            .gap_2()
            .child(icon_halo(IconName::Sparkles, muted, rems(2.5), cx))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("manage.deals.free.empty")),
            )
            .into_any_element();
    }

    let mut rows: Vec<AnyElement> = Vec::new();
    for chunk in free_games.chunks(cols.max(1)) {
        let mut row = h_flex().w_full().gap_3().items_stretch();
        for g in chunk {
            let is_prime = g.store == FreeStore::Prime;
            let accent = if is_prime { prime_tone } else { success };
            let width = rems(20.);
            let art = g
                .image_url
                .as_deref()
                .and_then(|url| art_img(url, physical_width(width, window).min(480), false, cx));
            let ends_info = g.ends_at.as_deref().map(format_free_ends);
            let card_url = g.claim_url.clone();
            let claim_url = g.claim_url.clone();
            let store = g.store;
            let card_steam_id = g.steam_app_id.clone();
            let steam_app_id = g.steam_app_id.clone();
            let claim_selector = format!("free-claim-{}", g.id);

            row =
                row.child(
                    card(cx)
                        .id(ElementId::Name(format!("free-{}", g.id).into()))
                        .flex_1()
                        .min_w_0()
                        .p_0()
                        .gap_0()
                        .overflow_hidden()
                        .cursor_pointer()
                        .border_color(accent.opacity(0.38))
                        .hover(move |s| s.border_color(accent.opacity(0.72)))
                        .on_click(move |_, window, cx| {
                            open_free_url(store, &card_url, card_steam_id.as_deref(), window, cx);
                        })
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(rems(10.0))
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
                                            Some(img) => el.child(
                                                img.size_full().object_fit(ObjectFit::Cover),
                                            ),
                                            None => el.child(icon_halo(
                                                IconName::Sparkles,
                                                accent,
                                                rems(2.3),
                                                cx,
                                            )),
                                        }),
                                )
                                .when(is_prime, |el| {
                                    el.child(
                                        h_flex()
                                            .absolute()
                                            .top_2()
                                            .right_2()
                                            .px_2p5()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(black().opacity(0.84))
                                            .border_1()
                                            .border_color(accent.opacity(0.65))
                                            .text_xs()
                                            .font_bold()
                                            .text_color(accent)
                                            .child(t("manage.deals.free.prime_badge")),
                                    )
                                })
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
                                        .child(g.store.display_name()),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .p_3()
                                .gap_2p5()
                                .justify_between()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_bold()
                                        .truncate()
                                        .child(g.title.clone()),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .pt_2()
                                        .border_t_1()
                                        .border_color(hairline_color(cx))
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .gap_1p5()
                                                .min_w_0()
                                                .items_center()
                                                .when_some(g.original_price.as_ref(), |r, price| {
                                                    r.child(
                                                        div()
                                                            .font_family(mono.clone())
                                                            .text_xs()
                                                            .line_through()
                                                            .text_color(muted)
                                                            .flex_shrink_0()
                                                            .child(price.clone()),
                                                    )
                                                })
                                                .when_some(ends_info, |r, (when, urgent)| {
                                                    r.child(
                                                        div()
                                                            .font_family(mono.clone())
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(if urgent {
                                                                primary
                                                            } else {
                                                                muted
                                                            })
                                                            .truncate()
                                                            .child(when),
                                                    )
                                                }),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("free-claim-{}", g.id).into(),
                                            ))
                                            .debug_selector(move || claim_selector.clone())
                                            .small()
                                            .rounded_full()
                                            .custom(tonal_button_variant(accent, cx))
                                            .border_1()
                                            .border_color(accent.opacity(0.55))
                                            .icon(IconName::ExternalLink)
                                            .label(t("manage.deals.free.claim"))
                                            .on_click(move |_, window, cx| {
                                                cx.stop_propagation();
                                                open_free_url(
                                                    store,
                                                    &claim_url,
                                                    steam_app_id.as_deref(),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                ),
                        ),
                );
        }
        for _ in chunk.len()..cols.max(1) {
            row = row.child(div().flex_1().min_w_0());
        }
        rows.push(row.into_any_element());
    }

    v_flex().w_full().gap_3().children(rows).into_any_element()
}
