//! The backlog tab: compact atmospheric hero over the latest beaten game with
//! interactive yearly goal ring, a 12-month visual cover timeline (beaten above
//! the axis, abandoned below), the interactive library status bar, and the 2×2
//! Bento cards rendered by [`super::backlog_extras_view`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, relative, rems,
};
use irori_services::{EffectiveStatus, LibrarySnapshot, PlayStatus, UserData};
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline_color, hairline_strong, surface_inset};
use irori_ui::{Route, backend, models, navigate, play_status};

use super::backlog::{Backlog, Verdict};
use super::backlog_timeline::timeline;
use super::hero::{big_number, chip, dotted, eyebrow};
use super::{StatsView, text};

/// A goal suggested when the user sets one for the first time.
const DEFAULT_GOAL: u32 = 12;

impl StatsView {
    pub(super) fn render_backlog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(b) = self.backlog.clone() else {
            return div().into_any_element();
        };
        let (library, user) = {
            let l = models(cx).library.read(cx);
            (l.snapshot.clone(), l.user.clone())
        };
        let art = b
            .beaten
            .iter()
            .rev()
            .find_map(|m| library.get(&m.id))
            .and_then(|g| g.hero_art())
            .map(str::to_owned);
        let headline = self.render_backlog_headline(&b, cx);
        let goal = self.render_goal(&b, cx);
        let hero = self.render_hero(art, headline, Some(goal), window, cx);
        v_flex()
            .gap_5()
            .child(hero)
            .child(self.render_year(&b, &library, &user, cx))
            .child(self.render_library_bar(&b, cx))
            .children(self.render_backlog_extras(cx))
            .into_any_element()
    }

    /// Left side of the Backlog hero strip: eyebrow, beaten count + verdict
    /// pill, and concise dotted facts.
    fn render_backlog_headline(&self, b: &Backlog, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let verdict_chip = b.verdict.map(|v| {
            let (icon, key, color) = verdict_style(v, cx);
            chip(Some((icon, color)), t(key), color)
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

        v_flex()
            .gap_1p5()
            .min_w_0()
            .child(eyebrow(
                t_args(
                    "library.stats.backlog.eyebrow",
                    &[("year", &b.year.to_string())],
                ),
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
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
                    .children(verdict_chip),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_2()
                    .gap_y_1()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .children(dotted(facts, muted)),
            )
            .into_any_element()
    }

    /// Right side of the Backlog hero strip: recessed obsidian glass card with
    /// interactive goal ring, capsule stepper, and subtle clear control.
    fn render_goal(&self, b: &Backlog, cx: &mut Context<Self>) -> AnyElement {
        let t_ref = cx.theme();
        let (muted, success, primary) = (t_ref.muted_foreground, t_ref.success, t_ref.primary);
        let (bg, secondary, radius_lg) = (t_ref.background, t_ref.secondary, t_ref.radius_lg);
        let mono = t_ref.mono_font_family.clone();
        let year = b.year;
        let set_goal = move |goal: Option<u32>, cx: &mut App| {
            let b = backend(cx);
            irori_ui::state::run_infallible(
                cx,
                async move { b.userdata.set_backlog_goal(year, goal) },
            )
            .detach();
        };

        let card = h_flex()
            .flex_shrink_0()
            .gap_3()
            .items_center()
            .px_4()
            .py_3()
            .rounded(radius_lg)
            .bg(bg.opacity(0.76))
            .border_1()
            .border_color(hairline_strong(cx));

        let Some(goal) = b.goal else {
            let cta_fg = legible(primary, &[bg], TEXT_CONTRAST, cx);
            return card
                .child(
                    Button::new("stats-goal-set")
                        .ghost()
                        .small()
                        .rounded_full()
                        .icon(Icon::new(IconName::Target))
                        .label(t_args(
                            "library.stats.goal.set_year",
                            &[("year", &year.to_string())],
                        ))
                        .bg(primary.opacity(0.15))
                        .text_color(cta_fg)
                        .border_1()
                        .border_color(primary.opacity(0.36))
                        .on_click(move |_, _, cx| set_goal(Some(DEFAULT_GOAL), cx)),
                )
                .into_any_element();
        };

        let beaten = b.beaten.len() as u32;
        let pct_raw = beaten as f32 / goal as f32 * 100.;
        let ring = ProgressCircle::new("stats-goal-ring")
            .size(rems(5.2))
            .color(if beaten >= goal { success } else { primary })
            .value(pct_raw.min(100.))
            .accessibility_label(t_args(
                "library.stats.goal.progress",
                &[("beaten", &beaten.to_string()), ("goal", &goal.to_string())],
            ))
            .child(
                v_flex()
                    .items_center()
                    .font_family(mono.clone())
                    .child(
                        h_flex()
                            .items_baseline()
                            .child(div().text_lg().font_extrabold().child(beaten.to_string()))
                            .child(div().text_xs().text_color(muted).child(format!("/{goal}"))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{}%", pct_raw.round() as u32)),
                    ),
            );

        let mut meta_lines: Vec<SharedString> = Vec::new();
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

        let stepper = h_flex()
            .items_center()
            .gap_1()
            .px_1()
            .py_0p5()
            .rounded_full()
            .bg(secondary)
            .border_1()
            .border_color(hairline_color(cx))
            .child(goal_icon_btn(
                "stats-goal-less",
                IconName::Minus,
                "library.stats.goal.less",
                move |cx| set_goal(goal.checked_sub(1).filter(|g| *g > 0), cx),
            ))
            .child(
                div()
                    .min_w(rems(1.9))
                    .text_center()
                    .font_family(mono)
                    .text_sm()
                    .font_bold()
                    .child(goal.to_string()),
            )
            .child(goal_icon_btn(
                "stats-goal-more",
                IconName::Plus,
                "library.stats.goal.more",
                move |cx| set_goal(Some(goal.saturating_add(1)), cx),
            ));

        card.child(ring)
            .child(
                v_flex()
                    .gap_1p5()
                    .max_w(rems(16.))
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t_args(
                                        "library.stats.goal.title",
                                        &[("year", &year.to_string())],
                                    )),
                            )
                            .child(goal_icon_btn(
                                "stats-goal-clear",
                                IconName::X,
                                "library.stats.goal.clear",
                                move |cx| set_goal(None, cx),
                            )),
                    )
                    .child(stepper)
                    .children(
                        meta_lines
                            .into_iter()
                            .map(|line| div().text_xs().text_color(muted).truncate().child(line)),
                    ),
            )
            .into_any_element()
    }

    /// Visual 12-month year timeline: beaten covers above the axis, abandoned
    /// covers below, with glowing Today marker and rich hover tooltips.
    fn render_year(
        &self,
        b: &Backlog,
        library: &LibrarySnapshot,
        user: &UserData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let beaten_pill = status_count_pill(PlayStatus::Beaten, b.beaten.len(), cx);
        let abandoned_pill = status_count_pill(PlayStatus::Abandoned, b.abandoned.len(), cx);
        panel(cx)
            .gap_4()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(SectionTitle::new(t("library.stats.year.title")))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(beaten_pill)
                            .child(abandoned_pill),
                    ),
            )
            .child(timeline(b, library, user, cx))
            .into_any_element()
    }

    /// Interactive library breakdown bar with clickable capsule status pills.
    fn render_library_bar(&self, b: &Backlog, cx: &mut Context<Self>) -> AnyElement {
        let (muted, fg, track, hover, mono) = {
            let t = cx.theme();
            (
                t.muted_foreground,
                t.foreground,
                t.muted.opacity(0.55),
                t.list_hover,
                t.mono_font_family.clone(),
            )
        };
        let total_count = b.library_total();
        let total = total_count.max(1) as f32;

        let segments: Vec<AnyElement> = b
            .library
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(status, n)| {
                let (status, n) = (*status, *n);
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
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(move |_, _, cx| show_in_library(status, cx))
                    .into_any_element()
            })
            .collect();

        let status_pills: Vec<AnyElement> = b
            .library
            .iter()
            .map(|(status, n)| {
                let (status, n) = (*status, *n);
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
                    .child(div().size_2().rounded_full().bg(color))
                    .child(
                        div()
                            .font_medium()
                            .text_color(fg)
                            .child(play_status::label(status)),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .font_semibold()
                            .child(n.to_string()),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_color(muted)
                            .child(format!("{pct}%")),
                    )
                    .into_any_element()
            })
            .collect();

        panel(cx)
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(SectionTitle::new(t("library.stats.library.title")))
                    .child(
                        div()
                            .font_family(mono)
                            .text_xs()
                            .text_color(muted)
                            .child(text::count(
                                "library.stats.library.games_one",
                                "library.stats.library.games_other",
                                total_count as u64,
                            )),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(12.))
                    .gap(px(2.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(track)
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

/// Compact circular icon button inside the goal stepper and header.
fn goal_icon_btn(
    id: &'static str,
    icon: IconName,
    label_key: &'static str,
    on_click: impl Fn(&mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .xsmall()
        .rounded_full()
        .icon(Icon::new(icon))
        .accessibility_label(t(label_key))
        .tooltip(t(label_key))
        .on_click(move |_, _, cx| on_click(cx))
        .into_any_element()
}

/// Compact tinted count pill (`Beaten N`, `Abandoned M`) in the timeline header.
fn status_count_pill(status: PlayStatus, count: usize, cx: &App) -> AnyElement {
    let color = play_status::color(status, cx);
    let fg = legible(color, &[cx.theme().secondary], TEXT_CONTRAST, cx);
    let mono = cx.theme().mono_font_family.clone();
    h_flex()
        .gap_1p5()
        .items_center()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(color.opacity(0.14))
        .border_1()
        .border_color(color.opacity(0.32))
        .text_xs()
        .child(div().size_2().rounded_full().bg(color))
        .child(
            div()
                .font_medium()
                .text_color(fg)
                .child(play_status::label(status)),
        )
        .child(
            div()
                .font_family(mono)
                .font_semibold()
                .text_color(fg)
                .child(count.to_string()),
        )
        .into_any_element()
}

/// Icon, translation key, and semantic color for a yearly goal verdict.
fn verdict_style(verdict: Verdict, cx: &App) -> (IconName, &'static str, Hsla) {
    let theme = cx.theme();
    match verdict {
        Verdict::Ahead => (
            IconName::TrendingUp,
            "library.stats.goal.ahead",
            theme.success,
        ),
        Verdict::OnPace => (
            IconName::CircleCheck,
            "library.stats.goal.on_pace",
            theme.success,
        ),
        Verdict::SlightlyBehind => (
            IconName::TrendingDown,
            "library.stats.goal.slightly_behind",
            theme.warning,
        ),
        Verdict::Behind => (
            IconName::TrendingDown,
            "library.stats.goal.behind",
            theme.danger,
        ),
        Verdict::Reached => (
            IconName::Trophy,
            "library.stats.goal.reached",
            theme.success,
        ),
        Verdict::Missed => (IconName::CircleX, "library.stats.goal.missed", theme.danger),
    }
}

/// Open the library showing only games of `status`.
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
