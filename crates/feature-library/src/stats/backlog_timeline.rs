//! The 12-month visual cover timeline for the Backlog tab: beaten covers pinned
//! above the axis, abandoned covers below, and a glowing Today marker pill.

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, BoxShadow, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, point, px,
    relative, rems,
};
use irori_services::{LibrarySnapshot, PlayStatus, UserData};
use irori_ui::components::GameCover;
use irori_ui::i18n::t;
use irori_ui::play_status;
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_strong;

use super::backlog::{Backlog, Mark};
use super::{StatsView, text};

/// Minimum vertical room on each side of the timeline axis, in rem.
const TIMELINE_MIN_REM: f32 = 3.2;
/// Width of a cover pin on the timeline, in rem.
const MARK_REM: f32 = 2.25;
/// Covers closer than this share of the year stack into the next lane.
const MARK_GAP: f32 = 0.035;
/// Maximum stacked cover rows on each side of the axis.
const MARK_LANES: usize = 3;

/// Where a day falls in its year, from 0 to 1.
fn year_fraction(day: NaiveDate) -> f32 {
    let days = if NaiveDate::from_ymd_opt(day.year(), 2, 29).is_some() {
        366.
    } else {
        365.
    };
    (day.ordinal0() as f32 + 0.5) / days
}

/// A lane per mark, so that covers too close together stack cleanly.
fn lanes(marks: &[Mark]) -> Vec<usize> {
    let mut last: Vec<f32> = Vec::new();
    marks
        .iter()
        .map(|m| {
            let x = year_fraction(m.day);
            let lane = match last.iter().position(|l| x - l >= MARK_GAP) {
                Some(lane) => lane,
                None if last.len() < MARK_LANES => {
                    last.push(f32::MIN);
                    last.len() - 1
                }
                // Out of room: reuse the lane free the longest.
                None => last
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(b.1))
                    .map_or(0, |(i, _)| i),
            };
            last[lane] = x;
            lane
        })
        .collect()
}

/// The year from January to December: month ticks on the axis, beaten covers
/// pinned above with stems, abandoned covers below, and a glowing Today pill.
pub(super) fn timeline(
    b: &Backlog,
    library: &LibrarySnapshot,
    user: &UserData,
    cx: &mut Context<StatsView>,
) -> AnyElement {
    let (muted, primary, secondary) = {
        let t = cx.theme();
        (t.muted_foreground, t.primary, t.secondary)
    };
    let axis = hairline_strong(cx);
    let beaten_color = play_status::color(PlayStatus::Beaten, cx);
    let abandoned_color = play_status::color(PlayStatus::Abandoned, cx);
    let today_pill_fg = legible(primary, &[secondary], TEXT_CONTRAST, cx);
    let cover_h = MARK_REM * 1.5;
    let (beaten_lanes, abandoned_lanes) = (lanes(&b.beaten), lanes(&b.abandoned));

    let side_height = |list_lanes: &[usize], base_gap: f32| {
        list_lanes
            .iter()
            .max()
            .map_or(TIMELINE_MIN_REM, |top| {
                base_gap + (*top as f32 + 1.) * (cover_h + 0.35) + 0.8
            })
            .max(TIMELINE_MIN_REM)
    };
    let middle = side_height(&beaten_lanes, 0.85);
    let height = middle + side_height(&abandoned_lanes, 1.55) + 0.4;
    let today = chrono::Local::now().date_naive();

    let ticks: Vec<AnyElement> = (1..=12)
        .filter_map(|m| NaiveDate::from_ymd_opt(b.year, m, 1))
        .map(|first| {
            div()
                .absolute()
                .left(relative((year_fraction(first) - 0.5 / 365.).max(0.)))
                .top(rems(middle))
                .child(div().w(px(1.)).h(rems(0.45)).bg(axis))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .ml(rems(0.25))
                        .mt(rems(0.05))
                        .child(text::month_short(first)),
                )
                .into_any_element()
        })
        .collect();

    let mut stems: Vec<AnyElement> = Vec::new();
    let mut marks: Vec<AnyElement> = Vec::new();
    for (list, list_lanes, above, color) in [
        (&b.beaten, &beaten_lanes, true, beaten_color),
        (&b.abandoned, &abandoned_lanes, false, abandoned_color),
    ] {
        for (mark, lane) in list.iter().zip(list_lanes.iter().copied()) {
            let Some(game) = library.get(&mark.id).cloned() else {
                continue;
            };
            let x = year_fraction(mark.day).clamp(0.02, 0.98);
            let offset = (if above { 0.85 } else { 1.55 }) + lane as f32 * (cover_h + 0.35);
            let id = mark.id.clone();
            let played = user
                .playtime
                .get(&mark.id.key())
                .map(|r| r.total_minutes)
                .filter(|m| *m > 0)
                .map(text::hours);
            let tip: SharedString = match played {
                Some(h) => format!("{} · {} · {h}", game.title, text::long_date(mark.day)).into(),
                None => format!("{} · {}", game.title, text::long_date(mark.day)).into(),
            };

            stems.push(
                div()
                    .absolute()
                    .left(relative(x))
                    .ml(px(-0.75))
                    .w(px(1.5))
                    .top(rems(if above { middle - offset } else { middle }))
                    .h(rems(offset))
                    .bg(color.opacity(if above { 0.5 } else { 0.4 }))
                    .into_any_element(),
            );
            marks.push(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(rems(middle - 0.225))
                    .ml(rems(-0.225))
                    .size(rems(0.45))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
            );

            let side_tag = if above { "b" } else { "a" };
            let pin_top = if above {
                middle - offset - cover_h
            } else {
                middle + offset
            };
            marks.push(
                div()
                    .id(ElementId::Name(
                        format!("stats-mark-{side_tag}:{}", mark.id.key()).into(),
                    ))
                    .keyboard_focusable(cx)
                    .absolute()
                    .left(relative(x))
                    .ml(rems(-MARK_REM / 2.))
                    .top(rems(pin_top))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(color.opacity(0.85))
                    .cursor_pointer()
                    .when(!above, |d| d.opacity(0.8))
                    .hover(move |s| s.border_color(color).opacity(1.0))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game_sheet(id.clone(), window, cx)
                    }))
                    .child(GameCover::new(game).width(rems(MARK_REM)).radius(px(4.)))
                    .into_any_element(),
            );
        }
    }

    let today_line = (today.year() == b.year).then(|| {
        let frac = year_fraction(today);
        let flip_left = frac > 0.85;
        div()
            .absolute()
            .left(relative(frac))
            .top_0()
            .h_full()
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .rounded_full()
                    .bg(primary.opacity(0.65))
                    .shadow(vec![BoxShadow {
                        color: primary.opacity(0.45),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(8.),
                        spread_radius: px(0.),
                        inset: false,
                    }]),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .map(|d| {
                        if flip_left {
                            d.right(rems(0.4))
                        } else {
                            d.left(rems(0.4))
                        }
                    })
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(primary.opacity(0.18))
                    .border_1()
                    .border_color(primary.opacity(0.42))
                    .whitespace_nowrap()
                    .text_xs()
                    .font_semibold()
                    .text_color(today_pill_fg)
                    .child(t("library.stats.year.today")),
            )
    });

    let empty = (b.beaten.is_empty() && b.abandoned.is_empty()).then(|| {
        div()
            .absolute()
            .top(rems(1.))
            .left_0()
            .right_0()
            .text_center()
            .text_sm()
            .text_color(muted)
            .child(t("library.stats.year.empty"))
    });

    div()
        .relative()
        .w_full()
        .h(rems(height))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(rems(middle))
                .h(px(1.))
                .bg(axis),
        )
        .children(ticks)
        .children(stems)
        .children(today_line)
        .children(marks)
        .children(empty)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{GameId, Runner};

    fn mark(day: &str) -> Mark {
        Mark {
            id: GameId::new(Runner::Gog, day),
            day: NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap(),
        }
    }

    #[test]
    fn close_covers_stack_and_far_ones_share_a_lane() {
        let marks = [
            mark("2026-03-01"),
            mark("2026-03-03"),
            mark("2026-03-05"),
            mark("2026-03-06"),
            mark("2026-06-01"),
        ];
        assert_eq!(lanes(&marks), [0, 1, 2, 0, 0]);
    }
}
