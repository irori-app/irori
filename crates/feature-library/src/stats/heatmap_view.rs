//! The 365-day Hearth Heatmap for the Overview tab: 52–53 week columns × 7
//! weekday rows for the active year, colored in five tactile intensity steps
//! from an empty hairline recess to solid primary, with per-day tooltips
//! showing exact date, duration and top game.

use std::collections::HashMap;

use chrono::{Datelike as _, Days, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::GameId;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::surface::hairline_color;

use super::model::{History, longest_streak};
use super::period::Span;
use super::{StatsView, text};

/// Cell side in pixels.
const CELL_PX: f32 = 10.;
/// Gap between adjacent cells in pixels.
const GAP_PX: f32 = 2.;
/// Pitch of one week column (`CELL_PX + GAP_PX`).
const STEP_PX: f32 = CELL_PX + GAP_PX;

/// One calendar day inside the year heatmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeatDay {
    pub date: NaiveDate,
    pub seconds: u64,
    /// Intensity bucket `0..=4`.
    pub level: u8,
    pub top_game: Option<GameId>,
    pub is_today: bool,
    pub is_future: bool,
}

/// Pure year-heatmap grid computed from [`History`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct YearHeatmap {
    pub year: i32,
    /// Week columns, each holding Monday (`0`) through Sunday (`6`).
    pub weeks: Vec<[Option<HeatDay>; 7]>,
    /// `(week_index, month_1_to_12)` where each month begins.
    pub month_starts: Vec<(usize, u32)>,
    pub active_days: u32,
    pub longest_streak: u32,
}

/// Compute the 52–53 week hearth heatmap for `year`.
pub(super) fn compute(history: &History, year: i32, today: NaiveDate) -> YearHeatmap {
    let Some(jan1) = NaiveDate::from_ymd_opt(year, 1, 1) else {
        return YearHeatmap {
            year,
            weeks: Vec::new(),
            month_starts: Vec::new(),
            active_days: 0,
            longest_streak: 0,
        };
    };
    let Some(next_jan1) = NaiveDate::from_ymd_opt(year + 1, 1, 1) else {
        return YearHeatmap {
            year,
            weeks: Vec::new(),
            month_starts: Vec::new(),
            active_days: 0,
            longest_streak: 0,
        };
    };

    let mut per_day_total: HashMap<NaiveDate, u64> = HashMap::new();
    let mut per_day_games: HashMap<NaiveDate, HashMap<&GameId, u64>> = HashMap::new();
    for p in history.between(jan1, next_jan1) {
        *per_day_total.entry(p.day).or_default() += p.seconds;
        *per_day_games
            .entry(p.day)
            .or_default()
            .entry(&p.game)
            .or_default() += p.seconds;
    }

    let mut non_zero: Vec<u64> = per_day_total.values().copied().filter(|s| *s > 0).collect();
    non_zero.sort_unstable();
    // Scale against the 90th percentile (at least 1 h when typical sessions reach
    // it) so one marathon day never flattens the rest of the year.
    let p90 = if non_zero.is_empty() {
        3600
    } else {
        let idx = ((non_zero.len() - 1) * 9) / 10;
        non_zero[idx].max(1)
    };

    let lead_offset = jan1.weekday().num_days_from_monday() as usize;
    let total_days = (next_jan1 - jan1).num_days().max(0) as usize;
    let week_count = (lead_offset + total_days).div_ceil(7);
    let mut weeks: Vec<[Option<HeatDay>; 7]> = vec![std::array::from_fn(|_| None); week_count];
    let mut month_starts: Vec<(usize, u32)> = Vec::with_capacity(12);

    let mut day = jan1;
    let mut day_ix = 0usize;
    while day < next_jan1 {
        let slot = lead_offset + day_ix;
        let week_ix = slot / 7;
        let dow = slot % 7;
        if day.day() == 1 {
            month_starts.push((week_ix, day.month()));
        }
        let seconds = per_day_total.get(&day).copied().unwrap_or(0);
        let top_game = per_day_games.get(&day).and_then(|games| {
            games
                .iter()
                .max_by(|(id_a, sec_a), (id_b, sec_b)| {
                    sec_a.cmp(sec_b).then_with(|| id_b.key().cmp(&id_a.key()))
                })
                .map(|(id, _)| (*id).clone())
        });
        weeks[week_ix][dow] = Some(HeatDay {
            date: day,
            seconds,
            level: intensity_level(seconds, p90),
            top_game,
            is_today: day == today,
            is_future: day > today,
        });
        day = match day.succ_opt() {
            Some(next) => next,
            None => break,
        };
        day_ix += 1;
    }

    let active_days = history.played_days.range(jan1..next_jan1).count() as u32;
    let streak = longest_streak(&history.played_days, jan1, next_jan1);

    YearHeatmap {
        year,
        weeks,
        month_starts,
        active_days,
        longest_streak: streak,
    }
}

/// Map a day's play seconds to a 5-step intensity bucket (`0..=4`).
fn intensity_level(seconds: u64, scale: u64) -> u8 {
    if seconds == 0 {
        return 0;
    }
    let ratio = seconds as f64 / scale.max(1) as f64;
    if ratio < 0.25 {
        1
    } else if ratio < 0.55 {
        2
    } else if ratio < 0.85 {
        3
    } else {
        4
    }
}

/// Fill and border color for intensity bucket `0..=4`.
fn cell_colors(level: u8, future: bool, cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    if future {
        let fill = theme.muted.opacity(if dark { 0.22 } else { 0.35 });
        return (fill, hairline_color(cx).opacity(0.55));
    }
    match level {
        0 => (
            theme.muted.opacity(if dark { 0.42 } else { 0.65 }),
            hairline_color(cx),
        ),
        1 => (theme.primary.opacity(0.24), theme.primary.opacity(0.32)),
        2 => (theme.primary.opacity(0.46), theme.primary.opacity(0.48)),
        3 => (theme.primary.opacity(0.72), theme.primary.opacity(0.68)),
        _ => (theme.primary, theme.primary),
    }
}

impl StatsView {
    /// Active year displayed by the 365-day hearth heatmap.
    pub(super) fn heatmap_year(&self) -> i32 {
        let period = self.period();
        if period.span == Span::All {
            Self::today().year()
        } else {
            period.start.year()
        }
    }

    /// Render the 52-week × 7-day GitHub-style Hearth Heatmap for the active year.
    pub(super) fn render_year_heatmap(&self, cx: &Context<Self>) -> AnyElement {
        let Some(history) = &self.history else {
            return div().into_any_element();
        };
        let today = Self::today();
        let year = self.heatmap_year();
        let data = compute(history, year, today);
        let library = models(cx).library.read(cx).snapshot.clone();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let today_ring = theme.foreground.opacity(0.65);

        let grid_width = (data.weeks.len() as f32 * STEP_PX - GAP_PX).max(0.);

        // Month labels aligned to the exact week column where each month begins.
        let month_row = div().relative().w(px(grid_width)).h(rems(1.0)).children(
            data.month_starts.iter().filter_map(|(week_ix, month)| {
                let d = NaiveDate::from_ymd_opt(year, *month, 1)?;
                Some(
                    div()
                        .absolute()
                        .left(px(*week_ix as f32 * STEP_PX))
                        .top_0()
                        .text_xs()
                        .text_color(muted)
                        .whitespace_nowrap()
                        .child(text::month_short(d)),
                )
            }),
        );

        // Reference Monday for localized Mon / Wed / Fri weekday labels.
        let ref_mon = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap_or(today);
        let weekday_col = v_flex()
            .w(rems(1.9))
            .flex_shrink_0()
            .gap(px(GAP_PX))
            .children((0..7usize).map(|dow| {
                let show = matches!(dow, 0 | 2 | 4);
                let label: SharedString = if show {
                    text::weekday_short(ref_mon + Days::new(dow as u64))
                } else {
                    SharedString::default()
                };
                div()
                    .h(px(CELL_PX))
                    .flex()
                    .items_center()
                    .text_size(px(9.5))
                    .text_color(muted)
                    .whitespace_nowrap()
                    .child(label)
            }));

        let columns = h_flex()
            .gap(px(GAP_PX))
            .children(data.weeks.iter().enumerate().map(|(w_ix, week)| {
                v_flex()
                    .gap(px(GAP_PX))
                    .children(week.iter().enumerate().map(|(dow, slot)| {
                        let Some(day) = slot else {
                            return div().size(px(CELL_PX)).into_any_element();
                        };
                        let (fill, border) = cell_colors(day.level, day.is_future, cx);
                        let tip: SharedString = if day.seconds > 0 {
                            match day.top_game.as_ref().and_then(|id| library.get(id)) {
                                Some(game) => format!(
                                    "{} · {}\n{}",
                                    text::long_date(day.date),
                                    text::duration(day.seconds),
                                    game.title
                                )
                                .into(),
                                None => format!(
                                    "{} · {}",
                                    text::long_date(day.date),
                                    text::duration(day.seconds)
                                )
                                .into(),
                            }
                        } else {
                            text::long_date(day.date)
                        };
                        div()
                            .id(ElementId::Name(
                                format!("stats-hm-{year}-{w_ix}-{dow}").into(),
                            ))
                            .size(px(CELL_PX))
                            .rounded(px(2.5))
                            .bg(fill)
                            .border_1()
                            .border_color(if day.is_today { today_ring } else { border })
                            .when(!day.is_future, |cell| {
                                cell.tooltip(move |window, cx| {
                                    Tooltip::new(tip.clone()).build(window, cx)
                                })
                            })
                            .into_any_element()
                    }))
            }));

        let grid = div()
            .id("stats-heatmap-scroll")
            .w_full()
            .overflow_x_scrollbar()
            .pb_1()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(div().w(rems(1.9)).flex_shrink_0())
                            .child(month_row),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_start()
                            .child(weekday_col)
                            .child(columns),
                    ),
            );

        let active_text = text::count(
            "library.stats.heatmap.active_days_one",
            "library.stats.heatmap.active_days_other",
            data.active_days,
        );
        let streak_text = text::count(
            "library.stats.best_streak_one",
            "library.stats.best_streak_other",
            data.longest_streak,
        );
        let legend = h_flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(muted)
            .child(t("library.stats.heatmap.less"))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(2.))
                    .children((0u8..=4).map(|lvl| {
                        let (fill, border) = cell_colors(lvl, false, cx);
                        div()
                            .size(px(CELL_PX))
                            .rounded(px(2.5))
                            .bg(fill)
                            .border_1()
                            .border_color(border)
                    })),
            )
            .child(t("library.stats.heatmap.more"));

        let footer = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(
                        div()
                            .font_family(mono.clone())
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(year.to_string()),
                    )
                    .child("·")
                    .child(div().font_family(mono.clone()).child(active_text))
                    .when(data.longest_streak > 0, |row| {
                        row.child("·").child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Icon::new(IconName::Flame)
                                        .xsmall()
                                        .text_color(theme.primary),
                                )
                                .child(div().font_family(mono).child(streak_text)),
                        )
                    }),
            )
            .child(legend);

        v_flex()
            .w_full()
            .gap_2p5()
            .child(grid)
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::model::tests::{day, history, session};
    use irori_core::Runner;

    #[test]
    fn heatmap_covers_whole_year_tracks_top_game_and_streak() {
        let h = history(vec![
            session("gog:1", "2026-01-01", 30),
            session("gog:2", "2026-01-01", 90),
            session("gog:1", "2026-01-02", 60),
            session("gog:1", "2026-01-03", 180),
            session("gog:1", "2026-12-31", 45),
        ]);
        let hm = compute(&h, 2026, day("2026-06-15"));
        assert_eq!(hm.year, 2026);
        assert_eq!(hm.month_starts.len(), 12);
        assert_eq!(hm.active_days, 4);
        assert_eq!(hm.longest_streak, 3);
        let filled: Vec<&HeatDay> = hm
            .weeks
            .iter()
            .flat_map(|w| w.iter())
            .filter_map(Option::as_ref)
            .collect();
        assert_eq!(filled.len(), 365);
        let jan1 = filled.iter().find(|d| d.date == day("2026-01-01")).unwrap();
        assert_eq!(jan1.seconds, 120 * 60);
        assert_eq!(jan1.top_game, Some(GameId::new(Runner::Gog, "2")));
        assert!(jan1.level >= 2);
        let dec31 = filled.iter().find(|d| d.date == day("2026-12-31")).unwrap();
        assert!(dec31.is_future);
    }

    #[test]
    fn leap_year_has_366_days() {
        let h = History::default();
        let hm = compute(&h, 2024, day("2024-03-01"));
        let filled = hm
            .weeks
            .iter()
            .flat_map(|w| w.iter())
            .filter_map(Option::as_ref)
            .count();
        assert_eq!(filled, 366);
    }
}
