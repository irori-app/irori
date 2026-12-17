//! Backlog tab: atmospheric hero with yearly goal ring, 12-month cover timeline,
//! interactive library status bar, and 2×2 Bento cards from [`super::backlog_extras_view`].

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, relative, rems,
};
use irori_services::{EffectiveStatus, LibrarySnapshot, PlayStatus, UserData};
use irori_ui::UiColors;
use irori_ui::components::{PillTone, SectionTitle, pill_div};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::{hairline_strong, surface_inset};
use irori_ui::{Route, backend, navigate, play_status};

use super::backlog::{Backlog, Mark, Verdict};
use super::hero::{
    RingSpec, between, big_number, chip, cover_thumb, dot, dotted_row, glow_shadow, h_line,
    hero_headline, icon_btn, legend_dot, mono_xs, muted_xs, progress_ring, row_mid, sm,
    stepper_pill, text_tip, tinted_action_btn, wrap_row, xs,
};
use super::model::days_in_year;
use super::{StatsView, text};

const DEFAULT_GOAL: u32 = 12;
const TIMELINE_MIN_REM: f32 = 3.2;
const MARK_REM: f32 = 2.25;
const MARK_GAP: f32 = 0.035;
const MARK_LANES: usize = 3;

impl StatsView {
    pub(super) fn render_backlog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = self.backlog.clone() else {
            return div().into_any_element();
        };
        let (library, user) = Self::library_data(cx);
        let art = b
            .beaten
            .iter()
            .rev()
            .find_map(|m| library.get(&m.id))
            .and_then(|g| g.hero_art())
            .map(str::to_owned);
        let hero = self.render_hero(
            art,
            self.render_backlog_headline(&b, cx),
            Some(self.render_goal(&b, cx)),
            window,
            cx,
        );
        v_flex()
            .gap_5()
            .child(hero)
            .child(self.render_year(&b, &library, &user, cx))
            .child(self.render_library_bar(&b, cx))
            .children(self.render_backlog_extras(cx))
            .into_any_element()
    }

    fn render_backlog_headline(&self, b: &Backlog, cx: &Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let verdict_chip = b.verdict.map(|v| {
            let (icon, key, color) = verdict_style(v, cx);
            chip(Some(icon), t(key), color)
        });
        let mut facts = vec![text::count(
            "library.stats.backlog.abandoned_one",
            "library.stats.backlog.abandoned_other",
            b.abandoned.len() as u64,
        )];
        if b.beaten_minutes > 0 {
            facts.push(text::hours(b.beaten_minutes));
        }
        if let Some(days) = b.median_days_to_beat {
            facts.push(text::count(
                "library.stats.backlog.median_days_one",
                "library.stats.backlog.median_days_other",
                u64::from(days),
            ));
        }
        facts.push(text::count(
            "library.stats.backlog.in_library_one",
            "library.stats.backlog.in_library_other",
            b.library_total() as u64,
        ));
        hero_headline(
            t_args(
                "library.stats.backlog.eyebrow",
                &[("year", &b.year.to_string())],
            ),
            wrap_row(0.75)
                .child(
                    h_flex()
                        .gap_2()
                        .items_baseline()
                        .child(big_number(b.beaten.len().to_string().into()))
                        .child(div().text_2xl().font_bold().child(text::count_word(
                            "library.stats.backlog.beaten_word_one",
                            "library.stats.backlog.beaten_word_other",
                            b.beaten.len() as u64,
                        ))),
                )
                .children(verdict_chip)
                .into_any_element(),
            Some(dotted_row(facts, c.muted)),
            cx,
        )
    }

    fn render_goal(&self, b: &Backlog, cx: &mut Context<Self>) -> AnyElement {
        let (c, theme, year) = (UiColors::of(cx), cx.theme(), b.year);
        let set_goal = move |goal: Option<u32>, cx: &mut App| {
            let b = backend(cx);
            irori_ui::state::run_infallible(
                cx,
                async move { b.userdata.set_backlog_goal(year, goal) },
            )
            .detach();
        };
        let card = row_mid(0.75)
            .flex_shrink_0()
            .px_4()
            .py_3()
            .rounded(theme.radius_lg)
            .bg(c.bg.opacity(0.76))
            .border_1()
            .border_color(hairline_strong(cx));
        let Some(goal) = b.goal else {
            return card
                .child(tinted_action_btn(
                    "stats-goal-set",
                    IconName::Target,
                    t_args(
                        "library.stats.goal.set_year",
                        &[("year", &year.to_string())],
                    ),
                    None,
                    false,
                    Box::new(move |_, _, cx| set_goal(Some(DEFAULT_GOAL), cx)),
                    cx,
                ))
                .into_any_element();
        };
        let beaten = b.beaten.len() as u32;
        let pct_raw = beaten as f32 / goal as f32 * 100.;
        let ring = progress_ring(
            RingSpec {
                id: "stats-goal-ring",
                size_rem: 5.2,
                color: if beaten >= goal { c.success } else { c.primary },
                percent: pct_raw.min(100.),
                a11y: t_args(
                    "library.stats.goal.progress",
                    &[("beaten", &beaten.to_string()), ("goal", &goal.to_string())],
                ),
                top: h_flex()
                    .items_baseline()
                    .child(div().text_lg().font_extrabold().child(beaten.to_string()))
                    .child(xs(format!("/{goal}"), c.muted))
                    .into_any_element(),
                bottom: format!("{}%", pct_raw.round() as u32).into(),
            },
            cx,
        );
        let mut meta_lines = Vec::new();
        if let Some(p) = b.pace {
            meta_lines.push(match p.every_days {
                Some(days) => t_args(
                    "library.stats.goal.every",
                    &[
                        ("days", &days.to_string()),
                        ("remaining", &p.remaining.to_string()),
                    ],
                ),
                None => t_args(
                    "library.stats.goal.projected",
                    &[("count", &p.projected.to_string())],
                ),
            });
        }
        let planned = b.count(EffectiveStatus::PlanToPlay);
        if planned > 0 && b.verdict != Some(Verdict::Missed) {
            meta_lines.push(text::count(
                "library.stats.goal.planned_one",
                "library.stats.goal.planned_other",
                planned as u64,
            ));
        }
        let goal_btn = |id, icon, key, next| {
            icon_btn(
                id,
                icon,
                t(key),
                true,
                false,
                Box::new(move |_, _, cx| set_goal(next, cx)),
            )
        };
        let stepper = stepper_pill(
            goal_btn(
                "stats-goal-less",
                IconName::Minus,
                "library.stats.goal.less",
                goal.checked_sub(1).filter(|g| *g > 0),
            ),
            div()
                .min_w(rems(1.9))
                .text_center()
                .font_family(theme.mono_font_family.clone())
                .text_sm()
                .font_bold()
                .child(goal.to_string())
                .into_any_element(),
            goal_btn(
                "stats-goal-more",
                IconName::Plus,
                "library.stats.goal.more",
                Some(goal.saturating_add(1)),
            ),
            cx,
        );
        card.child(ring)
            .child(
                v_flex()
                    .gap_1p5()
                    .max_w(rems(16.))
                    .child(between(
                        xs(
                            t_args("library.stats.goal.title", &[("year", &year.to_string())]),
                            c.muted,
                        )
                        .font_semibold(),
                        goal_btn(
                            "stats-goal-clear",
                            IconName::X,
                            "library.stats.goal.clear",
                            None,
                        ),
                    ))
                    .child(stepper)
                    .children(meta_lines.into_iter().map(|line| muted_xs(line, cx))),
            )
            .into_any_element()
    }

    fn render_year(
        &self,
        b: &Backlog,
        library: &LibrarySnapshot,
        user: &UserData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        let legend = |s: PlayStatus| {
            legend_dot(play_status::color(s, cx), play_status::label(s))
                .text_xs()
                .text_color(muted)
        };
        panel(cx)
            .gap_4()
            .child(
                SectionTitle::new(t("library.stats.year.title")).trailing(
                    row_mid(0.75)
                        .child(legend(PlayStatus::Beaten))
                        .child(legend(PlayStatus::Abandoned)),
                ),
            )
            .child(timeline(b, library, user, cx))
            .into_any_element()
    }

    fn render_library_bar(&self, b: &Backlog, cx: &mut Context<Self>) -> AnyElement {
        let (c, hover, total_count) = (UiColors::of(cx), cx.theme().list_hover, b.library_total());
        let total = total_count.max(1) as f32;
        let segments = b
            .library
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|&(status, n)| {
                let pct = (n as f32 / total * 100.).round() as u32;
                let tip: SharedString =
                    format!("{} · {n} ({pct}%)", play_status::label(status)).into();
                div()
                    .id(ElementId::Name(
                        format!("stats-library-seg-{status:?}").into(),
                    ))
                    .h_full()
                    .w(relative(n as f32 / total))
                    .bg(play_status::color(status, cx))
                    .cursor_pointer()
                    .tooltip(text_tip(tip))
                    .on_click(move |_, _, cx| show_in_library(status, cx))
            });
        let status_pills = b.library.iter().map(|&(status, n)| {
            let color = play_status::color(status, cx);
            let pct = if total_count > 0 {
                (n as f32 / total * 100.).round() as u32
            } else {
                0
            };
            surface_inset(cx)
                .id(ElementId::Name(format!("stats-library-{status:?}").into()))
                .keyboard_focusable(cx)
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .rounded_full()
                .cursor_pointer()
                .when(n == 0, |d| d.opacity(0.55))
                .hover(move |s| s.bg(hover).border_color(color.opacity(0.45)))
                .on_click(move |_, _, cx| show_in_library(status, cx))
                .child(dot(0.5, color))
                .child(
                    div()
                        .font_medium()
                        .text_color(c.fg)
                        .child(play_status::label(status)),
                )
                .child(mono_xs(n.to_string(), c.fg, cx).font_semibold())
                .child(mono_xs(format!("{pct}%"), c.muted, cx))
        });
        panel(cx)
            .gap_3()
            .child(
                SectionTitle::new(t("library.stats.library.title")).trailing(mono_xs(
                    text::count(
                        "library.stats.library.games_one",
                        "library.stats.library.games_other",
                        total_count as u64,
                    ),
                    c.muted,
                    cx,
                )),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(rems(0.75))
                    .gap(rems(0.125))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(c.muted_bg.opacity(0.55))
                    .children(segments),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .text_xs()
                    .children(status_pills),
            )
            .into_any_element()
    }
}

fn verdict_style(verdict: Verdict, cx: &App) -> (IconName, &'static str, Hsla) {
    let c = UiColors::of(cx);
    match verdict {
        Verdict::Ahead => (IconName::TrendingUp, "library.stats.goal.ahead", c.success),
        Verdict::OnPace => (
            IconName::CircleCheck,
            "library.stats.goal.on_pace",
            c.success,
        ),
        Verdict::SlightlyBehind => (
            IconName::TrendingDown,
            "library.stats.goal.slightly_behind",
            c.warning,
        ),
        Verdict::Behind => (
            IconName::TrendingDown,
            "library.stats.goal.behind",
            c.danger,
        ),
        Verdict::Reached => (IconName::Trophy, "library.stats.goal.reached", c.success),
        Verdict::Missed => (IconName::CircleX, "library.stats.goal.missed", c.danger),
    }
}

fn show_in_library(status: EffectiveStatus, cx: &mut App) {
    if let Some(filters) = crate::filters_panel::active_filters(cx) {
        filters.update(cx, |m, cx| {
            m.update(
                |f| {
                    f.clear_all();
                    f.statuses = [status].into();
                },
                cx,
            )
        });
    }
    navigate(Route::Library, cx);
}

fn year_fraction(day: NaiveDate) -> f32 {
    (day.ordinal0() as f32 + 0.5) / days_in_year(day.year()) as f32
}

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

fn timeline(
    b: &Backlog,
    library: &LibrarySnapshot,
    user: &UserData,
    cx: &mut Context<StatsView>,
) -> AnyElement {
    let (c, axis, cover_h) = (UiColors::of(cx), hairline_strong(cx), MARK_REM * 1.5);
    let (beaten_lanes, abandoned_lanes) = (lanes(&b.beaten), lanes(&b.abandoned));
    let side_h = |ll: &[usize], gap: f32| {
        ll.iter()
            .max()
            .map_or(TIMELINE_MIN_REM, |top| {
                gap + (*top as f32 + 1.) * (cover_h + 0.35) + 0.8
            })
            .max(TIMELINE_MIN_REM)
    };
    let middle = side_h(&beaten_lanes, 0.85);
    let height = middle + side_h(&abandoned_lanes, 1.55) + 0.4;
    let today = chrono::Local::now().date_naive();

    let ticks = (1..=12)
        .filter_map(|m| NaiveDate::from_ymd_opt(b.year, m, 1))
        .map(|first| {
            div()
                .absolute()
                .left(relative((year_fraction(first) - 0.5 / 365.).max(0.)))
                .top(rems(middle))
                .child(div().w(px(1.)).h(rems(0.45)).bg(axis))
                .child(
                    xs(text::month_short(first), c.muted)
                        .ml(rems(0.25))
                        .mt(rems(0.05)),
                )
        });

    let (mut stems, mut marks) = (Vec::new(), Vec::new());
    for (list, list_lanes, above, color) in [
        (
            &b.beaten,
            &beaten_lanes,
            true,
            play_status::color(PlayStatus::Beaten, cx),
        ),
        (
            &b.abandoned,
            &abandoned_lanes,
            false,
            play_status::color(PlayStatus::Abandoned, cx),
        ),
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
                    .bg(color.opacity(if above { 0.5 } else { 0.4 })),
            );
            marks.push(
                dot(0.45, color)
                    .absolute()
                    .left(relative(x))
                    .top(rems(middle - 0.225))
                    .ml(rems(-0.225))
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
                    .tooltip(text_tip(tip))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game_sheet(id.clone(), window, cx)
                    }))
                    .child(cover_thumb(&game, MARK_REM, 4.))
                    .into_any_element(),
            );
        }
    }

    let today_line = (today.year() == b.year).then(|| {
        let frac = year_fraction(today);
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
                    .bg(c.primary.opacity(0.65))
                    .shadow(glow_shadow(c.primary.opacity(0.45), 8.)),
            )
            .child(
                pill_div(
                    t("library.stats.year.today"),
                    PillTone::Primary,
                    None,
                    false,
                    cx,
                )
                .absolute()
                .top_0()
                .map(|d| {
                    if frac > 0.85 {
                        d.right(rems(0.4))
                    } else {
                        d.left(rems(0.4))
                    }
                }),
            )
    });
    let empty = (b.beaten.is_empty() && b.abandoned.is_empty()).then(|| {
        sm(t("library.stats.year.empty"), c.muted)
            .absolute()
            .top(rems(1.))
            .left_0()
            .right_0()
            .text_center()
    });
    div()
        .relative()
        .w_full()
        .h(rems(height))
        .child(h_line(axis).top(rems(middle)))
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
