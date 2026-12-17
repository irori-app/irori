//! Backlog tab's 2×2 Bento cards: Up next, On the shelf, The pile, and Time vs HLTB.

use std::sync::Arc;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
    relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services::{LibrarySnapshot, UserData};
use irori_ui::UiColors;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::play_status;

use super::backlog::{Extras, SHELF_DAYS};
use super::hero::{
    bento_card, between, cover_thumb, dot, inset_row, label_stack, legend_dot, mono_xs, muted_xs,
    pair_rows, progress_bar, row_mid, sheet_inset, text_tip, tinted_action_btn, trunc,
};
use super::{StatsView, text};

const ROWS: usize = 6;
const PILE_REM: f32 = 8.5;

fn hours(h: f32) -> String {
    if h >= 10. {
        format!("{h:.0}")
    } else {
        format!("{h:.1}")
    }
}

impl StatsView {
    pub(super) fn render_backlog_extras(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(e) = self.backlog_extras.clone() else {
            return Vec::new();
        };
        let (library, user) = Self::library_data(cx);
        let year = self.year();
        let mut cards = Vec::new();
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
        pair_rows(cards, 1., true)
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect()
    }

    fn backlog_game_row(
        &self,
        id_prefix: &'static str,
        game: Arc<GameInfo>,
        subtitle: Option<AnyElement>,
        badge: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = cx.theme().list_hover;
        let game_id = game.id();
        let play_btn = game
            .is_installed
            .then(|| quick_play_button(id_prefix, &game_id, cx));
        inset_row(
            ElementId::Name(format!("{id_prefix}-{}", game_id.key()).into()),
            game_id,
            Some(hover),
            cx,
        )
        .w_full()
        .gap_2p5()
        .px_2p5()
        .py_1p5()
        .child(cover_thumb(&game, 1.85, 4.))
        .child(label_stack(
            trunc(game.title.clone()).text_sm().font_medium(),
            subtitle,
        ))
        .child(
            row_mid(0.375)
                .flex_shrink_0()
                .children(badge)
                .children(play_btn),
        )
        .into_any_element()
    }

    fn render_queue(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let pace_meta = (e.weekly_hours > 0.05).then(|| {
            mono_xs(
                t_args(
                    "library.stats.backlog.queue.pace_short",
                    &[("hours", &hours(e.weekly_hours))],
                ),
                c.muted,
                cx,
            )
            .into_any_element()
        });
        let rows: Vec<_> = e
            .queue
            .iter()
            .take(ROWS)
            .filter_map(|q| {
                let game = library.get(&q.id).cloned()?;
                let subtitle = q.hours.map(|h| {
                    let fmt = t_args("library.playtime.hours", &[("hours", &hours(h))]);
                    let label: SharedString = if q.guessed {
                        format!("~{fmt}").into()
                    } else {
                        fmt
                    };
                    mono_xs(label, c.muted, cx).into_any_element()
                });
                let done_pill = q.done.map(|day| {
                    Pill::neutral(format!("~{}", text::month_year(day)).into())
                        .mono()
                        .into_any_element()
                });
                Some(self.backlog_game_row("stats-queue", game, subtitle, done_pill, cx))
            })
            .collect();
        bento_card(
            t("library.stats.backlog.queue.title"),
            pace_meta,
            v_flex().gap_1p5().children(rows).into_any_element(),
            cx,
        )
    }

    fn render_shelf(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        user: &UserData,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let rows: Vec<_> = e
            .shelf
            .iter()
            .take(ROWS)
            .filter_map(|s| {
                let game = library.get(&s.id).cloned()?;
                let played = user
                    .playtime
                    .get(&s.id.key())
                    .map(|r| r.total_minutes)
                    .filter(|m| *m > 0)
                    .map(text::hours);
                let idle_pill = match s.idle_days {
                    Some(days) => Pill::tonal(
                        t_args(
                            "library.stats.backlog.shelf.days_short",
                            &[("days", &days.to_string())],
                        ),
                        PillTone::Warning,
                    )
                    .mono()
                    .into_any_element(),
                    None => {
                        Pill::neutral(t("library.stats.backlog.shelf.never")).into_any_element()
                    }
                };
                let subtitle = row_mid(0.375)
                    .text_xs()
                    .text_color(c.muted)
                    .child(dot(0.375, play_status::color(s.status, cx)))
                    .child(play_status::label(s.status))
                    .when_some(played, |row, h| {
                        row.child("·").child(mono_xs(h, c.muted, cx))
                    })
                    .into_any_element();
                Some(self.backlog_game_row(
                    "stats-shelf",
                    game,
                    Some(subtitle),
                    Some(idle_pill),
                    cx,
                ))
            })
            .collect();
        let threshold = mono_xs(
            t_args(
                "library.stats.backlog.shelf.threshold",
                &[("days", &SHELF_DAYS.to_string())],
            ),
            c.muted,
            cx,
        )
        .into_any_element();
        bento_card(
            t("library.stats.backlog.shelf.title"),
            Some(threshold),
            v_flex().gap_1p5().children(rows).into_any_element(),
            cx,
        )
    }

    fn render_against_hltb(
        &self,
        e: &Extras,
        library: &LibrarySnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (hover, track_bg, hltb_color) = (
            cx.theme().list_hover,
            c.muted_bg.opacity(0.35),
            c.muted.opacity(0.45),
        );
        let shown: Vec<_> = e.against_hltb.iter().take(ROWS).collect();
        let max_hours = shown
            .iter()
            .map(|a| a.hours.max(a.hltb as f32))
            .fold(1.0_f32, f32::max);
        let rows: Vec<_> = shown
            .into_iter()
            .filter_map(|a| {
                let game = library.get(&a.id).cloned()?;
                let pct = ((a.hours - a.hltb as f32) / a.hltb as f32 * 100.).round() as i32;
                let (delta_text, delta_color) = match pct.signum() {
                    1 => (format!("+{pct}%"), c.warn_fg),
                    -1 => (format!("−{}%", pct.unsigned_abs()), c.success_fg),
                    _ => ("0%".to_string(), c.muted),
                };
                let compare = t_args(
                    "library.stats.backlog.hltb.compare",
                    &[("hours", &hours(a.hours)), ("hltb", &a.hltb.to_string())],
                );
                Some(
                    sheet_inset(
                        ElementId::Name(format!("stats-hltb-{}", a.id.key()).into()),
                        a.id.clone(),
                        Some(hover),
                        cx,
                    )
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap_1p5()
                    .px_2p5()
                    .py_2()
                    .child(between(
                        row_mid(0.5)
                            .flex_1()
                            .min_w_0()
                            .child(cover_thumb(&game, 1.35, 3.))
                            .child(trunc(game.title.clone()).flex_1().text_sm().font_medium()),
                        row_mid(0.5)
                            .flex_shrink_0()
                            .child(mono_xs(compare, c.muted, cx))
                            .child(mono_xs(delta_text, delta_color, cx).font_semibold()),
                    ))
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(3.))
                            .child(progress_bar(
                                a.hours / max_hours,
                                0.375,
                                0.03,
                                c.primary,
                                track_bg,
                            ))
                            .child(progress_bar(
                                a.hltb as f32 / max_hours,
                                0.375,
                                0.03,
                                hltb_color,
                                track_bg,
                            )),
                    )
                    .into_any_element(),
                )
            })
            .collect();
        let legend = h_flex()
            .gap_3()
            .text_xs()
            .text_color(c.muted)
            .child(legend_dot(c.primary, t("library.stats.backlog.hltb.you")))
            .child(legend_dot(hltb_color, "HLTB".into()))
            .into_any_element();
        bento_card(
            t("library.stats.backlog.hltb.title"),
            Some(legend),
            v_flex().gap_1p5().children(rows).into_any_element(),
            cx,
        )
    }
}

fn render_pile(e: &Extras, year: i32, cx: &mut Context<StatsView>) -> AnyElement {
    let c = UiColors::of(cx);
    let (hover, radius) = (cx.theme().list_hover, cx.theme().radius);
    let added_color = c.muted.opacity(0.6);
    let (total_added, total_started, total_beaten) =
        e.pile.iter().fold((0, 0, 0), |(a, s, b), m| {
            (a + m.added, s + m.started, b + m.beaten)
        });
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
    let (added_word, started_word, beaten_word) = (
        t("library.stats.backlog.pile.added"),
        t("library.stats.backlog.pile.started"),
        t("library.stats.backlog.pile.beaten"),
    );
    let columns: Vec<_> = (1..=12u32)
        .filter_map(|m_num| {
            let date = NaiveDate::from_ymd_opt(year, m_num, 1)?;
            let slot = e.pile.get((m_num - 1) as usize);
            let (a, s, b) = slot.map_or((0, 0, 0), |m| (m.added, m.started, m.beaten));
            let tip: SharedString = format!(
                "{} · {added_word} {a} · {started_word} {s} · {beaten_word} {b}",
                text::month(date)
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
                    .when(slot.is_none(), |d| d.opacity(0.4))
                    .hover(move |st| st.bg(hover))
                    .tooltip(text_tip(tip))
                    .child(
                        h_flex()
                            .w_full()
                            .h(rems(PILE_REM))
                            .items_end()
                            .gap(px(2.))
                            .pb(px(1.))
                            .border_b_1()
                            .border_color(c.hairline)
                            .child(bar(a, added_color))
                            .child(bar(s, c.primary))
                            .child(bar(b, c.success)),
                    )
                    .child(muted_xs(text::month_short(date), cx).text_center()),
            )
        })
        .collect();
    let legend: Vec<_> = [
        (added_color, added_word, total_added),
        (c.primary, started_word, total_started),
        (c.success, beaten_word, total_beaten),
    ]
    .into_iter()
    .map(|(color, label, total)| {
        legend_dot(color, label).child(mono_xs(total.to_string(), c.fg, cx).font_semibold())
    })
    .collect();
    bento_card(
        t("library.stats.backlog.pile.title"),
        Some(
            h_flex()
                .flex_wrap()
                .gap_3()
                .text_xs()
                .text_color(c.muted)
                .children(legend)
                .into_any_element(),
        ),
        h_flex()
            .flex_1()
            .w_full()
            .items_end()
            .gap_1()
            .children(columns)
            .into_any_element(),
        cx,
    )
}

fn quick_play_button(id_prefix: &str, game_id: &GameId, cx: &App) -> AnyElement {
    let play_id = game_id.clone();
    tinted_action_btn(
        ElementId::Name(format!("{id_prefix}-play-{}", game_id.key()).into()),
        IconName::Play,
        t("library.command.play"),
        None,
        true,
        Box::new(move |_, window, cx| {
            cx.stop_propagation();
            irori_ui::hooks::play_game(play_id.clone(), window, cx);
        }),
        cx,
    )
}
