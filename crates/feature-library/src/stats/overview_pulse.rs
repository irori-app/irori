//! Bento Row 1 Right of Activity -> Overview: concise pulse chips from real
//! `Discoveries` findings plus `NextMilestone` progress tracks with ETAs.

use chrono::Datelike as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
    relative, rems,
};
use irori_core::GameId;
use irori_services::LibrarySnapshot;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::surface_inset;

use super::discoveries::{Finding, Metric, NextMilestone};
use super::hero::chip;
use super::overview::Overview;
use super::{StatsView, Tab, text};

#[derive(Clone)]
enum Target {
    Game(GameId),
    Backlog,
    Memories,
}

impl StatsView {
    /// Bento Row 1 Right: Pulse chips (top findings) + Next milestone tracks.
    pub(super) fn render_pulse_card(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, primary, info, mono) = (
            theme.muted_foreground,
            theme.primary,
            theme.info,
            theme.mono_font_family.clone(),
        );
        let mut pills: Vec<AnyElement> = self
            .discoveries
            .as_ref()
            .map(|d| {
                d.findings
                    .iter()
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
            let label = text::count(
                "library.stats.overview.captures_one",
                "library.stats.overview.captures_other",
                album.shots.len() as u64,
            );
            pills.push(self.render_target_pill(
                "stats-pulse-memories",
                IconName::Camera,
                label,
                info,
                None,
                Some(Target::Memories),
                cx,
            ));
        }
        let pulse_strip: AnyElement = if pills.is_empty() {
            h_flex()
                .child(chip(
                    Some((IconName::Activity, muted)),
                    t("library.stats.discoveries.quiet"),
                    muted,
                ))
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_2()
                .children(pills)
                .into_any_element()
        };
        let milestones: AnyElement = match &self.discoveries {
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
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .children(
                        next.into_iter()
                            .take(3)
                            .map(|n| render_next_milestone(n, cx)),
                    )
                    .into_any_element()
            }
            Some(d) if !d.reached.is_empty() => v_flex()
                .w_full()
                .gap_2()
                .children(d.reached.iter().take(3).map(|m| {
                    let when = m
                        .day
                        .map(text::long_date)
                        .unwrap_or_else(|| t("library.stats.discoveries.before_history"));
                    surface_inset(cx)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Trophy).xsmall().text_color(primary))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .truncate()
                                        .child(milestone_name(m.metric, m.value)),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(muted)
                                .child(when),
                        )
                }))
                .into_any_element(),
            _ => div().into_any_element(),
        };
        panel(cx)
            .flex_grow(5.)
            .flex_basis(relative(0.))
            .min_w(rems(22.))
            .gap_4()
            .child(SectionTitle::new(t("library.stats.overview.pulse")))
            .child(pulse_strip)
            .child(milestones)
            .into_any_element()
    }

    fn render_finding_pill(
        &self,
        ix: usize,
        f: &Finding,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let kind = kind_label(f.kind());
        let (icon, color, label, target) = match f {
            Finding::Comeback {
                game, days_away, ..
            } => (
                IconName::Undo2,
                theme.chart_3,
                format!("{kind} · {days_away}d").into(),
                Some(Target::Game(game.clone())),
            ),
            Finding::Marathon { game, seconds, .. } => (
                IconName::Timer,
                theme.primary,
                format!("{kind} · {}", text::duration(*seconds)).into(),
                Some(Target::Game(game.clone())),
            ),
            Finding::Streak { days } => (
                IconName::Flame,
                theme.primary,
                format!(
                    "{kind} · {}",
                    text::count(
                        "library.year.records.streak_days_one",
                        "library.year.records.streak_days_other",
                        *days
                    )
                )
                .into(),
                None,
            ),
            Finding::NewFavourite { game, seconds } => (
                IconName::Sparkles,
                theme.info,
                format!("{kind} · {}", text::duration(*seconds)).into(),
                Some(Target::Game(game.clone())),
            ),
            Finding::BusiestDay { day, seconds } => (
                IconName::CalendarDays,
                theme.chart_2,
                format!("{} · {}", text::short_date(*day), text::duration(*seconds)).into(),
                None,
            ),
            Finding::NightOwl { share } => (
                IconName::MoonStar,
                theme.chart_4,
                format!("{kind} · {}", pct_str(*share)).into(),
                None,
            ),
            Finding::EarlyBird { share } => (
                IconName::Sun,
                theme.warning,
                format!("{kind} · {}", pct_str(*share)).into(),
                None,
            ),
            Finding::Weekends { share } => (
                IconName::CalendarDays,
                theme.chart_2,
                format!("{kind} · {}", pct_str(*share)).into(),
                None,
            ),
            Finding::Devotion { game, share } => (
                IconName::Heart,
                theme.chart_5,
                format!("{kind} · {}", pct_str(*share)).into(),
                Some(Target::Game(game.clone())),
            ),
            Finding::Variety { games } => (
                IconName::Layers,
                theme.chart_3,
                format!("{kind} · {games}").into(),
                None,
            ),
            Finding::Beaten { count } => (
                IconName::Flag,
                theme.success,
                format!("{kind} · {count}").into(),
                Some(Target::Backlog),
            ),
        };
        let tip = finding_sentence(f, library);
        self.render_target_pill(
            format!("stats-pulse-{ix}"),
            icon,
            label,
            color,
            Some(tip),
            target,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_target_pill(
        &self,
        id: impl Into<SharedString>,
        icon: IconName,
        label: SharedString,
        color: Hsla,
        tooltip: Option<SharedString>,
        target: Option<Target>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fg = legible(color, &[cx.theme().secondary], TEXT_CONTRAST, cx);
        let hover_bg = color.opacity(0.22);
        h_flex()
            .id(ElementId::Name(id.into()))
            .gap_1p5()
            .items_center()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(color.opacity(0.14))
            .border_1()
            .border_color(color.opacity(0.34))
            .text_xs()
            .font_semibold()
            .text_color(fg)
            .when(target.is_some(), |d| {
                d.keyboard_focusable(cx)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
            })
            .when_some(tooltip, |d, tip| {
                d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            })
            .when_some(target, |d, target| {
                d.on_click(cx.listener(move |this, _, window, cx| match &target {
                    Target::Game(id) => this.open_game_sheet(id.clone(), window, cx),
                    Target::Backlog => this.set_tab(Tab::Backlog, cx),
                    Target::Memories => this.set_tab(Tab::Memories, cx),
                }))
            })
            .child(Icon::new(icon).xsmall().text_color(fg))
            .child(label)
            .into_any_element()
    }
}

pub(super) fn progress_bar(fraction: f32, height_px: f32, fill: Hsla, cx: &App) -> AnyElement {
    div()
        .w_full()
        .h(px(height_px))
        .rounded_full()
        .bg(cx.theme().background.opacity(0.6))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.).max(0.03)))
                .rounded_full()
                .bg(fill),
        )
        .into_any_element()
}

fn render_next_milestone(n: &NextMilestone, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let (icon, accent) = match n.metric {
        Metric::Hours => (IconName::Clock, theme.primary),
        Metric::Games => (IconName::Gamepad2, theme.chart_2),
        Metric::Beaten => (IconName::Flag, theme.success),
        Metric::Days => (IconName::CalendarDays, theme.chart_3),
    };
    let accent_fg = legible(accent, &[theme.secondary, theme.muted], TEXT_CONTRAST, cx);
    let progress = (n.now as f32 / n.value.max(1) as f32).clamp(0., 1.);
    let eta = n.estimate.map(|day| {
        div()
            .flex_shrink_0()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(accent.opacity(0.14))
            .border_1()
            .border_color(accent.opacity(0.32))
            .font_family(mono.clone())
            .text_xs()
            .font_medium()
            .text_color(accent_fg)
            .child(format!("~{} {}", text::month_short(day), day.year()))
    });
    surface_inset(cx)
        .flex()
        .flex_col()
        .w_full()
        .p_3()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(icon).xsmall().text_color(accent_fg))
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .truncate()
                                .child(milestone_name(n.metric, n.value)),
                        ),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .children(eta)
                        .child(
                            div()
                                .font_family(mono)
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{} / {}", n.now, n.value)),
                        ),
                ),
        )
        .child(progress_bar(progress, 6., accent, cx))
        .into_any_element()
}

pub(super) fn game_title(id: &GameId, library: &LibrarySnapshot) -> String {
    library
        .get(id)
        .map_or_else(|| id.app_name.to_string(), |g| g.title.clone())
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
    let val = value.to_string();
    let key = match metric {
        Metric::Hours => "library.stats.discoveries.milestone.hours",
        Metric::Games => "library.stats.discoveries.milestone.games",
        Metric::Beaten if value == 1 => "library.stats.discoveries.milestone.beaten_one",
        Metric::Beaten => "library.stats.discoveries.milestone.beaten_other",
        Metric::Days => "library.stats.discoveries.milestone.days",
    };
    t_args(key, &[("value", &val)])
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
