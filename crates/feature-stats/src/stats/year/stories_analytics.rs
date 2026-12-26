//! Session analytics stories: fun time comparisons, interactive Guess your
//! top 3, 7x24 hour-by-weekday heatmap, longest sessions, longest break, and
//! local badges.

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::UiColors;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::analytics::{Badge, BadgeKind, Comparison, ComparisonKind};
use super::motion::{count_up, stagger, stagger_flex};
use super::primitives::{
    StoryCtx, bar_row, glass_card, glass_pill, hours, lede, rank_badge, tinted_pill,
};
use super::stories_core::WEEKDAYS;
use super::view::YearReviewView;
use crate::stats::hero::{
    col_grow, flex_center, row_mid, sm, stop_left, text_tip, trunc, wrap_row, xs,
};
use crate::stats::text;

fn comparison_meta(cmp: Comparison) -> (IconName, SharedString) {
    let n = cmp.count;
    let formatted = irori_ui::i18n::format_int(n);
    match cmp.kind {
        ComparisonKind::Movies => (
            IconName::Clapperboard,
            t_args(
                if n == 1 {
                    "library.year.comparisons.movies_one"
                } else {
                    "library.year.comparisons.movies_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::Marathons => (
            IconName::Flame,
            t_args(
                if n == 1 {
                    "library.year.comparisons.marathons_one"
                } else {
                    "library.year.comparisons.marathons_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::Books => (
            IconName::BookOpen,
            t_args(
                if n == 1 {
                    "library.year.comparisons.books_one"
                } else {
                    "library.year.comparisons.books_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::Flights => (
            IconName::Plane,
            t_args(
                if n == 1 {
                    "library.year.comparisons.flights_one"
                } else {
                    "library.year.comparisons.flights_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::Seasons => (
            IconName::Tv,
            t_args(
                if n == 1 {
                    "library.year.comparisons.seasons_one"
                } else {
                    "library.year.comparisons.seasons_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::WorkWeeks => (
            IconName::CalendarDays,
            t_args(
                if n == 1 {
                    "library.year.comparisons.work_weeks_one"
                } else {
                    "library.year.comparisons.work_weeks_other"
                },
                &[("count", &formatted)],
            ),
        ),
        ComparisonKind::Episodes => (
            IconName::Tv,
            t_args(
                if n == 1 {
                    "library.year.comparisons.episodes_one"
                } else {
                    "library.year.comparisons.episodes_other"
                },
                &[("count", &formatted)],
            ),
        ),
    }
}

pub(super) fn badge_title(kind: BadgeKind) -> SharedString {
    t(match kind {
        BadgeKind::NightOwl => "library.year.badges.night_owl",
        BadgeKind::EarlyBird => "library.year.badges.early_bird",
        BadgeKind::Marathoner => "library.year.badges.marathoner",
        BadgeKind::Streaker => "library.year.badges.streaker",
        BadgeKind::Explorer => "library.year.badges.explorer",
        BadgeKind::Finisher => "library.year.badges.finisher",
        BadgeKind::Loyal => "library.year.badges.loyal",
        BadgeKind::WeekendWarrior => "library.year.badges.weekend_warrior",
        BadgeKind::Multiverse => "library.year.badges.multiverse",
        BadgeKind::TrophyHunter => "library.year.badges.trophy_hunter",
        BadgeKind::Shutterbug => "library.year.badges.shutterbug",
        BadgeKind::Dedicated => "library.year.badges.dedicated",
    })
}

fn badge_icon(kind: BadgeKind) -> IconName {
    match kind {
        BadgeKind::NightOwl => IconName::MoonStar,
        BadgeKind::EarlyBird => IconName::Sun,
        BadgeKind::Marathoner => IconName::Timer,
        BadgeKind::Streaker => IconName::Flame,
        BadgeKind::Explorer => IconName::Compass,
        BadgeKind::Finisher => IconName::Trophy,
        BadgeKind::Loyal => IconName::Heart,
        BadgeKind::WeekendWarrior => IconName::CalendarDays,
        BadgeKind::Multiverse => IconName::Layers,
        BadgeKind::TrophyHunter => IconName::Medal,
        BadgeKind::Shutterbug => IconName::Camera,
        BadgeKind::Dedicated => IconName::Crown,
    }
}

fn badge_detail(b: Badge) -> SharedString {
    let m = b.metric.to_string();
    match b.kind {
        BadgeKind::NightOwl => t_args("library.year.badges.night_owl_detail", &[("percent", &m)]),
        BadgeKind::EarlyBird => t_args("library.year.badges.early_bird_detail", &[("percent", &m)]),
        BadgeKind::Marathoner => t_args(
            "library.year.badges.marathoner_detail",
            &[("duration", &text::duration(b.metric))],
        ),
        BadgeKind::Streaker => t_args("library.year.badges.streaker_detail", &[("count", &m)]),
        BadgeKind::Explorer => t_args("library.year.badges.explorer_detail", &[("count", &m)]),
        BadgeKind::Finisher => t_args("library.year.badges.finisher_detail", &[("count", &m)]),
        BadgeKind::Loyal => t_args("library.year.badges.loyal_detail", &[("percent", &m)]),
        BadgeKind::WeekendWarrior => t_args(
            "library.year.badges.weekend_warrior_detail",
            &[("percent", &m)],
        ),
        BadgeKind::Multiverse => t_args("library.year.badges.multiverse_detail", &[("count", &m)]),
        BadgeKind::TrophyHunter => {
            t_args("library.year.badges.trophy_hunter_detail", &[("count", &m)])
        }
        BadgeKind::Shutterbug => t_args("library.year.badges.shutterbug_detail", &[("count", &m)]),
        BadgeKind::Dedicated => t_args("library.year.badges.dedicated_detail", &[("count", &m)]),
    }
}

impl YearReviewView {
    pub(super) fn story_comparisons(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(&lead) = c.r.extras.comparisons.first() else {
            return div().into_any_element();
        };
        let (lead_icon, _) = comparison_meta(lead);
        let lead_kind = lead.kind;
        let lead_text = count_up(
            SharedString::from(format!("yr-cmp-lead-{}", c.slide_key)),
            lead.count,
            80,
            c.sz(3.4),
            move |n| {
                comparison_meta(Comparison {
                    kind: lead_kind,
                    count: n.max(1),
                })
                .1
            },
            cx,
        );
        let cards =
            c.r.extras
                .comparisons
                .iter()
                .skip(1)
                .enumerate()
                .map(|(ix, &cmp)| {
                    let (icon, _) = comparison_meta(cmp);
                    let kind = cmp.kind;
                    let card = glass_card(c.ink)
                        .w_full()
                        .h_full()
                        .p(rems(if c.compact { 0.9 } else { 1.25 }))
                        .gap_2p5()
                        .child(
                            flex_center()
                                .size(rems(2.35))
                                .rounded_full()
                                .bg(c.primary.opacity(0.16))
                                .border_1()
                                .border_color(c.primary.opacity(0.34))
                                .child(Icon::new(icon).small().text_color(c.primary)),
                        )
                        .child(count_up(
                            SharedString::from(format!("yr-cmp-{}-{ix}", c.slide_key)),
                            cmp.count,
                            140 + ix as u64 * 80,
                            c.sz(1.55),
                            move |n| {
                                comparison_meta(Comparison {
                                    kind,
                                    count: n.max(1),
                                })
                                .1
                            },
                            cx,
                        ));
                    stagger_flex(c.slide_key, 3 + ix, 13., card, cx)
                });

        c.col("library.year.comparisons.eyebrow", None, cx)
            .child(stagger(
                c.slide_key,
                1,
                row_mid(0.85)
                    .child(
                        flex_center()
                            .size(rems(if c.compact { 2.75 } else { 3.5 }))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(c.primary.opacity(0.18))
                            .border_1()
                            .border_color(c.primary.opacity(0.38))
                            .child(Icon::new(lead_icon).large().text_color(c.primary)),
                    )
                    .child(div().flex_1().min_w_0().child(lead_text)),
                cx,
            ))
            .child(stagger(
                c.slide_key,
                2,
                lede(
                    t_args(
                        "library.year.comparisons.subtitle",
                        &[("hours", &hours(c.r.seconds))],
                    ),
                    c.ink,
                ),
                cx,
            ))
            .child(
                h_flex()
                    .pt_2()
                    .gap_3()
                    .flex_wrap()
                    .items_stretch()
                    .children(cards),
            )
            .into_any_element()
    }

    pub(super) fn story_guess_top3(&self, c: StoryCtx<'_>, cx: &mut Context<Self>) -> AnyElement {
        let candidates = &c.r.extras.guess_candidates;
        let top3: Vec<_> = c.r.games.iter().take(3).collect();
        let revealed = self.guess_revealed;
        let success = irori_ui::style::legible(
            UiColors::of(cx).success,
            &c.ink.surfaces,
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let hits = self
            .guess_picks
            .iter()
            .filter(|id| top3.iter().any(|g| g.id == **id))
            .count();

        let cards = candidates.iter().enumerate().map(|(ix, id)| {
            let picked = self.guess_picks.contains(id);
            let actual_rank = top3.iter().position(|g| g.id == *id).map(|r| r + 1);
            let game_secs =
                c.r.games
                    .iter()
                    .find(|g| g.id == *id)
                    .map_or(0, |g| g.seconds);
            let border = match (revealed, actual_rank.is_some(), picked) {
                (true, true, _) => success.opacity(0.75),
                (false, _, true) => c.primary.opacity(0.8),
                _ => c.ink.text.opacity(0.14),
            };
            let bg = match (revealed, actual_rank.is_some(), picked) {
                (true, true, _) => success.opacity(0.14),
                (false, _, true) => c.primary.opacity(0.16),
                _ => c.ink.panel,
            };
            let badge = if revealed {
                actual_rank.map(|r| {
                    tinted_pill(
                        picked.then_some(IconName::Check),
                        format!("#{r}").into(),
                        if picked { success } else { c.primary },
                    )
                    .px_2p5()
                    .py_0p5()
                    .text_xs()
                    .font_extrabold()
                    .into_any_element()
                })
            } else if picked {
                Some(
                    tinted_pill(
                        Some(IconName::Check),
                        t("library.year.guess.picked"),
                        c.primary,
                    )
                    .px_2p5()
                    .py_0p5()
                    .text_xs()
                    .font_bold()
                    .into_any_element(),
                )
            } else {
                None
            };
            let gid = id.clone();
            let card = stop_left(
                div()
                    .id(SharedString::from(format!("year-guess-card-{ix}")))
                    .debug_selector(move || format!("year-guess-card-{ix}"))
                    .occlude()
                    .keyboard_focusable(cx)
                    .w_full()
                    .h_full()
                    .rounded_xl()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .px_3p5()
                    .py_2p5()
                    .when(!revealed, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_guess(gid.clone(), cx);
                            }))
                    })
                    .child(
                        row_mid(0.75)
                            .w_full()
                            .children(c.cover(id, if c.compact { 2.6 } else { 3.0 }))
                            .child(
                                col_grow(0.15)
                                    .child(trunc(c.title(id)).text_base().font_semibold())
                                    .when(revealed, |col| {
                                        col.child(xs(hours(game_secs), c.ink.panel_muted))
                                    }),
                            )
                            .children(badge),
                    ),
            );
            stagger_flex(
                c.slide_key,
                2 + ix,
                if c.compact { 13.5 } else { 16.5 },
                card,
                cx,
            )
        });

        let mut reveal_btn = CapsuleBtn::new(
            "year-guess-reveal".into(),
            if revealed {
                CapsuleBtnVariant::Outline
            } else {
                CapsuleBtnVariant::Primary
            },
        );
        reveal_btn.icon = Some(if revealed {
            IconName::ArrowRight
        } else {
            IconName::Eye
        });
        reveal_btn.label = Some(t(if revealed {
            "library.year.forward"
        } else {
            "library.year.guess.reveal"
        }));
        reveal_btn.size = gpui_kit::component::Size::Medium;
        reveal_btn.debug_id = Some("year-guess-reveal".into());
        reveal_btn.on_click = Some(Box::new(cx.listener(move |this, _, window, cx| {
            if revealed {
                this.step(1, window, cx);
            } else {
                this.reveal_guess(cx);
            }
        })));

        let status = if revealed {
            let label = match hits {
                3 => t("library.year.guess.score_perfect"),
                0 => t("library.year.guess.score_none"),
                _ => t_args(
                    "library.year.guess.score_some",
                    &[("hits", &hits.to_string())],
                ),
            };
            tinted_pill(
                Some(if hits > 0 {
                    IconName::Sparkles
                } else {
                    IconName::Trophy
                }),
                label,
                if hits > 0 { success } else { c.primary },
            )
            .px_3()
            .py_1()
            .text_sm()
            .font_bold()
            .into_any_element()
        } else {
            glass_pill(c.ink)
                .text_sm()
                .text_color(c.ink.panel_muted)
                .child(t_args(
                    "library.year.guess.selected",
                    &[("count", &self.guess_picks.len().to_string())],
                ))
                .into_any_element()
        };

        c.titled("library.year.guess.eyebrow", "library.year.guess.title", cx)
            .child(
                h_flex()
                    .pt_1()
                    .gap_2p5()
                    .flex_wrap()
                    .items_stretch()
                    .children(cards),
            )
            .child(stop_left(
                wrap_row(0.75)
                    .id("year-guess-actions")
                    .occlude()
                    .pt_2()
                    .child(reveal_btn)
                    .child(status),
            ))
            .into_any_element()
    }

    pub(super) fn story_heatmap(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let peak = c.r.peak_slot();
        let max_secs = peak.map_or(1, |(_, _, s)| s).max(1);
        let headline = peak.and_then(|(day, hour, _)| {
            let day_name = WEEKDAYS.get(day).map(|k| t(k))?;
            Some((
                t_args(
                    "library.year.heatmap.peak",
                    &[("weekday", &day_name), ("hour", &format!("{hour:02}:00"))],
                ),
                3.2,
            ))
        });
        let weekday_labels: Vec<SharedString> = (0..7)
            .map(|d| {
                text::weekday_short(NaiveDate::from_ymd_opt(2026, 1, 5 + d).unwrap_or_default())
            })
            .collect();
        let cell_h = if c.compact { 1.1 } else { 1.5 };

        let hour_header = h_flex()
            .w_full()
            .gap_1()
            .child(div().w(rems(2.6)).flex_shrink_0())
            .children((0..24usize).map(|h| {
                div()
                    .flex_1()
                    .min_w_0()
                    .text_center()
                    .text_xs()
                    .text_color(c.ink.panel_muted)
                    .when(h % 4 == 0 || h == 23, |d| d.child(format!("{h:02}")))
            }));

        let rows = (0..7usize).map(|day| {
            let short = weekday_labels.get(day).cloned().unwrap_or_default();
            let full = WEEKDAYS.get(day).map(|k| t(k)).unwrap_or_default();
            let cells = (0..24usize).map(|hour| {
                let secs =
                    c.r.heatmap
                        .get(day)
                        .and_then(|r| r.get(hour))
                        .copied()
                        .unwrap_or(0);
                let is_peak = peak.is_some_and(|(pd, ph, _)| pd == day && ph == hour);
                let ratio = secs as f32 / max_secs as f32;
                let bg = if secs == 0 {
                    c.ink.text.opacity(0.06)
                } else if ratio < 0.25 {
                    c.primary.opacity(0.24)
                } else if ratio < 0.50 {
                    c.primary.opacity(0.46)
                } else if ratio < 0.78 {
                    c.primary.opacity(0.72)
                } else {
                    c.primary
                };
                let tip: SharedString =
                    format!("{full} {hour:02}:00 · {}", text::duration(secs)).into();
                div()
                    .id(("year-hm-cell", day * 24 + hour))
                    .flex_1()
                    .min_w_0()
                    .h(rems(cell_h))
                    .rounded(px(4.))
                    .bg(bg)
                    .when(is_peak, |d| {
                        d.border_1().border_color(c.ink.text.opacity(0.85))
                    })
                    .tooltip(text_tip(tip))
            });
            let row = row_mid(0.25)
                .w_full()
                .child(
                    xs(short, c.ink.panel_muted)
                        .w(rems(2.6))
                        .flex_shrink_0()
                        .font_semibold(),
                )
                .children(cells);
            stagger(c.slide_key, 2 + day, row, cx)
        });

        let legend = row_mid(0.35)
            .justify_end()
            .text_xs()
            .text_color(c.ink.panel_muted)
            .child(t("library.year.heatmap.less"))
            .children([0.06, 0.24, 0.46, 0.72, 1.0].into_iter().map(|alpha| {
                div().size(rems(0.7)).rounded(px(3.)).bg(if alpha < 0.1 {
                    c.ink.text.opacity(alpha)
                } else {
                    c.primary.opacity(alpha)
                })
            }))
            .child(t("library.year.heatmap.more"));

        c.col("library.year.heatmap.eyebrow", headline, cx)
            .child(
                glass_card(c.ink)
                    .w_full()
                    .p(rems(if c.compact { 0.85 } else { 1.25 }))
                    .gap_1p5()
                    .child(hour_header)
                    .children(rows)
                    .child(div().pt_1().child(legend)),
            )
            .into_any_element()
    }

    pub(super) fn story_longest_sessions(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let top_secs = c.r.longest_sessions.first().map_or(1, |s| s.seconds).max(1);
        let headline =
            c.r.longest_sessions
                .first()
                .map(|s| (text::duration(s.seconds), 3.0));
        let rows = c.r.longest_sessions.iter().enumerate().map(|(ix, s)| {
            let meta: SharedString = format!(
                "{} · {}",
                text::duration(s.seconds),
                text::long_date(s.start.date())
            )
            .into();
            let card = glass_card(c.ink).w_full().px_3p5().py_2().child(
                row_mid(0.75)
                    .w_full()
                    .child(rank_badge(ix + 1, c.primary, c.ink))
                    .children(c.cover(&s.game, if c.compact { 2.1 } else { 2.4 }))
                    .child(bar_row(
                        SharedString::from(format!("yr-sess-{}-{ix}", c.slide_key)),
                        c.title(&s.game),
                        meta,
                        s.seconds as f32 / top_secs as f32,
                        120 + ix as u64 * 70,
                        (c.primary, c.ink),
                        cx,
                    )),
            );
            stagger(c.slide_key, 3 + ix, card, cx)
        });
        c.col("library.year.sessions.eyebrow", headline, cx)
            .gap(rems(if c.compact { 0.55 } else { 0.85 }))
            .child(stagger(
                c.slide_key,
                2,
                sm(t("library.year.sessions.subtitle"), c.ink.muted),
                cx,
            ))
            .child(v_flex().gap_1p5().children(rows))
            .into_any_element()
    }

    pub(super) fn story_longest_break(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let Some(br) = &c.r.longest_break else {
            return div().into_any_element();
        };
        let big_days = count_up(
            SharedString::from(format!("yr-break-days-{}", c.slide_key)),
            u64::from(br.days),
            90,
            c.sz(6.5),
            |n| {
                text::count(
                    "library.year.records.streak_days_one",
                    "library.year.records.streak_days_other",
                    n,
                )
            },
            cx,
        );
        let span = t_args(
            "library.year.break.span",
            &[
                ("from", &text::long_date(br.from)),
                ("to", &text::long_date(br.to)),
            ],
        );
        let returned = glass_card(c.ink).w_full().max_w(rems(38.)).p_4().child(
            row_mid(1.)
                .w_full()
                .children(c.cover(&br.returned_with, 3.75))
                .child(
                    col_grow(0.25)
                        .child(xs(t("library.year.break.returned_with"), c.ink.panel_muted))
                        .child(trunc(c.title(&br.returned_with)).text_lg().font_bold()),
                ),
        );
        c.col("library.year.break.eyebrow", None, cx)
            .child(big_days)
            .child(stagger(c.slide_key, 2, lede(span, c.ink), cx))
            .child(stagger(c.slide_key, 3, returned, cx))
            .into_any_element()
    }

    pub(super) fn story_badges(&self, c: StoryCtx<'_>, cx: &Context<Self>) -> AnyElement {
        let cards = c.r.extras.badges.iter().enumerate().map(|(ix, &b)| {
            let card = glass_card(c.ink)
                .w_full()
                .h_full()
                .p(rems(if c.compact { 0.9 } else { 1.25 }))
                .gap_2()
                .child(
                    row_mid(0.75)
                        .child(
                            flex_center()
                                .size(rems(2.5))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(c.primary.opacity(0.18))
                                .border_1()
                                .border_color(c.primary.opacity(0.38))
                                .child(Icon::new(badge_icon(b.kind)).small().text_color(c.primary)),
                        )
                        .child(
                            col_grow(0.15)
                                .child(trunc(badge_title(b.kind)).text_base().font_bold())
                                .child(sm(badge_detail(b), c.ink.panel_muted)),
                        ),
                );
            stagger_flex(
                c.slide_key,
                2 + ix,
                if c.compact { 13.5 } else { 16.5 },
                card,
                cx,
            )
        });
        c.titled(
            "library.year.badges.eyebrow",
            "library.year.badges.title",
            cx,
        )
        .child(
            h_flex()
                .pt_2()
                .gap_3()
                .flex_wrap()
                .items_stretch()
                .children(cards),
        )
        .into_any_element()
    }
}
