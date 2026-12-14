//! Full-width grid view for the `Bundles` sub-tab (official PC game bundles
//! sourced from the IsThereAnyDeal `/bundles/v1` feed).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, rems,
};
use irori_extras::discounts::{self, DealBundle};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};

use crate::common::card;

use super::{neutral_badge, open_external_url};

pub(super) fn render_bundles_grid(bundles: &[DealBundle], cols: usize, cx: &App) -> AnyElement {
    let (primary, muted, mono) = {
        let theme = cx.theme();
        (
            theme.primary,
            theme.muted_foreground,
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
            let ends_text = b.ends_at.as_deref().map(|raw| {
                let day = irori_ui::dates::localized_day(raw);
                t_args("manage.deals.free.until", &[("date", &day)])
            });
            let url = b.url.clone();
            let extra_games = b.total_games.saturating_sub(b.games.len().min(6));
            let extra_s = extra_games.to_string();

            row = row.child(
                card(cx)
                    .id(ElementId::Name(format!("bundle-{}", b.id).into()))
                    .flex_1()
                    .min_w_0()
                    .p_0()
                    .gap_0()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .w_full()
                            .p_3()
                            .gap_2()
                            .items_start()
                            .justify_between()
                            .bg(primary.opacity(0.08))
                            .border_b_1()
                            .border_color(hairline_color(cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_bold()
                                            .text_color(primary)
                                            .truncate()
                                            .child(b.store.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_bold()
                                            .line_clamp(2)
                                            .child(b.title.clone()),
                                    ),
                            )
                            .when_some(price_text, |el, price| {
                                el.child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_sm()
                                        .font_bold()
                                        .flex_shrink_0()
                                        .child(price),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .p_3()
                            .gap_3()
                            .justify_between()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .children(
                                        b.games
                                            .iter()
                                            .take(6)
                                            .map(|g| neutral_badge(cx).child(g.clone())),
                                    )
                                    .when(extra_games > 0, |row| {
                                        row.child(neutral_badge(cx).child(t_args(
                                            "manage.deals.bundles.more_games",
                                            &[("count", &extra_s)],
                                        )))
                                    }),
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
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .when_some(ends_text, |el, txt| el.child(txt)),
                                    )
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("bundle-open-{}", b.id).into(),
                                        ))
                                        .primary()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::ExternalLink)
                                        .label(t("manage.deals.bundles.view"))
                                        .on_click(move |_, _, cx| open_external_url(&url, cx)),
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
