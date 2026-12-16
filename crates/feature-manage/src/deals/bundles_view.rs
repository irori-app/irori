//! Full-width grid view for the `Bundles` sub-tab (official PC game bundles
//! sourced from the IsThereAnyDeal `/bundles/v1` feed).

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, rems,
};
use irori_extras::discounts::{self, DealBundle};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::card;

use super::free_grid::format_free_ends;
use super::{DealsSection, neutral_badge, open_external_url, tonal_button_variant};

const PREVIEW_GAMES: usize = 4;

pub(super) fn render_bundles_grid(
    bundles: &[DealBundle],
    cols: usize,
    expanded: &HashSet<String>,
    view: WeakEntity<DealsSection>,
    cx: &App,
) -> AnyElement {
    let (primary, muted, fg, mono) = {
        let theme = cx.theme();
        (
            theme.primary,
            theme.muted_foreground,
            theme.foreground,
            theme.mono_font_family.clone(),
        )
    };

    if bundles.is_empty() {
        return v_flex()
            .w_full()
            .py_8()
            .items_center()
            .gap_2p5()
            .child(icon_halo(IconName::Package, muted, rems(2.5), cx))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("manage.deals.bundles.empty")),
            )
            .child(
                Button::new("deals-bundles-open-itad")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .label(t("manage.deals.bundles.browse_itad"))
                    .on_click(|_, _, cx| {
                        open_external_url(discounts::itad_browse_url(), cx);
                    }),
            )
            .into_any_element();
    }

    let mut rows: Vec<AnyElement> = Vec::new();
    for chunk in bundles.chunks(cols.max(1)) {
        let mut row = h_flex().w_full().gap_3().items_stretch();
        for b in chunk {
            let price_text = b.min_price_cents.map(|c| {
                let cur = if b.currency.trim().is_empty() {
                    "USD"
                } else {
                    b.currency.as_str()
                };
                discounts::format_money(c as f64 / 100.0, cur)
            });
            let ends_info = b.ends_at.as_deref().map(format_free_ends);
            let card_url = b.url.clone();
            let btn_url = b.url.clone();
            let is_expanded = expanded.contains(&b.id);
            let shown_n = if is_expanded {
                b.games.len()
            } else {
                b.games.len().min(PREVIEW_GAMES)
            };
            let extra_games = b.total_games.saturating_sub(shown_n);
            let can_toggle = b.games.len() > PREVIEW_GAMES;
            let toggle_id = b.id.clone();
            let v_toggle = view.clone();
            let total_s = b.total_games.to_string();
            let extra_s = extra_games.to_string();

            row = row.child(
                card(cx)
                    .id(ElementId::Name(format!("bundle-{}", b.id).into()))
                    .flex_1()
                    .min_w_0()
                    .p_3p5()
                    .gap_3()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |s| s.border_color(primary.opacity(0.50)))
                    .on_click(move |_, _, cx| open_external_url(&card_url, cx))
                    .child(
                        v_flex()
                            .gap_2p5()
                            .min_w_0()
                            // Store + total game count header
                            .child(
                                v_flex()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_bold()
                                                    .text_color(primary)
                                                    .truncate()
                                                    .child(b.store.clone()),
                                            )
                                            .when(b.total_games > 0, |r| {
                                                r.child(
                                                    neutral_badge(cx)
                                                        .flex_shrink_0()
                                                        .child(
                                                            Icon::new(IconName::Package).xsmall(),
                                                        )
                                                        .child(t_args(
                                                            "manage.deals.bundles.games_count",
                                                            &[("count", &total_s)],
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_bold()
                                            .line_clamp(2)
                                            .child(b.title.clone()),
                                    ),
                            )
                            // Clean vertical game preview list (uniform height, zero chip clutter)
                            .when(!b.games.is_empty(), |col| {
                                col.child(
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
                                                        .bg(primary.opacity(0.60)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(fg.opacity(0.88))
                                                        .truncate()
                                                        .child(g.clone()),
                                                )
                                        }))
                                        .when(can_toggle || extra_games > 0, |list| {
                                            let toggle_lbl = if is_expanded {
                                                t("manage.deals.bundles.show_less")
                                            } else {
                                                t_args(
                                                    "manage.deals.bundles.more_games",
                                                    &[("count", &extra_s)],
                                                )
                                            };
                                            list.child(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("bundle-toggle-{}", b.id).into(),
                                                    ))
                                                    .pl_3()
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(if can_toggle {
                                                        primary
                                                    } else {
                                                        muted
                                                    })
                                                    .when(can_toggle, |el| {
                                                        el.cursor_pointer().on_click(
                                                            move |_, _, cx| {
                                                                cx.stop_propagation();
                                                                let id = toggle_id.clone();
                                                                let _ = v_toggle.update(
                                                                    cx,
                                                                    |this, cx| {
                                                                        if !this
                                                                            .expanded_bundles
                                                                            .remove(&id)
                                                                        {
                                                                            this.expanded_bundles
                                                                                .insert(id);
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                );
                                                            },
                                                        )
                                                    })
                                                    .child(toggle_lbl),
                                            )
                                        }),
                                )
                            }),
                    )
                    // Value-focused footer: From price | countdown + tonal Open CTA
                    .child(
                        h_flex()
                            .w_full()
                            .pt_2p5()
                            .border_t_1()
                            .border_color(hairline_color(cx))
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(match price_text {
                                Some(price) => v_flex()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(t("manage.deals.bundles.from")),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_sm()
                                            .font_bold()
                                            .child(price),
                                    )
                                    .into_any_element(),
                                None => div().into_any_element(),
                            })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_shrink_0()
                                    .when_some(ends_info, |r, (when, urgent)| {
                                        r.child(
                                            div()
                                                .font_family(mono.clone())
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(if urgent { primary } else { muted })
                                                .child(when),
                                        )
                                    })
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("bundle-open-{}", b.id).into(),
                                        ))
                                        .xsmall()
                                        .rounded_full()
                                        .custom(tonal_button_variant(primary, cx))
                                        .border_1()
                                        .border_color(primary.opacity(0.45))
                                        .icon(IconName::ExternalLink)
                                        .label(t("manage.deals.bundles.view"))
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                open_external_url(&btn_url, cx);
                                            },
                                        ),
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
