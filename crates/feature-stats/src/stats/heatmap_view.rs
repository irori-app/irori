//! 365-day Hearth Heatmap for the Overview tab (52–53 weeks × 7 weekdays).

use std::collections::HashMap;

use chrono::{Datelike as _, Days, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use super::hero::{between, col_grow, mono_xs, row_mid, text_tip, wrap_row, xs};
use super::model::{History, longest_streak};
use super::period::{Period, Span};
use super::{StatsView, text};

const MIN_CELL_REM: f32 = 0.5625;
const CELL_GAP_REM: f32 = 0.15;
const WEEKDAY_COL_REM: f32 = 2.1;
const LABEL_GAP_REM: f32 = 0.375;
const CELL_RADIUS_REM: f32 = 0.2;
const LEGEND_CELL_REM: f32 = 0.6875;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeatDay {
    pub date: NaiveDate,
    pub seconds: u64,
    pub level: u8,
    pub top_game: Option<GameId>,
    pub is_today: bool,
    pub is_future: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct YearHeatmap {
    pub year: i32,
    pub weeks: Vec<[Option<HeatDay>; 7]>,
    pub month_starts: Vec<(usize, u32)>,
    pub active_days: u32,
    pub longest_streak: u32,
    pub busiest_day: Option<(NaiveDate, u64)>,
}

pub(super) fn compute(
    history: &History,
    year: i32,
    today: NaiveDate,
    is_game: impl Fn(&GameId) -> bool,
) -> YearHeatmap {
    let Some((jan1, next_jan1)) =
        NaiveDate::from_ymd_opt(year, 1, 1).zip(NaiveDate::from_ymd_opt(year + 1, 1, 1))
    else {
        return YearHeatmap {
            year,
            weeks: Vec::new(),
            month_starts: Vec::new(),
            active_days: 0,
            longest_streak: 0,
            busiest_day: None,
        };
    };

    let mut per_day: HashMap<NaiveDate, (u64, HashMap<&GameId, u64>)> = HashMap::new();
    for p in history
        .between(jan1, next_jan1)
        .iter()
        .filter(|p| is_game(&p.game) && p.has_day())
    {
        let entry = per_day.entry(p.day).or_default();
        entry.0 += p.seconds;
        *entry.1.entry(&p.game).or_default() += p.seconds;
    }

    let busiest_day = per_day
        .iter()
        .filter(|(_, (s, _))| *s > 0)
        .max_by_key(|(d, (s, _))| (*s, std::cmp::Reverse(**d)))
        .map(|(d, (s, _))| (*d, *s));

    let mut non_zero: Vec<u64> = per_day
        .values()
        .map(|(s, _)| *s)
        .filter(|s| *s > 0)
        .collect();
    non_zero.sort_unstable();
    let p90 = non_zero
        .get((non_zero.len().saturating_sub(1) * 9) / 10)
        .map_or(3600, |&v| v.max(1));

    let lead_offset = jan1.weekday().num_days_from_monday() as usize;
    let total_days = (next_jan1 - jan1).num_days().max(0) as usize;
    let mut weeks: Vec<[Option<HeatDay>; 7]> =
        vec![std::array::from_fn(|_| None); (lead_offset + total_days).div_ceil(7)];
    let mut month_starts = Vec::with_capacity(12);

    let (mut day, mut day_ix) = (jan1, 0usize);
    while day < next_jan1 {
        let (week_ix, dow) = ((lead_offset + day_ix) / 7, (lead_offset + day_ix) % 7);
        if day.day() == 1 {
            month_starts.push((week_ix, day.month()));
        }
        let (seconds, top_game) = per_day.get(&day).map_or((0, None), |(s, games)| {
            let top = games
                .iter()
                .max_by(|(a, sa), (b, sb)| sa.cmp(sb).then_with(|| b.key().cmp(&a.key())))
                .map(|(id, _)| (*id).clone());
            (*s, top)
        });
        weeks[week_ix][dow] = Some(HeatDay {
            date: day,
            seconds,
            level: intensity_level(seconds, p90),
            top_game,
            is_today: day == today,
            is_future: day > today,
        });
        let Some(next) = day.succ_opt() else { break };
        day = next;
        day_ix += 1;
    }

    YearHeatmap {
        year,
        weeks,
        month_starts,
        active_days: history.played_days.range(jan1..next_jan1).count() as u32,
        longest_streak: longest_streak(&history.played_days, jan1, next_jan1),
        busiest_day,
    }
}

fn intensity_level(seconds: u64, scale: u64) -> u8 {
    if seconds == 0 {
        return 0;
    }
    let r = seconds as f64 / scale.max(1) as f64;
    if r < 0.25 {
        1
    } else if r < 0.55 {
        2
    } else if r < 0.85 {
        3
    } else {
        4
    }
}

fn cell_colors(level: u8, future: bool, cx: &App) -> (Hsla, Hsla) {
    let th = cx.theme();
    let dark = th.mode.is_dark();
    if future {
        return (
            th.muted.opacity(if dark { 0.22 } else { 0.35 }),
            hairline_color(cx).opacity(0.55),
        );
    }
    match level {
        0 => (
            th.muted.opacity(if dark { 0.42 } else { 0.65 }),
            hairline_color(cx),
        ),
        1 => (th.primary.opacity(0.24), th.primary.opacity(0.32)),
        2 => (th.primary.opacity(0.46), th.primary.opacity(0.48)),
        3 => (th.primary.opacity(0.72), th.primary.opacity(0.68)),
        _ => (th.primary, th.primary),
    }
}

impl StatsView {
    pub(super) fn heatmap_year(&self) -> i32 {
        let period = self.period();
        if period.span == Span::All {
            Self::today().year()
        } else {
            period.start.year()
        }
    }

    pub(super) fn render_year_heatmap_body(
        &self,
        data: &YearHeatmap,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (today, year, c) = (Self::today(), data.year, UiColors::of(cx));
        let today_ring = c.fg.opacity(0.65);
        let week_count = data.weeks.len();
        let min_grid_rem = WEEKDAY_COL_REM
            + LABEL_GAP_REM
            + week_count as f32 * MIN_CELL_REM
            + week_count.saturating_sub(1) as f32 * CELL_GAP_REM;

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
                    .and_then(|(_, m)| NaiveDate::from_ymd_opt(year, *m, 1))
                    .map(text::month_short);
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when_some(label, |slot, label| {
                        slot.child(
                            xs(label, c.muted)
                                .absolute()
                                .left_0()
                                .top_0()
                                .whitespace_nowrap(),
                        )
                    })
            }));

        let ref_mon = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap_or(today);
        let weekday_col = v_flex()
            .w(rems(WEEKDAY_COL_REM))
            .flex_shrink_0()
            .gap(rems(CELL_GAP_REM))
            .children((0..7usize).map(|dow| {
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(matches!(dow, 0 | 2 | 4), |slot| {
                        let label = text::weekday_short(ref_mon + Days::new(dow as u64));
                        slot.child(
                            xs(label, c.muted)
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .whitespace_nowrap(),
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
                col_grow(CELL_GAP_REM).children(week.iter().enumerate().map(|(dow, slot)| {
                    let Some(day) = slot else {
                        return div().w_full().aspect_square().into_any_element();
                    };
                    let (fill, border) = cell_colors(day.level, day.is_future, cx);
                    let tip: SharedString = if day.seconds > 0 {
                        let base = format!(
                            "{} · {}",
                            text::long_date(day.date),
                            text::duration(day.seconds)
                        );
                        match day.top_game.as_ref().and_then(|id| library.get(id)) {
                            Some(g) => format!("{base}\n{}", g.title).into(),
                            None => base.into(),
                        }
                    } else {
                        text::long_date(day.date)
                    };
                    let day_date = day.date;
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
                        .when(day.seconds > 0 && !day.is_future, |cell| {
                            cell.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.focus_period(
                                        Span::Week,
                                        Period::containing(Span::Week, day_date, None),
                                        false,
                                        cx,
                                    );
                                }))
                        })
                        .when(!day.is_future, |cell| cell.tooltip(text_tip(tip)))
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
        let legend = row_mid(0.375)
            .text_xs()
            .text_color(c.muted)
            .child(t("library.stats.heatmap.less"))
            .child(row_mid(CELL_GAP_REM).children((0u8..=4).map(|lvl| {
                let (fill, border) = cell_colors(lvl, false, cx);
                div()
                    .size(rems(LEGEND_CELL_REM))
                    .rounded(rems(0.16))
                    .bg(fill)
                    .border_1()
                    .border_color(border)
            })))
            .child(t("library.stats.heatmap.more"));

        let footer = between(
            wrap_row(0.5)
                .text_xs()
                .text_color(c.muted)
                .child(mono_xs(year.to_string(), c.fg, cx).font_semibold())
                .child("·")
                .child(mono_xs(active_text, c.muted, cx))
                .when(data.longest_streak > 0, |row| {
                    row.child("·").child(
                        row_mid(0.25)
                            .child(Icon::new(IconName::Flame).xsmall().text_color(c.primary))
                            .child(mono_xs(streak_text, c.muted, cx)),
                    )
                }),
            legend,
        )
        .flex_wrap()
        .pt_1();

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
