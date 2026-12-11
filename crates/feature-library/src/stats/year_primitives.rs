//! Shared obsidian-glass tactile primitives for the Year in review stories
//! and chrome: eyebrows, display type, translucent cards and capsules, bar
//! charts with tooltips, covers and formatting helpers.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::LibrarySnapshot;
use irori_ui::components::{BackdropInk, GameCover};
use irori_ui::i18n::{t, t_args};

use super::text;
use super::year::{GameYear, YearReview};

/// Height of the bar charts, in rem.
const CHART_REM: f32 = 10.5;

/// Optional header drawn inside a bar chart's glass card.
pub(super) struct ChartHeader {
    pub title: SharedString,
    pub badge: Option<SharedString>,
}

/// Colour palette passed to [`columns`].
#[derive(Clone, Copy)]
pub(super) struct ColumnColors {
    pub strong: Hsla,
    pub quiet: Hsla,
    pub ink: BackdropInk,
}

/// A game's title, or its app name once it left the library.
pub(super) fn title(id: &GameId, snapshot: &LibrarySnapshot) -> SharedString {
    snapshot
        .get(id)
        .map_or_else(|| id.app_name.to_string(), |g| g.title.clone())
        .into()
}

/// A share of the year as a whole percent; "<1%" for a sliver.
pub(super) fn percent(share: f32) -> String {
    let pct = (share * 100.).round() as u32;
    if pct == 0 && share > 0. {
        "<1%".into()
    } else {
        format!("{pct}%")
    }
}

/// The accent over the backdrop: the theme's primary, held legible.
pub(super) fn accent(ink: BackdropInk, cx: &App) -> Hsla {
    irori_ui::style::legible(
        cx.theme().primary,
        &ink.surfaces,
        irori_ui::style::TEXT_CONTRAST,
        cx,
    )
}

/// Translucent obsidian glass card with hairline border and 1 px top specular
/// rim highlight.
pub(super) fn glass_card(ink: BackdropInk) -> Div {
    v_flex()
        .relative()
        .overflow_hidden()
        .rounded_xl()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.text.opacity(0.13))
        .child(
            div()
                .absolute()
                .top_0()
                .left(rems(0.75))
                .right(rems(0.75))
                .h(px(1.))
                .bg(ink.text.opacity(0.08)),
        )
}

/// Translucent obsidian glass capsule pill for compact stats and tags.
pub(super) fn glass_pill(ink: BackdropInk) -> Div {
    h_flex()
        .items_center()
        .gap_1p5()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(ink.panel)
        .border_1()
        .border_color(ink.text.opacity(0.14))
}

/// The small caption over a story: an accent pill bar beside uppercase text.
pub(super) fn eyebrow(text: SharedString, accent_color: Hsla, ink: BackdropInk) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .text_xs()
        .font_bold()
        .text_color(ink.muted)
        .child(div().w(rems(1.5)).h(px(2.)).rounded_full().bg(accent_color))
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
}

/// A story's headline in display type.
pub(super) fn display(text: impl Into<SharedString>, size: f32) -> AnyElement {
    div()
        .text_size(rems(size))
        .line_height(relative(1.05))
        .font_extrabold()
        .child(text.into())
        .into_any_element()
}

/// A line of supporting text under a headline.
pub(super) fn lede(text: impl Into<SharedString>, ink: BackdropInk) -> AnyElement {
    div()
        .text_xl()
        .text_color(ink.muted)
        .child(text.into())
        .into_any_element()
}

/// A figure with its caption, on an obsidian glass card.
pub(super) fn tile(
    value: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    ink: BackdropInk,
) -> AnyElement {
    glass_card(ink)
        .flex_1()
        .min_w(rems(9.))
        .gap_1()
        .p_5()
        .child(
            div()
                .text_size(rems(2.5))
                .line_height(relative(1.))
                .font_extrabold()
                .child(value.into()),
        )
        .child(
            div()
                .text_sm()
                .text_color(ink.panel_muted)
                .child(caption.into()),
        )
        .into_any_element()
}

/// One record card: an accented icon, caption, figure and detail.
pub(super) fn record(
    icon: IconName,
    caption: SharedString,
    value: SharedString,
    detail: SharedString,
    accent_color: Hsla,
    ink: BackdropInk,
) -> AnyElement {
    glass_card(ink)
        .flex_1()
        .min_w(rems(16.))
        .gap_2()
        .p_6()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .text_sm()
                .font_semibold()
                .text_color(ink.panel_muted)
                .child(Icon::new(icon).small().text_color(accent_color))
                .child(caption),
        )
        .child(
            div()
                .text_size(rems(2.75))
                .line_height(relative(1.05))
                .font_extrabold()
                .child(value),
        )
        .child(
            div()
                .text_color(ink.panel_muted)
                .line_clamp(2)
                .child(detail),
        )
        .into_any_element()
}

/// A game's cover, or nothing once it left the library.
pub(super) fn cover(game: Option<&Arc<GameInfo>>, width: f32) -> Option<AnyElement> {
    game.map(|g| {
        GameCover::new(g.clone())
            .width(rems(width))
            .into_any_element()
    })
}

/// A horizontal progress bar `fraction` full.
pub(super) fn bar(fraction: f32, fill: Hsla, track: Hsla) -> AnyElement {
    div()
        .w_full()
        .h(rems(0.45))
        .rounded_full()
        .bg(track)
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(fraction.clamp(0.01, 1.)))
                .bg(fill),
        )
        .into_any_element()
}

/// Vertical bars wrapped in an obsidian glass card, highlighting the peak
/// column in `colors.strong` with an optional peak label and native tooltip
/// on every bar.
pub(super) fn columns(
    id: &'static str,
    values: &[u64],
    header: Option<ChartHeader>,
    peak_label: Option<SharedString>,
    label: impl Fn(usize) -> Option<SharedString>,
    tooltip: impl Fn(usize, u64) -> SharedString,
    colors: ColumnColors,
) -> AnyElement {
    let raw_max = values.iter().copied().max().unwrap_or(0);
    let max = raw_max.max(1);
    let busiest = (raw_max > 0)
        .then(|| values.iter().position(|v| *v == raw_max))
        .flatten();
    let reserve_peak = peak_label.is_some();
    let ink = colors.ink;

    let bars = h_flex()
        .w_full()
        .gap_1()
        .items_end()
        .children(values.iter().enumerate().map(|(ix, value)| {
            let is_peak = Some(ix) == busiest;
            let height = *value as f32 / max as f32;
            let tip = tooltip(ix, *value);
            let bar_el = if *value > 0 {
                div()
                    .w_full()
                    .h(relative(height.max(0.03)))
                    .min_h(px(3.))
                    .rounded_t(px(4.))
                    .bg(if is_peak { colors.strong } else { colors.quiet })
            } else {
                div()
                    .w_full()
                    .h(px(2.))
                    .rounded_full()
                    .bg(ink.text.opacity(0.14))
            };
            v_flex()
                .id((id, ix))
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .when(reserve_peak, |col| {
                    col.child(
                        div()
                            .h(rems(1.))
                            .max_w_full()
                            .truncate()
                            .text_xs()
                            .font_bold()
                            .text_color(colors.strong)
                            .when(is_peak, |d| d.children(peak_label.clone())),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .h(rems(CHART_REM))
                        .flex()
                        .flex_col()
                        .justify_end()
                        .child(bar_el),
                )
                .child(
                    div()
                        .h(rems(1.))
                        .max_w_full()
                        .truncate()
                        .text_xs()
                        .text_color(if is_peak {
                            colors.strong
                        } else {
                            ink.panel_muted
                        })
                        .when(is_peak, |d| d.font_bold())
                        .children(label(ix)),
                )
        }));

    glass_card(ink)
        .w_full()
        .p_5()
        .gap_3()
        .when_some(header, |card, h| {
            card.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_semibold().truncate().child(h.title))
                    .when_some(h.badge, |row, badge| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px_2p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(colors.strong.opacity(0.16))
                                .border_1()
                                .border_color(colors.strong.opacity(0.32))
                                .text_xs()
                                .font_bold()
                                .text_color(colors.strong)
                                .child(badge),
                        )
                    }),
            )
        })
        .child(bars)
        .into_any_element()
}

/// Translucent tinted capsule pill for a year-over-year delta.
pub(super) fn delta_pill(icon: IconName, text: SharedString, color: Hsla) -> AnyElement {
    h_flex()
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(color.opacity(0.16))
                .border_1()
                .border_color(color.opacity(0.36))
                .text_sm()
                .text_color(color)
                .font_semibold()
                .child(Icon::new(icon).small())
                .child(text),
        )
        .into_any_element()
}

/// `#1..#5` rank badge pill (`#1` highlighted in `accent_color`).
pub(super) fn rank_badge(rank: usize, accent_color: Hsla, ink: BackdropInk) -> AnyElement {
    let is_first = rank == 1;
    div()
        .w(rems(2.4))
        .h(rems(1.75))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .bg(if is_first {
            accent_color.opacity(0.18)
        } else {
            ink.text.opacity(0.06)
        })
        .border_color(if is_first {
            accent_color.opacity(0.42)
        } else {
            ink.text.opacity(0.12)
        })
        .text_xs()
        .font_extrabold()
        .text_color(if is_first {
            accent_color
        } else {
            ink.panel_muted
        })
        .child(format!("#{rank}"))
        .into_any_element()
}

/// Collectible poster preview card shown on the Year in review summary story.
pub(super) fn summary_poster(
    r: &YearReview,
    snapshot: &LibrarySnapshot,
    primary: Hsla,
    ink: BackdropInk,
) -> AnyElement {
    let games = r
        .games
        .iter()
        .take(3)
        .enumerate()
        .map(|(ix, g): (usize, &GameYear)| {
            let is_first = ix == 0;
            h_flex()
                .w_full()
                .gap_2p5()
                .items_center()
                .child(
                    div()
                        .w(rems(1.5))
                        .flex_shrink_0()
                        .text_xs()
                        .font_extrabold()
                        .text_color(if is_first { primary } else { ink.panel_muted })
                        .child(format!("#{}", ix + 1)),
                )
                .children(cover(snapshot.get(&g.id), 2.25))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_semibold()
                        .child(title(&g.id, snapshot)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(ink.panel_muted)
                        .child(text::hours(g.seconds / 60)),
                )
        });
    let facts = [
        (
            r.days_played.to_string(),
            text::count_word(
                "library.year.word.days_played_one",
                "library.year.word.days_played_other",
                r.days_played.into(),
            ),
        ),
        (
            r.games.len().to_string(),
            text::count_word(
                "library.year.word.games_one",
                "library.year.word.games_other",
                r.games.len() as u64,
            ),
        ),
        (
            r.sessions.to_string(),
            text::count_word(
                "library.year.word.sessions_one",
                "library.year.word.sessions_other",
                r.sessions.into(),
            ),
        ),
    ];

    v_flex()
        .relative()
        .overflow_hidden()
        .w(rems(26.))
        .max_w_full()
        .flex_shrink_0()
        .gap_4()
        .p_6()
        .rounded(rems(1.35))
        .bg(ink.panel)
        .border_1()
        .border_color(ink.text.opacity(0.16))
        .child(
            div()
                .absolute()
                .top_0()
                .left(rems(1.25))
                .right(rems(1.25))
                .h(px(1.))
                .bg(ink.text.opacity(0.12)),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(div().w(rems(1.)).h(px(2.)).rounded_full().bg(primary))
                        .child(
                            div()
                                .text_xs()
                                .font_bold()
                                .text_color(ink.panel_muted)
                                .child(SharedString::from(
                                    t("library.year.eyebrow").to_uppercase(),
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .text_xs()
                        .font_extrabold()
                        .text_color(primary)
                        .child(Icon::new(IconName::Flame).xsmall().text_color(primary))
                        .child("Irori"),
                ),
        )
        .child(
            v_flex()
                .gap_1()
                .child(display(r.year.to_string(), 4.25))
                .child(
                    div()
                        .text_xl()
                        .font_bold()
                        .text_color(primary)
                        .child(t_args(
                            "library.year.card.headline",
                            &[("hours", &text::hours(r.seconds / 60))],
                        )),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .children(facts.into_iter().map(|(v, c)| {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(ink.text.opacity(0.06))
                        .border_1()
                        .border_color(ink.text.opacity(0.10))
                        .child(div().text_lg().font_extrabold().child(v))
                        .child(
                            div()
                                .text_xs()
                                .text_color(ink.panel_muted)
                                .truncate()
                                .child(c),
                        )
                })),
        )
        .child(div().w_full().h(px(1.)).bg(ink.text.opacity(0.10)))
        .child(v_flex().gap_2p5().children(games))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_read_as_whole_percents() {
        assert_eq!(percent(0.294), "29%");
        assert_eq!(percent(0.001), "<1%");
        assert_eq!(percent(0.), "0%");
    }
}
