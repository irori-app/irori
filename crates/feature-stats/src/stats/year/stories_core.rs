//! Core stories of the Year in review (Intro, Numbers, Top Game, Top Games,
//! Months, Records, Rhythm, Comebacks, New & Beaten, Stores).

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div, relative,
    rems,
};
use irori_core::GameId;
use irori_ui::UiColors;
use irori_ui::i18n::{t, t_args};

use super::compute::Daypart;
use super::motion::{count_up, stagger, stagger_flex};
use super::primitives::{
    ColumnSpec, StoryCtx, bar_row, columns, cover_strip, delta_pill, display, eyebrow, glass_card,
    glass_pill, hours, lede, percent, rank_badge, record, tile, year_facts,
};
use super::view::YearReviewView;
use crate::stats::hero::{col_grow, pct_delta, row_mid, sm, trunc, wrap_row};
use crate::stats::text;

const COVER_ROW: usize = 6;
const TOP_GAMES: usize = 5;

pub(super) const WEEKDAYS: [&str; 7] = [
    "library.year.weekday.monday",
    "library.year.weekday.tuesday",
    "library.year.weekday.wednesday",
    "library.year.weekday.thursday",
    "library.year.weekday.friday",
    "library.year.weekday.saturday",
    "library.year.weekday.sunday",
];

impl YearReviewView {
    pub(super) fn story_intro(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let cover_w = if c.compact { 5.2 } else { 7.0 };
        let year_rem = if c.compact { 7.2 } else { 9.5 };
        let covers: Vec<AnyElement> = cover_strip(
            c.r.games.iter().map(|g| &g.id),
            cover_w,
            COVER_ROW,
            c.snapshot,
        )
        .into_iter()
        .enumerate()
        .map(|(ix, el)| stagger(c.slide_key, 3 + ix, div().child(el), cx))
        .collect();
        c.col(
            "library.year.intro.eyebrow",
            Some((c.r.year.to_string().into(), year_rem)),
            cx,
        )
        .child(stagger(
            c.slide_key,
            2,
            lede(t("library.year.intro.title"), c.ink),
            cx,
        ))
        .child(
            h_flex()
                .pt(rems(if c.compact { 0.35 } else { 0.75 }))
                .gap(rems(if c.compact { 0.5 } else { 0.75 }))
                .flex_wrap()
                .items_end()
                .children(covers),
        )
        .child(stagger(
            c.slide_key,
            10,
            sm(t("library.year.intro.hint"), c.ink.muted).pt(rems(if c.compact {
                0.15
            } else {
                0.5
            })),
            cx,
        ))
        .into_any_element()
    }

    pub(super) fn story_numbers(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let change = c.r.change_percent().map(|pct| {
            let (raw, icon, change_str) = pct_delta(pct, UiColors::of(cx));
            let color = irori_ui::style::legible(
                if pct == 0 { c.ink.muted } else { raw },
                &c.ink.surfaces,
                irori_ui::style::TEXT_CONTRAST,
                cx,
            );
            delta_pill(
                icon,
                t_args(
                    "library.year.numbers.versus",
                    &[
                        ("change", &change_str),
                        ("year", &(c.r.year - 1).to_string()),
                    ],
                ),
                color,
            )
        });
        let avg_tile = (c.r.sessions > 0).then(|| {
            let average = c.r.tracked_seconds / u64::from(c.r.sessions);
            (
                text::duration(average).to_string(),
                t("library.year.word.average_session"),
            )
        });
        let minutes = c.r.seconds / 60;
        let big_hours = count_up(
            SharedString::from(format!("yr-num-hours-{}", c.slide_key)),
            minutes,
            80,
            c.sz(7.5),
            text::hours,
            cx,
        );
        let tiles: Vec<AnyElement> = year_facts(c.r)
            .into_iter()
            .chain(avg_tile)
            .enumerate()
            .map(|(ix, (v, cap))| {
                stagger_flex(
                    c.slide_key,
                    3 + ix,
                    if c.compact { 7.5 } else { 9. },
                    tile(v, cap, c.ink, c.compact),
                    cx,
                )
            })
            .collect();
        c.col("library.year.numbers.eyebrow", None, cx)
            .child(big_hours)
            .child(stagger(
                c.slide_key,
                1,
                lede(t("library.year.numbers.played"), c.ink),
                cx,
            ))
            .children(change.map(|ch| stagger(c.slide_key, 2, ch, cx)))
            .child(
                h_flex()
                    .pt_3()
                    .gap_3()
                    .flex_wrap()
                    .items_stretch()
                    .children(tiles),
            )
            .into_any_element()
    }

    pub(super) fn story_top_game(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(top) = c.r.games.first() else {
            return div().into_any_element();
        };
        let facts = [
            (
                IconName::Trophy,
                t_args(
                    "library.year.top.share",
                    &[("percent", &percent(c.r.share(top)))],
                ),
            ),
            (
                IconName::CalendarDays,
                text::count(
                    "library.year.top.days_one",
                    "library.year.top.days_other",
                    top.days,
                ),
            ),
            (
                IconName::Timer,
                text::count(
                    "library.stats.sessions_one",
                    "library.stats.sessions_other",
                    top.sessions,
                ),
            ),
        ];
        let count_hours = count_up(
            SharedString::from(format!("yr-top-hours-{}", c.slide_key)),
            top.seconds / 60,
            140,
            c.sz(3.),
            text::hours,
            cx,
        );
        row_mid(if c.compact { 1.5 } else { 2.5 })
            .w_full()
            .child(
                col_grow(if c.compact { 0.85 } else { 1.25 })
                    .child(stagger(
                        c.slide_key,
                        0,
                        eyebrow(t("library.year.top.eyebrow"), c.primary, c.ink),
                        cx,
                    ))
                    .child(stagger(
                        c.slide_key,
                        1,
                        div()
                            .line_clamp(2)
                            .child(display(c.title(&top.id), c.sz(4.25))),
                        cx,
                    ))
                    .child(count_hours)
                    .child(stagger(
                        c.slide_key,
                        3,
                        wrap_row(0.5)
                            .pt_1()
                            .children(facts.into_iter().map(|(icon, label)| {
                                glass_pill(c.ink)
                                    .text_sm()
                                    .font_medium()
                                    .text_color(c.ink.text)
                                    .child(Icon::new(icon).xsmall().text_color(c.primary))
                                    .child(label)
                            })),
                        cx,
                    )),
            )
            .children(
                c.cover(&top.id, c.sz(14.5))
                    .map(|cov| stagger(c.slide_key, 2, div().flex_shrink_0().child(cov), cx)),
            )
            .into_any_element()
    }

    pub(super) fn story_top_games(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let top =
            c.r.games
                .first()
                .map_or(0., |g| c.r.share(g))
                .max(f32::EPSILON);
        let rows = c.r.games.iter().take(TOP_GAMES).enumerate().map(|(ix, g)| {
            let meta = format!("{} · {}", hours(g.seconds), percent(c.r.share(g))).into();
            let card = glass_card(c.ink).w_full().px_3p5().py_2p5().child(
                row_mid(0.875)
                    .w_full()
                    .child(rank_badge(ix + 1, c.primary, c.ink))
                    .children(c.cover(&g.id, if c.compact { 2.75 } else { 3.25 }))
                    .child(bar_row(
                        SharedString::from(format!("yr-top-bar-{}-{ix}", c.slide_key)),
                        c.title(&g.id),
                        meta,
                        c.r.share(g) / top,
                        120 + ix as u64 * 70,
                        (c.primary, c.ink),
                        cx,
                    )),
            );
            stagger(c.slide_key, 2 + ix, card, cx)
        });
        c.titled(
            "library.year.top_games.eyebrow",
            "library.year.top_games.title",
            cx,
        )
        .child(v_flex().pt_1().gap_2().children(rows))
        .into_any_element()
    }

    pub(super) fn story_months(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let busiest = c.r.busiest_month();
        let month_day = |m: usize| NaiveDate::from_ymd_opt(c.r.year, m as u32 + 1, 1);
        let headline = busiest.and_then(|m| {
            let secs = *c.r.months.get(m)?;
            let day = month_day(m).unwrap_or_default();
            Some((
                t_args(
                    "library.year.months.busiest",
                    &[("month", &text::month(day)), ("hours", &hours(secs))],
                ),
                3.5,
            ))
        });
        let peak = busiest.and_then(|m| c.r.months.get(m).copied()).map(hours);
        c.col("library.year.months.eyebrow", headline, cx)
            .child(stagger(
                c.slide_key,
                2,
                div().pt_2().child(columns(
                    ColumnSpec {
                        id: "year-month",
                        slide_key: c.slide_key,
                        values: &c.r.months,
                        header: None,
                        peak_label: peak,
                        strong: c.primary,
                        ink: c.ink,
                        compact: c.compact,
                    },
                    |m| month_day(m).map(text::month_short),
                    |m, s| {
                        format!(
                            "{} · {}",
                            text::month(month_day(m).unwrap_or_default()),
                            hours(s)
                        )
                        .into()
                    },
                    cx,
                )),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn story_records(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let mut specs = Vec::new();
        if let Some(s) = &c.r.longest_session {
            specs.push((
                IconName::Timer,
                t("library.year.records.session"),
                text::duration(s.seconds),
                t_args(
                    "library.year.records.session_detail",
                    &[
                        ("title", &c.title(&s.game)),
                        ("date", &text::long_date(s.start.date())),
                    ],
                ),
            ));
        }
        if let Some(run) = c.r.longest_streak.filter(|run| run.days > 1) {
            let end = run.start + chrono::Days::new(u64::from(run.days - 1));
            specs.push((
                IconName::Flame,
                t("library.year.records.streak"),
                text::count(
                    "library.year.records.streak_days_one",
                    "library.year.records.streak_days_other",
                    run.days,
                ),
                t_args(
                    "library.year.records.streak_detail",
                    &[
                        ("from", &text::long_date(run.start)),
                        ("to", &text::long_date(end)),
                    ],
                ),
            ));
        }
        if let Some((day, seconds)) = c.r.busiest_day {
            specs.push((
                IconName::CalendarDays,
                t("library.year.records.day"),
                text::duration(seconds),
                text::long_date(day),
            ));
        }
        let cards = specs
            .into_iter()
            .enumerate()
            .map(|(ix, (icon, cap, val, detail))| {
                stagger_flex(
                    c.slide_key,
                    2 + ix,
                    14.5,
                    record(icon, cap, val, detail, c.primary, c.ink, c.compact),
                    cx,
                )
            });
        c.titled(
            "library.year.records.eyebrow",
            "library.year.records.title",
            cx,
        )
        .child(
            h_flex()
                .pt_2()
                .gap_4()
                .flex_wrap()
                .items_stretch()
                .children(cards),
        )
        .into_any_element()
    }

    pub(super) fn story_rhythm(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let headline = c.r.daypart().map(|part| {
            let key = match part {
                Daypart::Morning => "library.year.rhythm.morning",
                Daypart::Afternoon => "library.year.rhythm.afternoon",
                Daypart::Evening => "library.year.rhythm.evening",
                Daypart::Night => "library.year.rhythm.night",
            };
            (t(key), 3.5)
        });
        let busiest_day = c.r.busiest_weekday();
        let weekday = busiest_day
            .and_then(|d| WEEKDAYS.get(d))
            .map(|key| t_args("library.year.rhythm.weekday", &[("weekday", &t(key))]));
        let peak_hour =
            c.r.hours
                .iter()
                .enumerate()
                .max_by_key(|(_, s)| **s)
                .filter(|(_, s)| **s > 0)
                .map(|(h, &s)| SharedString::from(format!("{h:02}:00 · {}", hours(s))));
        // 5 January 2026 is a Monday.
        let weekday_labels: Vec<SharedString> = (0..7)
            .map(|d| {
                text::weekday_short(NaiveDate::from_ymd_opt(2026, 1, 5 + d).unwrap_or_default())
            })
            .collect();
        let peak_weekday = busiest_day.and_then(|d| {
            let secs = *c.r.weekdays.get(d)?;
            let short = weekday_labels
                .get(d)
                .cloned()
                .or_else(|| WEEKDAYS.get(d).map(|k| t(k)))?;
            Some(SharedString::from(format!("{short} · {}", hours(secs))))
        });
        let slot = |grow, el| {
            div()
                .flex_grow(grow)
                .flex_basis(relative(0.))
                .min_w_0()
                .child(el)
        };
        c.col("library.year.rhythm.eyebrow", headline, cx)
            .children(weekday.map(|w| stagger(c.slide_key, 2, lede(w, c.ink), cx)))
            .child(stagger(
                c.slide_key,
                3,
                h_flex()
                    .pt_2()
                    .gap_4()
                    .items_stretch()
                    .child(slot(
                        3.,
                        columns(
                            ColumnSpec {
                                id: "year-hour",
                                slide_key: c.slide_key,
                                values: &c.r.hours,
                                header: Some((t("library.year.rhythm.hours"), peak_hour)),
                                peak_label: None,
                                strong: c.primary,
                                ink: c.ink,
                                compact: c.compact,
                            },
                            |h| (h % 6 == 0).then(|| SharedString::from(format!("{h:02}"))),
                            |h, s| format!("{h:02}:00 · {}", hours(s)).into(),
                            cx,
                        ),
                    ))
                    .child(slot(
                        1.,
                        columns(
                            ColumnSpec {
                                id: "year-weekday",
                                slide_key: c.slide_key,
                                values: &c.r.weekdays,
                                header: Some((t("library.year.rhythm.days"), peak_weekday)),
                                peak_label: None,
                                strong: c.primary,
                                ink: c.ink,
                                compact: c.compact,
                            },
                            |d| weekday_labels.get(d).cloned(),
                            |d, s| {
                                let name = WEEKDAYS.get(d).map(|k| t(k)).unwrap_or_default();
                                format!("{name} · {}", hours(s)).into()
                            },
                            cx,
                        ),
                    )),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn story_comebacks(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let rows = c.r.comebacks.iter().enumerate().map(|(ix, cb)| {
            let key = if cb.rested == 1 {
                "library.year.comebacks.after_one"
            } else {
                "library.year.comebacks.after_other"
            };
            let detail = t_args(
                key,
                &[
                    ("count", &cb.rested.to_string()),
                    ("date", &text::long_date(cb.back)),
                ],
            );
            let card = glass_card(c.ink).w_full().px_3p5().py_2p5().child(
                row_mid(1.).w_full().children(c.cover(&cb.id, 3.75)).child(
                    col_grow(0.25)
                        .child(trunc(c.title(&cb.id)).text_lg().font_semibold())
                        .child(sm(detail, c.ink.panel_muted)),
                ),
            );
            stagger(c.slide_key, 2 + ix, card, cx)
        });
        c.titled(
            "library.year.comebacks.eyebrow",
            "library.year.comebacks.title",
            cx,
        )
        .child(v_flex().pt_2().gap_2p5().children(rows))
        .into_any_element()
    }

    pub(super) fn story_new_and_beaten(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let groups: [(&str, &str, IconName, Vec<&GameId>); 2] = [
            (
                "library.year.word.new_games_one",
                "library.year.word.new_games_other",
                IconName::Sparkles,
                c.r.new_games.iter().collect(),
            ),
            (
                "library.year.word.beaten_one",
                "library.year.word.beaten_other",
                IconName::Trophy,
                c.r.beaten.iter().map(|(id, _)| id).collect(),
            ),
        ];
        let cols = groups
            .into_iter()
            .filter(|g| !g.3.is_empty())
            .enumerate()
            .map(|(ix, (one, other, icon, ids))| {
                let count = ids.len();
                let card = glass_card(c.ink)
                    .w_full()
                    .h_full()
                    .p_5()
                    .gap_3()
                    .child(
                        row_mid(0.75)
                            .child(Icon::new(icon).large().text_color(c.primary))
                            .child(count_up(
                                SharedString::from(format!("yr-nb-{}-{ix}", c.slide_key)),
                                count as u64,
                                120 + ix as u64 * 80,
                                c.sz(3.5),
                                |n| n.to_string().into(),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_base()
                            .text_color(c.ink.panel_muted)
                            .child(text::count_word(one, other, count as u64)),
                    )
                    .child(
                        h_flex()
                            .pt_2()
                            .gap_2()
                            .flex_wrap()
                            .children(cover_strip(ids, 4., COVER_ROW, c.snapshot)),
                    );
                stagger_flex(c.slide_key, 2 + ix, 15., card, cx)
            });
        c.titled("library.year.new.eyebrow", "library.year.new.title", cx)
            .child(
                h_flex()
                    .pt_2()
                    .gap_4()
                    .flex_wrap()
                    .items_stretch()
                    .children(cols),
            )
            .into_any_element()
    }

    pub(super) fn story_stores(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let top = c.r.stores.first().map_or(1, |(_, s)| *s).max(1);
        let rows = c.r.stores.iter().enumerate().map(|(ix, &(ref runner, s))| {
            bar_row(
                SharedString::from(format!("yr-store-{}-{ix}", c.slide_key)),
                irori_ui::i18n::runner_name(runner),
                hours(s),
                s as f32 / top as f32,
                120 + ix as u64 * 70,
                (c.primary, c.ink),
                cx,
            )
        });
        let systems = c.r.systems.iter().map(|(id, s)| {
            let name = irori_engines::systems::get(id).map_or(id.clone(), |sys| sys.name.clone());
            glass_pill(c.ink)
                .text_sm()
                .child(div().font_semibold().child(name))
                .child(div().text_color(c.ink.panel_muted).child(hours(*s)))
        });
        c.titled(
            "library.year.stores.eyebrow",
            "library.year.stores.title",
            cx,
        )
        .child(stagger(
            c.slide_key,
            2,
            glass_card(c.ink)
                .w_full()
                .max_w(rems(44.))
                .p_5()
                .gap_4()
                .children(rows),
            cx,
        ))
        .when(!c.r.systems.is_empty(), |d| {
            d.child(stagger(
                c.slide_key,
                3,
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("library.year.stores.systems")),
                    )
                    .child(h_flex().gap_2().flex_wrap().children(systems)),
                cx,
            ))
        })
        .into_any_element()
    }
}
