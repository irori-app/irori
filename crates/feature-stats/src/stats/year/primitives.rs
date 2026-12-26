//! Shared obsidian-glass primitives for Year in review stories and chrome.

use std::sync::Arc;

use gpui_kit::assets::IconName;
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

use super::card::CardLayout;
use super::compute::{GameYear, YearReview};
use super::motion::{grow_h_bar, grow_v_bar, stagger};
use crate::stats::hero::{
    between, col_grow, flex_center, game_title, pill_box, row_mid, sm, text_tip, trunc, xs,
};
use crate::stats::text;

const CHART_REM: f32 = 10.5;
const COMPACT_CHART_REM: f32 = 7.5;

#[derive(Clone, Copy)]
pub(super) struct StoryCtx<'a> {
    pub r: &'a YearReview,
    pub snapshot: &'a LibrarySnapshot,
    pub primary: Hsla,
    pub ink: BackdropInk,
    pub slide_key: u64,
    pub compact: bool,
}

impl<'a> StoryCtx<'a> {
    pub fn sz(&self, rem: f32) -> f32 {
        if self.compact { rem * 0.76 } else { rem }
    }

    pub fn col(&self, eyebrow_key: &str, headline: Option<(SharedString, f32)>, cx: &App) -> Div {
        let gap = if self.compact { 0.75 } else { 1.25 };
        v_flex()
            .gap(rems(gap))
            .child(stagger(
                self.slide_key,
                0,
                eyebrow(t(eyebrow_key), self.primary, self.ink),
                cx,
            ))
            .when_some(headline, |col, (text, size)| {
                col.child(stagger(self.slide_key, 1, display(text, self.sz(size)), cx))
            })
    }

    pub fn titled(&self, eyebrow_key: &str, title_key: &str, cx: &App) -> Div {
        self.col(eyebrow_key, Some((t(title_key), 3.5)), cx)
    }

    pub fn title(&self, id: &GameId) -> SharedString {
        game_title(id, self.snapshot)
    }

    pub fn cover(&self, id: &GameId, width: f32) -> Option<AnyElement> {
        cover(self.snapshot.get(id), width)
    }
}

pub(super) fn hours(seconds: u64) -> SharedString {
    text::hours(seconds / 60)
}

/// Core 3 summary facts (`days played`, `games`, `sessions`).
pub(super) fn year_facts(r: &YearReview) -> [(String, SharedString); 3] {
    [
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
    ]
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

pub(super) fn accent(ink: BackdropInk, cx: &App) -> Hsla {
    irori_ui::style::legible(
        cx.theme().primary,
        &ink.surfaces,
        irori_ui::style::TEXT_CONTRAST,
        cx,
    )
}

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

pub(super) fn glass_pill(ink: BackdropInk) -> Div {
    pill_box(ink.panel, ink.text.opacity(0.14)).px_3().py_1()
}

pub(super) fn tinted_pill(icon: Option<IconName>, text: SharedString, color: Hsla) -> Div {
    pill_box(color.opacity(0.16), color.opacity(0.34))
        .flex_shrink_0()
        .text_color(color)
        .children(icon.map(|i| Icon::new(i).small()))
        .child(text)
}

pub(super) fn eyebrow(text: SharedString, accent_color: Hsla, ink: BackdropInk) -> AnyElement {
    row_mid(0.5)
        .text_xs()
        .font_bold()
        .text_color(ink.muted)
        .child(div().w(rems(1.5)).h(px(2.)).rounded_full().bg(accent_color))
        .child(SharedString::from(text.to_uppercase()))
        .into_any_element()
}

pub(super) fn display(text: impl Into<SharedString>, size: f32) -> AnyElement {
    div()
        .text_size(rems(size))
        .line_height(relative(1.05))
        .font_extrabold()
        .child(text.into())
        .into_any_element()
}

pub(super) fn lede(text: impl Into<SharedString>, ink: BackdropInk) -> AnyElement {
    div()
        .text_xl()
        .text_color(ink.muted)
        .child(text.into())
        .into_any_element()
}

pub(super) fn tile(
    value: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    ink: BackdropInk,
    compact: bool,
) -> AnyElement {
    glass_card(ink)
        .w_full()
        .h_full()
        .flex_1()
        .min_w(rems(if compact { 7.5 } else { 9. }))
        .gap_1()
        .p(rems(if compact { 0.85 } else { 1.25 }))
        .child(
            div()
                .text_size(rems(if compact { 2.0 } else { 2.5 }))
                .line_height(relative(1.))
                .font_extrabold()
                .child(value.into()),
        )
        .child(sm(caption, ink.panel_muted))
        .into_any_element()
}

pub(super) fn record(
    icon: IconName,
    caption: SharedString,
    value: SharedString,
    detail: SharedString,
    accent_color: Hsla,
    ink: BackdropInk,
    compact: bool,
) -> AnyElement {
    glass_card(ink)
        .w_full()
        .h_full()
        .flex_1()
        .min_w(rems(14.5))
        .gap_2()
        .p(rems(if compact { 1.0 } else { 1.5 }))
        .child(
            row_mid(0.5)
                .text_sm()
                .font_semibold()
                .text_color(ink.panel_muted)
                .child(Icon::new(icon).small().text_color(accent_color))
                .child(caption),
        )
        .child(display(value, if compact { 2.2 } else { 2.75 }))
        .child(
            div()
                .text_color(ink.panel_muted)
                .line_clamp(2)
                .child(detail),
        )
        .into_any_element()
}

pub(super) fn cover(game: Option<&Arc<GameInfo>>, width: f32) -> Option<AnyElement> {
    game.map(|g| {
        GameCover::new(g.clone())
            .width(rems(width))
            .into_any_element()
    })
}

pub(super) fn cover_strip<'a>(
    ids: impl IntoIterator<Item = &'a GameId>,
    width: f32,
    limit: usize,
    snapshot: &LibrarySnapshot,
) -> Vec<AnyElement> {
    ids.into_iter()
        .filter_map(|id| cover(snapshot.get(id), width))
        .take(limit)
        .collect()
}

pub(super) fn bar_row(
    id: SharedString,
    label: SharedString,
    meta: SharedString,
    fraction: f32,
    delay_ms: u64,
    (primary, ink): (Hsla, BackdropInk),
    cx: &App,
) -> AnyElement {
    col_grow(0.375)
        .w_full()
        .child(
            between(
                trunc(label).flex_1().text_base().font_semibold(),
                sm(meta, ink.panel_muted).flex_shrink_0(),
            )
            .gap_3(),
        )
        .child(grow_h_bar(
            id,
            fraction,
            0.45,
            0.02,
            delay_ms,
            (primary, ink.text.opacity(0.14)),
            cx,
        ))
        .into_any_element()
}

pub(super) struct ColumnSpec<'a> {
    pub id: &'static str,
    pub slide_key: u64,
    pub values: &'a [u64],
    pub header: Option<(SharedString, Option<SharedString>)>,
    pub peak_label: Option<SharedString>,
    pub strong: Hsla,
    pub ink: BackdropInk,
    pub compact: bool,
}

pub(super) fn columns(
    spec: ColumnSpec<'_>,
    label: impl Fn(usize) -> Option<SharedString>,
    tooltip: impl Fn(usize, u64) -> SharedString,
    cx: &App,
) -> AnyElement {
    let ColumnSpec {
        id,
        slide_key,
        values,
        header,
        peak_label,
        strong,
        ink,
        compact,
    } = spec;
    let raw_max = values.iter().copied().max().unwrap_or(0);
    let max = raw_max.max(1);
    let busiest = (raw_max > 0)
        .then(|| values.iter().position(|v| *v == raw_max))
        .flatten();
    let quiet = ink.text.opacity(0.28);
    let chart_h = if compact {
        COMPACT_CHART_REM
    } else {
        CHART_REM
    };
    let col_text = |color: Hsla, bold: bool, text: Option<SharedString>| {
        div()
            .h(rems(1.))
            .max_w_full()
            .truncate()
            .text_xs()
            .text_color(color)
            .when(bold, |d| d.font_bold())
            .children(text)
    };
    let bars = h_flex()
        .w_full()
        .gap_1()
        .items_end()
        .children(values.iter().enumerate().map(|(ix, &value)| {
            let is_peak = Some(ix) == busiest;
            let bar_el = if value > 0 {
                grow_v_bar(
                    SharedString::from(format!("yr-col-{slide_key}-{id}-{ix}")),
                    value as f32 / max as f32,
                    (ix as u64).min(12) * 28,
                    if is_peak { strong } else { quiet },
                    cx,
                )
            } else {
                div()
                    .w_full()
                    .h(px(2.))
                    .rounded_full()
                    .bg(ink.text.opacity(0.14))
                    .into_any_element()
            };
            v_flex()
                .id((id, ix))
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .tooltip(text_tip(tooltip(ix, value)))
                .when(peak_label.is_some(), |col| {
                    col.child(col_text(
                        strong,
                        true,
                        is_peak.then(|| peak_label.clone()).flatten(),
                    ))
                })
                .child(
                    v_flex()
                        .w_full()
                        .h(rems(chart_h))
                        .justify_end()
                        .child(bar_el),
                )
                .child(col_text(
                    if is_peak { strong } else { ink.panel_muted },
                    is_peak,
                    label(ix),
                ))
        }));

    glass_card(ink)
        .w_full()
        .p(rems(if compact { 0.85 } else { 1.25 }))
        .gap_3()
        .when_some(header, |card, (title, badge)| {
            card.child(between(
                trunc(title).text_sm().font_semibold(),
                h_flex().children(badge.map(|b| {
                    tinted_pill(None, b, strong)
                        .px_2p5()
                        .py_0p5()
                        .text_xs()
                        .font_bold()
                })),
            ))
        })
        .child(bars)
        .into_any_element()
}

pub(super) fn delta_pill(icon: IconName, text: SharedString, color: Hsla) -> AnyElement {
    h_flex()
        .child(
            tinted_pill(Some(icon), text, color)
                .px_3()
                .py_1()
                .text_sm()
                .font_semibold(),
        )
        .into_any_element()
}

pub(super) fn rank_badge(rank: usize, accent_color: Hsla, ink: BackdropInk) -> AnyElement {
    let (bg, border, fg) = if rank == 1 {
        (
            accent_color.opacity(0.18),
            accent_color.opacity(0.42),
            accent_color,
        )
    } else {
        (
            ink.text.opacity(0.06),
            ink.text.opacity(0.12),
            ink.panel_muted,
        )
    };
    flex_center()
        .w(rems(2.4))
        .h(rems(1.75))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .bg(bg)
        .border_color(border)
        .text_xs()
        .font_extrabold()
        .text_color(fg)
        .child(format!("#{rank}"))
        .into_any_element()
}

pub(super) fn summary_poster(
    r: &YearReview,
    snapshot: &LibrarySnapshot,
    layout: CardLayout,
    profile_label: Option<SharedString>,
    primary: Hsla,
    ink: BackdropInk,
    compact: bool,
) -> AnyElement {
    let is_story = layout == CardLayout::Story9x16;
    let max_games = if is_story { 4 } else { 3 };
    let width_rem = match (is_story, compact) {
        (true, true) => 17.5,
        (true, false) => 20.5,
        (false, true) => 21.0,
        (false, false) => 25.5,
    };
    let games = r
        .games
        .iter()
        .take(max_games)
        .enumerate()
        .map(|(ix, g): (usize, &GameYear)| {
            row_mid(0.625)
                .w_full()
                .child(
                    xs(
                        format!("#{}", ix + 1),
                        if ix == 0 { primary } else { ink.panel_muted },
                    )
                    .w(rems(1.5))
                    .flex_shrink_0()
                    .font_extrabold(),
                )
                .children(cover(
                    snapshot.get(&g.id),
                    if is_story { 2.0 } else { 2.25 },
                ))
                .child(
                    trunc(game_title(&g.id, snapshot))
                        .flex_1()
                        .text_sm()
                        .font_semibold(),
                )
                .child(xs(text::hours(g.seconds / 60), ink.panel_muted).flex_shrink_0())
        });

    glass_card(ink)
        .w(rems(width_rem))
        .max_w_full()
        .flex_shrink_0()
        .gap(rems(if is_story { 0.85 } else { 1.0 }))
        .p(rems(if compact { 1.1 } else { 1.5 }))
        .rounded(rems(1.35))
        .border_color(ink.text.opacity(0.16))
        .child(between(
            eyebrow(t("library.year.eyebrow"), primary, ink),
            row_mid(0.25)
                .text_xs()
                .font_extrabold()
                .text_color(primary)
                .child(Icon::new(IconName::Flame).xsmall().text_color(primary))
                .child("Irori"),
        ))
        .child(
            v_flex()
                .gap_1()
                .child(display(
                    r.year.to_string(),
                    if compact { 3.25 } else { 4.0 },
                ))
                .child(
                    div()
                        .text_lg()
                        .font_bold()
                        .text_color(primary)
                        .child(t_args(
                            "library.year.card.headline",
                            &[("hours", &text::hours(r.seconds / 60))],
                        )),
                ),
        )
        .when(is_story, |card| {
            card.when_some(profile_label, |card, prof| {
                card.child(
                    h_flex().child(
                        tinted_pill(Some(IconName::Sparkles), prof, primary)
                            .px_2p5()
                            .py_0p5()
                            .text_xs()
                            .font_bold(),
                    ),
                )
            })
        })
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .children(year_facts(r).into_iter().map(|(v, c)| {
                    col_grow(0.)
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(ink.text.opacity(0.06))
                        .border_1()
                        .border_color(ink.text.opacity(0.10))
                        .child(div().text_base().font_extrabold().child(v))
                        .child(trunc(c).text_xs().text_color(ink.panel_muted))
                })),
        )
        .child(div().w_full().h(px(1.)).bg(ink.text.opacity(0.10)))
        .child(v_flex().gap_2().children(games))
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
