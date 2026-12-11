//! The backlog tab's symmetrical 2×2 Bento cards (see [`super::backlog::Extras`]):
//!
//! 1. **Up next** (`queue`): Plan to play games with HLTB hours, projected
//!    finish date at the user's weekly pace, and quick Play for installed games.
//! 2. **On the shelf** (`shelf`): Playing / on-hold games idle for 30+ days,
//!    with playtime, amber idle-days pill, and quick Play for installed games.
//! 3. **The pile** (`pile`): 12-month grouped vertical bar chart (Added,
//!    Started, Beaten) with yearly totals and per-month tooltips.
//! 4. **Your time vs HLTB** (`against_hltb`): dual horizontal comparison bars
//!    per beaten game with signed percentage delta.

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
    relative, rems,
};
use irori_core::GameId;
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::components::{GameCover, SectionTitle};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline_color, surface_inset};
use irori_ui::{models, play_status};

use super::backlog::{Extras, SHELF_DAYS};
use super::{StatsView, text};

/// Maximum rows shown inside each Bento list card.
const ROWS: usize = 6;
/// Height of the 12-month pile bar plot, in rem.
const PILE_REM: f32 = 8.5;

fn hours(h: f32) -> String {
    if h >= 10. {
        format!("{h:.0}")
    } else {
        format!("{h:.1}")
    }
}

impl StatsView {
    /// Symmetrical 2×2 Bento rows for the Backlog extra cards that have data.
    pub(super) fn render_backlog_extras(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(e) = self.backlog_extras.clone() else {
            return Vec::new();
        };
        let (library, user) = {
            let l = models(cx).library.read(cx);
            (l.snapshot.clone(), l.user.clone())
        };
        let year = self.year();

        let mut cards: Vec<AnyElement> = Vec::new();
        if !e.queue.is_empty() {
            cards.push(self.render_queue(&e, &library, cx));
        }
        if !e.shelf.is_empty() {
            cards.push(self.render_shelf(&e, &library, &user, cx));
        }
        if e.pile.iter().any(|m| m.added + m.started + m.beaten > 0) {
            cards.push(render_pile(&e, year, cx));
        }
        if !e.against_hltb.is_empty() {
            cards.push(self.render_against_hltb(&e, &library, cx));
        }

        let mut rows = Vec::new();
        let mut iter = cards.into_iter();
        while let Some(first) = iter.next() {
            let mut row = h_flex()
                .w_full()
                .flex_wrap()
                .items_stretch()
                .gap_4()
                .child(first);
            if let Some(second) = iter.next() {
                row = row.child(second);
            }
            rows.push(row.into_any_element());
        }
        rows
    }

    /// Bento Card 1: `Up next` (`extras.queue`).
    fn render_queue(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hover, secondary, mono) = {
            let t = cx.theme();
            (
                t.muted_foreground,
                t.list_hover,
                t.secondary,
                t.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let pace_meta = (e.weekly_hours > 0.05).then(|| {
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(muted)
                .child(t_args(
                    "library.stats.backlog.queue.pace_short",
                    &[("hours", &hours(e.weekly_hours))],
                ))
        });

        let rows: Vec<AnyElement> = e
            .queue
            .iter()
            .take(ROWS)
            .filter_map(|q| {
                let game = library.get(&q.id).cloned()?;
                let open = q.id.clone();
                let hours_label: Option<SharedString> = q.hours.map(|h| {
                    let formatted = t_args("library.playtime.hours", &[("hours", &hours(h))]);
                    if q.guessed {
                        format!("~{formatted}").into()
                    } else {
                        formatted
                    }
                });
                let done_pill = q.done.map(|day| {
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(secondary)
                        .border_1()
                        .border_color(border)
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(muted)
                        .child(format!("~{} {}", text::month_short(day), day.year()))
                });
                let play_btn = game
                    .is_installed
                    .then(|| quick_play_button("stats-queue", &q.id, cx));

                Some(
                    surface_inset(cx)
                        .id(ElementId::Name(
                            format!("stats-queue-{}", q.id.key()).into(),
                        ))
                        .keyboard_focusable(cx)
                        .flex()
                        .flex_row()
                        .w_full()
                        .items_center()
                        .gap_2p5()
                        .px_2p5()
                        .py_1p5()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_game_sheet(open.clone(), window, cx)
                        }))
                        .child(
                            GameCover::new(game.clone())
                                .width(rems(1.85))
                                .radius(px(4.)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .child(game.title.clone()),
                                )
                                .when_some(hours_label, |col, h| {
                                    col.child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(muted)
                                            .child(h),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .children(done_pill)
                                .children(play_btn),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        panel(cx)
            .flex_1()
            .min_w(rems(22.))
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(SectionTitle::new(t("library.stats.backlog.queue.title")))
                    .children(pace_meta),
            )
            .child(v_flex().gap_1p5().children(rows))
            .into_any_element()
    }

    /// Bento Card 2: `On the shelf` (`extras.shelf`).
    fn render_shelf(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        user: &UserData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hover, secondary, warning, mono) = {
            let t = cx.theme();
            (
                t.muted_foreground,
                t.list_hover,
                t.secondary,
                t.warning,
                t.mono_font_family.clone(),
            )
        };
        let warning_fg = legible(warning, &[secondary], TEXT_CONTRAST, cx);
        let border = hairline_color(cx);

        let rows: Vec<AnyElement> = e
            .shelf
            .iter()
            .take(ROWS)
            .filter_map(|s| {
                let game = library.get(&s.id).cloned()?;
                let open = s.id.clone();
                let status_color = play_status::color(s.status, cx);
                let played = user
                    .playtime
                    .get(&s.id.key())
                    .map(|r| r.total_minutes)
                    .filter(|m| *m > 0)
                    .map(text::hours);

                let idle_pill = match s.idle_days {
                    Some(days) => div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(warning.opacity(0.15))
                        .border_1()
                        .border_color(warning.opacity(0.32))
                        .font_family(mono.clone())
                        .text_xs()
                        .font_semibold()
                        .text_color(warning_fg)
                        .child(t_args(
                            "library.stats.backlog.shelf.days_short",
                            &[("days", &days.to_string())],
                        )),
                    None => div()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(secondary)
                        .border_1()
                        .border_color(border)
                        .text_xs()
                        .text_color(muted)
                        .child(t("library.stats.backlog.shelf.never")),
                };

                let play_btn = game
                    .is_installed
                    .then(|| quick_play_button("stats-shelf", &s.id, cx));

                Some(
                    surface_inset(cx)
                        .id(ElementId::Name(
                            format!("stats-shelf-{}", s.id.key()).into(),
                        ))
                        .keyboard_focusable(cx)
                        .flex()
                        .flex_row()
                        .w_full()
                        .items_center()
                        .gap_2p5()
                        .px_2p5()
                        .py_1p5()
                        .cursor_pointer()
                        .hover(move |st| st.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_game_sheet(open.clone(), window, cx)
                        }))
                        .child(
                            GameCover::new(game.clone())
                                .width(rems(1.85))
                                .radius(px(4.)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .child(game.title.clone()),
                                )
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(div().size_1p5().rounded_full().bg(status_color))
                                        .child(play_status::label(s.status))
                                        .when_some(played, |row, h| {
                                            row.child("·")
                                                .child(div().font_family(mono.clone()).child(h))
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .child(idle_pill)
                                .children(play_btn),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        panel(cx)
            .flex_1()
            .min_w(rems(22.))
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(SectionTitle::new(t("library.stats.backlog.shelf.title")))
                    .child(
                        div()
                            .font_family(mono)
                            .text_xs()
                            .text_color(muted)
                            .child(t_args(
                                "library.stats.backlog.shelf.threshold",
                                &[("days", &SHELF_DAYS.to_string())],
                            )),
                    ),
            )
            .child(v_flex().gap_1p5().children(rows))
            .into_any_element()
    }

    /// Bento Card 4: `Your time vs HLTB` (`extras.against_hltb`).
    fn render_against_hltb(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, hover, primary, success, warning, secondary, track_bg, mono) = {
            let t = cx.theme();
            (
                t.muted_foreground,
                t.list_hover,
                t.primary,
                t.success,
                t.warning,
                t.secondary,
                t.muted.opacity(0.35),
                t.mono_font_family.clone(),
            )
        };
        let hltb_color = muted.opacity(0.45);
        let warning_fg = legible(warning, &[secondary], TEXT_CONTRAST, cx);
        let success_fg = legible(success, &[secondary], TEXT_CONTRAST, cx);

        let shown: Vec<_> = e.against_hltb.iter().take(ROWS).collect();
        let max_hours = shown
            .iter()
            .map(|a| a.hours.max(a.hltb as f32))
            .fold(1.0_f32, f32::max);

        let legend_item = |color: Hsla, label: SharedString| {
            h_flex()
                .gap_1()
                .items_center()
                .child(div().size_2().rounded_full().bg(color))
                .child(label)
        };

        let bar_track = |fill: Hsla, frac: f32| {
            div()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .bg(track_bg)
                .overflow_hidden()
                .child(div().h_full().rounded_full().bg(fill).w(relative(frac)))
        };

        let rows: Vec<AnyElement> = shown
            .into_iter()
            .filter_map(|a| {
                let game = library.get(&a.id).cloned()?;
                let open = a.id.clone();
                let pct = ((a.hours - a.hltb as f32) / a.hltb as f32 * 100.).round() as i32;
                let (delta_text, delta_color) = match pct.signum() {
                    1 => (format!("+{pct}%"), warning_fg),
                    -1 => (format!("−{}%", pct.unsigned_abs()), success_fg),
                    _ => ("0%".to_string(), muted),
                };
                let you_w = (a.hours / max_hours).clamp(0.03, 1.0);
                let hltb_w = (a.hltb as f32 / max_hours).clamp(0.03, 1.0);
                let compare = t_args(
                    "library.stats.backlog.hltb.compare",
                    &[("hours", &hours(a.hours)), ("hltb", &a.hltb.to_string())],
                );

                Some(
                    surface_inset(cx)
                        .id(ElementId::Name(format!("stats-hltb-{}", a.id.key()).into()))
                        .keyboard_focusable(cx)
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap_1p5()
                        .px_2p5()
                        .py_2()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_game_sheet(open.clone(), window, cx)
                        }))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            GameCover::new(game.clone())
                                                .width(rems(1.35))
                                                .radius(px(3.)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_sm()
                                                .font_medium()
                                                .child(game.title.clone()),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap_2()
                                        .font_family(mono.clone())
                                        .text_xs()
                                        .child(div().text_color(muted).child(compare))
                                        .child(
                                            div()
                                                .font_semibold()
                                                .text_color(delta_color)
                                                .child(delta_text),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap(px(3.))
                                .child(bar_track(primary, you_w))
                                .child(bar_track(hltb_color, hltb_w)),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        panel(cx)
            .flex_1()
            .min_w(rems(22.))
            .h_full()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(SectionTitle::new(t("library.stats.backlog.hltb.title")))
                    .child(
                        h_flex()
                            .gap_3()
                            .text_xs()
                            .text_color(muted)
                            .child(legend_item(primary, t("library.stats.backlog.hltb.you")))
                            .child(legend_item(hltb_color, "HLTB".into())),
                    ),
            )
            .child(v_flex().gap_1p5().children(rows))
            .into_any_element()
    }
}

/// Bento Card 3: `The pile`: 12-month grouped vertical bar chart (`Jan..Dec`)
/// with yearly totals and per-month tooltips.
fn render_pile(e: &Extras, year: i32, cx: &mut Context<StatsView>) -> AnyElement {
    let (muted, fg, added_color, started_color, beaten_color, hover, radius, mono) = {
        let t = cx.theme();
        (
            t.muted_foreground,
            t.foreground,
            t.muted_foreground.opacity(0.6),
            t.primary,
            t.success,
            t.list_hover,
            t.radius,
            t.mono_font_family.clone(),
        )
    };
    let border = hairline_color(cx);

    let total_added: usize = e.pile.iter().map(|m| m.added).sum();
    let total_started: usize = e.pile.iter().map(|m| m.started).sum();
    let total_beaten: usize = e.pile.iter().map(|m| m.beaten).sum();

    let most = e
        .pile
        .iter()
        .map(|m| m.added.max(m.started).max(m.beaten))
        .max()
        .unwrap_or(1)
        .max(1) as f32;

    let bar = |n: usize, color: Hsla| {
        div()
            .flex_1()
            .rounded_t(px(2.))
            .bg(color)
            .h(relative(if n > 0 {
                (n as f32 / most).max(0.06)
            } else {
                0.
            }))
    };

    let legend = |color: Hsla, label: SharedString, total: usize| {
        h_flex()
            .gap_1()
            .items_center()
            .child(div().size_2().rounded_full().bg(color))
            .child(label)
            .child(
                div()
                    .font_family(mono.clone())
                    .font_semibold()
                    .text_color(fg)
                    .child(total.to_string()),
            )
    };

    let added_word = t("library.stats.backlog.pile.added");
    let started_word = t("library.stats.backlog.pile.started");
    let beaten_word = t("library.stats.backlog.pile.beaten");

    let columns: Vec<AnyElement> = (1..=12u32)
        .filter_map(|m_num| {
            let date = NaiveDate::from_ymd_opt(year, m_num, 1)?;
            let slot = e.pile.get((m_num - 1) as usize);
            let (a, s, b) = slot.map_or((0, 0, 0), |m| (m.added, m.started, m.beaten));
            let future = slot.is_none();
            let tip: SharedString = format!(
                "{} · {} {a} · {} {s} · {} {b}",
                text::month(date),
                added_word,
                started_word,
                beaten_word
            )
            .into();

            Some(
                v_flex()
                    .id(ElementId::Name(format!("stats-pile-m-{m_num}").into()))
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .px_0p5()
                    .py_1()
                    .rounded(radius)
                    .when(future, |d| d.opacity(0.4))
                    .hover(move |st| st.bg(hover))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(
                        h_flex()
                            .w_full()
                            .h(rems(PILE_REM))
                            .items_end()
                            .gap(px(2.))
                            .pb(px(1.))
                            .border_b_1()
                            .border_color(border)
                            .child(bar(a, added_color))
                            .child(bar(s, started_color))
                            .child(bar(b, beaten_color)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .text_center()
                            .truncate()
                            .child(text::month_short(date)),
                    )
                    .into_any_element(),
            )
        })
        .collect();

    panel(cx)
        .flex_1()
        .min_w(rems(22.))
        .h_full()
        .gap_3()
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(SectionTitle::new(t("library.stats.backlog.pile.title")))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .text_xs()
                        .text_color(muted)
                        .child(legend(added_color, added_word, total_added))
                        .child(legend(started_color, started_word, total_started))
                        .child(legend(beaten_color, beaten_word, total_beaten)),
                ),
        )
        .child(
            h_flex()
                .flex_1()
                .w_full()
                .items_end()
                .gap_1()
                .children(columns),
        )
        .into_any_element()
}

/// Compact hearth-tinted Play capsule button that launches an installed game
/// directly without triggering the row's game-sheet click handler.
fn quick_play_button(id_prefix: &str, game_id: &GameId, cx: &App) -> AnyElement {
    let (primary, secondary) = {
        let t = cx.theme();
        (t.primary, t.secondary)
    };
    let play_id = game_id.clone();
    Button::new(ElementId::Name(
        format!("{id_prefix}-play-{}", game_id.key()).into(),
    ))
    .ghost()
    .xsmall()
    .rounded_full()
    .icon(Icon::new(IconName::Play))
    .label(t("library.command.play"))
    .bg(primary.opacity(0.15))
    .text_color(legible(primary, &[secondary], TEXT_CONTRAST, cx))
    .border_1()
    .border_color(primary.opacity(0.35))
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        irori_ui::hooks::play_game(play_id.clone(), window, cx);
    })
    .into_any_element()
}
