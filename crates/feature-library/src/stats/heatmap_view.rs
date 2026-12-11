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
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use super::model::{History, longest_streak};
use super::period::{Period, Span};
use super::{StatsView, text};

/// Minimum side of a day cell before horizontal scrolling activates (`~10 px` at `18 px/rem`).
const MIN_CELL_REM: f32 = 0.5625;
/// Gap between adjacent cells (`~2.7 px` at `18 px/rem`).
const CELL_GAP_REM: f32 = 0.15;
/// Width of the weekday label column (`Mon / Wed / Fri`).
const WEEKDAY_COL_REM: f32 = 2.1;
/// Gap between the weekday column and the week grid.
const LABEL_GAP_REM: f32 = 0.375;
/// Corner radius of day cells (`~3.6 px` at `18 px/rem`).
const CELL_RADIUS_REM: f32 = 0.2;
/// Side of the 5 intensity swatches in the `Less / More` legend.
const LEGEND_CELL_REM: f32 = 0.6875;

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
    /// Most played day in `year` and its total seconds.
    pub busiest_day: Option<(NaiveDate, u64)>,
}

/// Compute the 52–53 week hearth heatmap for `year`, keeping only sessions of
/// games where `is_game` holds.
pub(super) fn compute(
    history: &History,
    year: i32,
    today: NaiveDate,
    is_game: impl Fn(&GameId) -> bool,
) -> YearHeatmap {
    let Some(jan1) = NaiveDate::from_ymd_opt(year, 1, 1) else {
        return YearHeatmap {
            year,
            weeks: Vec::new(),
            month_starts: Vec::new(),
            active_days: 0,
            longest_streak: 0,
            busiest_day: None,
        };
    };
    let Some(next_jan1) = NaiveDate::from_ymd_opt(year + 1, 1, 1) else {
        return YearHeatmap {
            year,
            weeks: Vec::new(),
            month_starts: Vec::new(),
            active_days: 0,
            longest_streak: 0,
            busiest_day: None,
        };
    };

    let mut per_day_total: HashMap<NaiveDate, u64> = HashMap::new();
    let mut per_day_games: HashMap<NaiveDate, HashMap<&GameId, u64>> = HashMap::new();
    for p in history.between(jan1, next_jan1) {
        if !is_game(&p.game) {
            continue;
        }
        *per_day_total.entry(p.day).or_default() += p.seconds;
        *per_day_games
            .entry(p.day)
            .or_default()
            .entry(&p.game)
            .or_default() += p.seconds;
    }

    let busiest_day = per_day_total
        .iter()
        .filter(|(_, s)| **s > 0)
        .max_by_key(|(d, s)| (**s, std::cmp::Reverse(**d)))
        .map(|(d, s)| (*d, *s));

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
        busiest_day,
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

    /// Render the 52-week × 7-day GitHub-style Hearth Heatmap from precomputed `data`.
    pub(super) fn render_year_heatmap_body(
        &self,
        data: &YearHeatmap,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let today = Self::today();
        let year = data.year;
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let today_ring = theme.foreground.opacity(0.65);

        let week_count = data.weeks.len();
        let min_track_rem =
            week_count as f32 * MIN_CELL_REM + week_count.saturating_sub(1) as f32 * CELL_GAP_REM;
        let min_grid_rem = WEEKDAY_COL_REM + LABEL_GAP_REM + min_track_rem;

        // Month labels share the exact same `flex_1` track and gap as the week columns.
        let month_row = h_flex()
            .flex_1()
            .min_w_0()
            .h(rems(1.0))
            .gap(rems(CELL_GAP_REM))
            .children((0..week_count).map(|w_ix| {
                let label = data
                    .month_starts
                    .iter()
                    .find(|(ix, _)| *ix == w_ix)
                    .and_then(|(_, month)| NaiveDate::from_ymd_opt(year, *month, 1))
                    .map(text::month_short);
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when_some(label, |slot, label| {
                        slot.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .text_xs()
                                .text_color(muted)
                                .whitespace_nowrap()
                                .child(label),
                        )
                    })
            }));

        // Reference Monday for localized Mon / Wed / Fri weekday labels.
        let ref_mon = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap_or(today);
        let weekday_col = v_flex()
            .w(rems(WEEKDAY_COL_REM))
            .flex_shrink_0()
            .gap(rems(CELL_GAP_REM))
            .children((0..7usize).map(|dow| {
                let show = matches!(dow, 0 | 2 | 4);
                div().relative().flex_1().min_h_0().when(show, |slot| {
                    let label = text::weekday_short(ref_mon + Days::new(dow as u64));
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(muted)
                            .whitespace_nowrap()
                            .child(label),
                    )
                })
            }));

        let columns = h_flex()
            .id("stats-heatmap-columns")
            .debug_selector(|| "stats-heatmap-columns".into())
            .flex_1()
            .min_w_0()
            .gap(rems(CELL_GAP_REM))
            .children(data.weeks.iter().enumerate().map(|(w_ix, week)| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(rems(CELL_GAP_REM))
                    .children(week.iter().enumerate().map(|(dow, slot)| {
                        let Some(day) = slot else {
                            return div().w_full().aspect_square().into_any_element();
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
                        let day_date = day.date;
                        let clickable = day.seconds > 0 && !day.is_future;
                        div()
                            .id(ElementId::Name(
                                format!("stats-hm-{year}-{w_ix}-{dow}").into(),
                            ))
                            .debug_selector(move || format!("stats-hm-{w_ix}-{dow}"))
                            .w_full()
                            .aspect_square()
                            .rounded(rems(CELL_RADIUS_REM))
                            .bg(fill)
                            .border_1()
                            .border_color(if day.is_today { today_ring } else { border })
                            .when(clickable, |cell| {
                                cell.cursor_pointer().on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        let period = Period::containing(Span::Week, day_date, None);
                                        this.focus_period(Span::Week, period, false, cx);
                                    },
                                ))
                            })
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
            .debug_selector(|| "stats-heatmap-scroll".into())
            .w_full()
            .overflow_x_scrollbar()
            .pb_1()
            .child(
                v_flex()
                    .w_full()
                    .min_w(rems(min_grid_rem))
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .gap(rems(LABEL_GAP_REM))
                            .child(div().w(rems(WEEKDAY_COL_REM)).flex_shrink_0())
                            .child(month_row),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap(rems(LABEL_GAP_REM))
                            .items_stretch()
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
                    .gap(rems(CELL_GAP_REM))
                    .children((0u8..=4).map(|lvl| {
                        let (fill, border) = cell_colors(lvl, false, cx);
                        div()
                            .size(rems(LEGEND_CELL_REM))
                            .rounded(rems(0.16))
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
        let hm = compute(&h, 2026, day("2026-06-15"), |_| true);
        assert_eq!(hm.year, 2026);
        assert_eq!(hm.month_starts.len(), 12);
        assert_eq!(hm.active_days, 4);
        assert_eq!(hm.longest_streak, 3);
        assert_eq!(hm.busiest_day, Some((day("2026-01-03"), 180 * 60)));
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
        let hm = compute(&h, 2024, day("2024-03-01"), |_| true);
        let filled = hm
            .weeks
            .iter()
            .flat_map(|w| w.iter())
            .filter_map(Option::as_ref)
            .count();
        assert_eq!(filled, 366);
    }
}
