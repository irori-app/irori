//! Bento Row 1 Right of Overview: pulse chips from `Discoveries` plus `NextMilestone` tracks.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::LibrarySnapshot;
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone, SectionTitle};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::surface_inset;

use super::discoveries::{Finding, Metric, NextMilestone};
use super::hero::{
    between, chip, cover_thumb, game_title, mono_xs, pill_box, progress_bar, row_mid, text_tip,
    trunc, xs,
};
use super::overview::Overview;
use super::{StatsView, Tab, text};

#[derive(Clone)]
enum Target {
    Game(GameId),
    Backlog,
    Memories,
}

struct PulsePillSpec {
    id: SharedString,
    icon: IconName,
    cover: Option<Arc<GameInfo>>,
    label: SharedString,
    color: Hsla,
    tooltip: Option<SharedString>,
    target: Option<Target>,
}

impl StatsView {
    pub(super) fn render_pulse_card(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mut pills: Vec<AnyElement> = self
            .discoveries
            .as_ref()
            .map(|d| {
                d.findings
                    .iter()
                    .filter(|s| {
                        !matches!(
                            s.finding,
                            Finding::Streak { .. }
                                | Finding::BusiestDay { .. }
                                | Finding::Variety { .. }
                        )
                    })
                    .take(3)
                    .enumerate()
                    .map(|(ix, s)| self.render_finding_pill(ix, &s.finding, library, cx))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(album) = self
            .album
            .as_ref()
            .filter(|a| a.period == o.period && !a.shots.is_empty())
        {
            pills.push(self.render_target_pill(
                PulsePillSpec {
                    id: "stats-pulse-memories".into(),
                    icon: IconName::Camera,
                    cover: None,
                    label: text::count(
                        "library.stats.overview.captures_one",
                        "library.stats.overview.captures_other",
                        album.shots.len() as u64,
                    ),
                    color: c.info,
                    tooltip: None,
                    target: Some(Target::Memories),
                },
                cx,
            ));
        }
        let pulse_strip = if pills.is_empty() {
            (o.seconds == 0).then(|| {
                h_flex()
                    .child(chip(
                        Some(IconName::Activity),
                        t("library.stats.discoveries.quiet"),
                        c.muted,
                    ))
                    .into_any_element()
            })
        } else {
            Some(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .children(pills)
                    .into_any_element(),
            )
        };
        let show_eta = o.period.is_current(Self::today());
        let milestone_rows: Vec<AnyElement> = match &self.discoveries {
            Some(d) if !d.next.is_empty() => {
                let mut next: Vec<&NextMilestone> = d.next.iter().collect();
                next.sort_by(|a, b| {
                    let (ra, rb) = (
                        a.now as f32 / a.value.max(1) as f32,
                        b.now as f32 / b.value.max(1) as f32,
                    );
                    rb.total_cmp(&ra)
                        .then_with(|| b.estimate.is_some().cmp(&a.estimate.is_some()))
                });
                next.into_iter()
                    .take(3)
                    .map(|n| render_next_milestone(n, show_eta, cx))
                    .collect()
            }
            Some(d) if !d.reached.is_empty() => d
                .reached
                .iter()
                .take(3)
                .map(|m| {
                    let when = m
                        .day
                        .map(text::long_date)
                        .unwrap_or_else(|| t("library.stats.discoveries.before_history"));
                    surface_inset(cx)
                        .px_3()
                        .py_2()
                        .child(between(
                            row_mid(0.5)
                                .min_w_0()
                                .child(Icon::new(IconName::Trophy).xsmall().text_color(c.primary))
                                .child(
                                    trunc(milestone_name(m.metric, m.value))
                                        .text_xs()
                                        .font_semibold(),
                                ),
                            mono_xs(when, c.muted, cx).flex_shrink_0(),
                        ))
                        .into_any_element()
                })
                .collect(),
            _ => Vec::new(),
        };
        panel(cx)
            .flex_grow(5.)
            .flex_basis(relative(0.))
            .min_w(rems(22.))
            .gap_4()
            .child(SectionTitle::new(t("library.stats.overview.pulse")))
            .children(pulse_strip)
            .when(!milestone_rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .gap_2()
                        .child(xs(t("library.stats.span.all"), c.muted).font_medium())
                        .children(milestone_rows),
                )
            })
            .into_any_element()
    }

    fn render_finding_pill(
        &self,
        ix: usize,
        f: &Finding,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let th = cx.theme();
        let kind = kind_label(f.kind());
        let game_spec = |icon, game: &GameId, color, detail: &str| {
            (
                icon,
                library.get(game).cloned(),
                color,
                format!("{} · {detail}", game_title(game, library)),
                Some(Target::Game(game.clone())),
            )
        };
        let plain = |icon, color, detail: &str, target| {
            (icon, None, color, format!("{kind} · {detail}"), target)
        };
        let (icon, cover, color, label, target) = match f {
            Finding::Comeback {
                game, days_away, ..
            } => game_spec(
                IconName::Undo2,
                game,
                th.chart_3,
                &t_args(
                    "library.stats.backlog.shelf.days_short",
                    &[("days", &days_away.to_string())],
                ),
            ),
            Finding::Marathon { game, seconds, .. } => {
                game_spec(IconName::Timer, game, th.primary, &text::duration(*seconds))
            }
            Finding::NewFavourite { game, seconds } => {
                game_spec(IconName::Sparkles, game, th.info, &text::duration(*seconds))
            }
            Finding::Devotion { game, share } => {
                game_spec(IconName::Heart, game, th.chart_5, &pct_str(*share))
            }
            Finding::Streak { days } => plain(
                IconName::Flame,
                th.primary,
                &text::count(
                    "library.year.records.streak_days_one",
                    "library.year.records.streak_days_other",
                    *days,
                ),
                None,
            ),
            Finding::BusiestDay { day, seconds } => (
                IconName::CalendarDays,
                None,
                th.chart_2,
                format!("{} · {}", text::short_date(*day), text::duration(*seconds)),
                None,
            ),
            Finding::NightOwl { share } => {
                plain(IconName::MoonStar, th.chart_4, &pct_str(*share), None)
            }
            Finding::EarlyBird { share } => {
                plain(IconName::Sun, th.warning, &pct_str(*share), None)
            }
            Finding::Weekends { share } => {
                plain(IconName::CalendarDays, th.chart_2, &pct_str(*share), None)
            }
            Finding::Variety { games } => {
                plain(IconName::Layers, th.chart_3, &games.to_string(), None)
            }
            Finding::Beaten { count } => plain(
                IconName::Flag,
                th.success,
                &count.to_string(),
                Some(Target::Backlog),
            ),
        };
        self.render_target_pill(
            PulsePillSpec {
                id: format!("stats-pulse-{ix}").into(),
                icon,
                cover,
                label: label.into(),
                color,
                tooltip: Some(finding_sentence(f, library)),
                target,
            },
            cx,
        )
    }

    fn render_target_pill(&self, spec: PulsePillSpec, cx: &mut Context<Self>) -> AnyElement {
        let fg = legible(spec.color, &[cx.theme().secondary], TEXT_CONTRAST, cx);
        let hover_bg = spec.color.opacity(0.22);
        pill_box(spec.color.opacity(0.14), spec.color.opacity(0.34))
            .id(ElementId::Name(spec.id))
            .max_w(rems(18.))
            .pl(if spec.cover.is_some() {
                rems(0.25)
            } else {
                rems(0.625)
            })
            .pr_2p5()
            .py_1()
            .text_xs()
            .font_semibold()
            .text_color(fg)
            .when_some(spec.tooltip, |d, tip| d.tooltip(text_tip(tip)))
            .when_some(spec.target, |d, target| {
                d.keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, window, cx| match &target {
                        Target::Game(id) => this.open_game_sheet(id.clone(), window, cx),
                        Target::Backlog => this.set_tab(Tab::Backlog, cx),
                        Target::Memories => this.set_tab(Tab::Memories, cx),
                    }))
            })
            .map(|row| match spec.cover {
                Some(game) => row.child(cover_thumb(&game, 1.05, 3.)),
                None => row.child(Icon::new(spec.icon).xsmall().flex_shrink_0().text_color(fg)),
            })
            .child(trunc(spec.label))
            .into_any_element()
    }
}

fn render_next_milestone(n: &NextMilestone, show_eta: bool, cx: &App) -> AnyElement {
    let th = cx.theme();
    let (icon, accent) = match n.metric {
        Metric::Hours => (IconName::Clock, th.primary),
        Metric::Games => (IconName::Gamepad2, th.chart_2),
        Metric::Beaten => (IconName::Flag, th.success),
        Metric::Days => (IconName::CalendarDays, th.chart_3),
    };
    let accent_fg = legible(accent, &[th.secondary, th.muted], TEXT_CONTRAST, cx);
    let progress = (n.now as f32 / n.value.max(1) as f32).clamp(0., 1.);
    let eta = show_eta.then_some(n.estimate).flatten().map(|day| {
        Pill::tonal(
            format!("~{}", text::month_year(day)).into(),
            PillTone::Custom(accent),
        )
        .mono()
    });
    surface_inset(cx)
        .flex()
        .flex_col()
        .w_full()
        .p_3()
        .gap_2()
        .child(between(
            row_mid(0.375)
                .min_w_0()
                .child(Icon::new(icon).xsmall().text_color(accent_fg))
                .child(
                    trunc(milestone_name(n.metric, n.value))
                        .text_xs()
                        .font_semibold(),
                ),
            row_mid(0.5).flex_shrink_0().children(eta).child(mono_xs(
                format!("{} / {}", n.now, n.value),
                th.muted_foreground,
                cx,
            )),
        ))
        .child(progress_bar(
            progress,
            0.34,
            0.03,
            accent,
            th.background.opacity(0.6),
        ))
        .into_any_element()
}

fn pct_str(share: f32) -> String {
    format!("{:.0}%", share * 100.)
}

fn kind_label(kind: &str) -> SharedString {
    t(match kind {
        "comeback" => "library.stats.discoveries.kind.comeback",
        "marathon" => "library.stats.discoveries.kind.marathon",
        "streak" => "library.stats.discoveries.kind.streak",
        "new_favourite" => "library.stats.discoveries.kind.new_favourite",
        "busiest_day" => "library.stats.discoveries.kind.busiest_day",
        "night_owl" => "library.stats.discoveries.kind.night_owl",
        "early_bird" => "library.stats.discoveries.kind.early_bird",
        "weekends" => "library.stats.discoveries.kind.weekends",
        "devotion" => "library.stats.discoveries.kind.devotion",
        "variety" => "library.stats.discoveries.kind.variety",
        _ => "library.stats.discoveries.kind.beaten",
    })
}

fn milestone_name(metric: Metric, value: u64) -> SharedString {
    let key = match metric {
        Metric::Hours => "library.stats.discoveries.milestone.hours",
        Metric::Games => "library.stats.discoveries.milestone.games",
        Metric::Beaten if value == 1 => "library.stats.discoveries.milestone.beaten_one",
        Metric::Beaten => "library.stats.discoveries.milestone.beaten_other",
        Metric::Days => "library.stats.discoveries.milestone.days",
    };
    t_args(key, &[("value", &value.to_string())])
}

pub(super) fn finding_sentence(f: &Finding, library: &LibrarySnapshot) -> SharedString {
    match f {
        Finding::Comeback {
            game, days_away, ..
        } => t_args(
            "library.stats.discoveries.comeback",
            &[
                ("title", &game_title(game, library)),
                ("days", &days_away.to_string()),
            ],
        ),
        Finding::Marathon { game, seconds, day } => t_args(
            "library.stats.discoveries.marathon",
            &[
                ("title", &game_title(game, library)),
                ("time", &text::duration(*seconds)),
                ("date", &text::short_date(*day)),
            ],
        ),
        Finding::Streak { days } => t_args(
            "library.stats.discoveries.streak",
            &[("days", &days.to_string())],
        ),
        Finding::NewFavourite { game, seconds } => t_args(
            "library.stats.discoveries.new_favourite",
            &[
                ("title", &game_title(game, library)),
                ("time", &text::duration(*seconds)),
            ],
        ),
        Finding::BusiestDay { day, seconds } => t_args(
            "library.stats.discoveries.busiest_day",
            &[
                ("date", &text::long_date(*day)),
                ("time", &text::duration(*seconds)),
            ],
        ),
        Finding::NightOwl { share } => t_args(
            "library.stats.discoveries.night_owl",
            &[("share", &pct_str(*share))],
        ),
        Finding::EarlyBird { share } => t_args(
            "library.stats.discoveries.early_bird",
            &[("share", &pct_str(*share))],
        ),
        Finding::Weekends { share } => t_args(
            "library.stats.discoveries.weekends",
            &[("share", &pct_str(*share))],
        ),
        Finding::Devotion { game, share } => t_args(
            "library.stats.discoveries.devotion",
            &[
                ("title", &game_title(game, library)),
                ("share", &pct_str(*share)),
            ],
        ),
        Finding::Variety { games } => t_args(
            "library.stats.discoveries.variety",
            &[("count", &games.to_string())],
        ),
        Finding::Beaten { count } => t_args(
            "library.stats.discoveries.beaten",
            &[("count", &count.to_string())],
        ),
    }
}
