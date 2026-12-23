//! Achievements and Journal & Backlog tab renderers for Big Picture's Media & Activity hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, rems,
};
use irori_ui::components::art_img;
use irori_ui::i18n::t;

use super::MediaActivityState;
use super::data::{
    JournalBacklogFilter, collect_backlog_games, collect_journal_notes, journal_backlog_counts,
    summarize_achievements,
};
use crate::BpStoreView;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{bp_art_box, bp_muted_xs, bp_subtext, bp_tag, bp_trunc};
use irori_ui_bigpicture::text::{playtime, store_name};

impl BpStoreView {
    pub(super) fn render_media_activity_achievements_tab(
        &self,
        st: &MediaActivityState,
        games: &[std::sync::Arc<irori_core::GameInfo>],
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (totals, recent) = summarize_achievements(&st.achievements, games);
        let pct = if totals.total > 0 {
            ((totals.unlocked as f32 / totals.total as f32) * 100.0).round() as u32
        } else {
            0
        };
        let rarest_val = totals.rarest.as_ref().map_or_else(
            || SharedString::from("-"),
            |(_, u)| format!("{} ({:.1}%)", u.name, u.rarity).into(),
        );
        let kpis = [
            (
                t("bigpicture.activity.ach.unlocked"),
                format!("{} / {}", totals.unlocked, totals.total).into(),
            ),
            (
                t("bigpicture.activity.ach.completion"),
                format!("{pct}%").into(),
            ),
            (
                t("bigpicture.activity.ach.perfect"),
                totals.perfect.to_string().into(),
            ),
            (t("bigpicture.activity.ach.rarest"), rarest_val),
        ];

        let rows: Vec<AnyElement> = recent
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                let icon = (!row.unlock.icon.is_empty())
                    .then(|| art_img(&row.unlock.icon, 96, true, cx))
                    .flatten();
                let game_id = row.game_id.clone();
                Self::activity_row(format!("bp-act-ach-{ix}").into(), st.ix == ix, false, c)
                    .child(
                        bp_art_box(
                            icon,
                            IconName::Trophy,
                            c.primary,
                            c.foreground.opacity(0.08),
                            rems(0.45),
                        )
                        .size(rems(2.9)),
                    )
                    .child(Self::row_two_line(
                        row.unlock.name.into(),
                        format!("{} · {}", row.game_title, row.date_label).into(),
                        c,
                    ))
                    .when(row.unlock.rarity > 0.0, |d| {
                        d.child(bp_tag(
                            format!("{:.1}%", row.unlock.rarity).into(),
                            c.primary.opacity(0.18),
                            c.foreground,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(id) = game_id.clone() {
                            this.jump_from_media_activity_to_game(id, cx);
                        }
                        this.refocus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let content = Self::list_or_empty(
            "bp-activity-ach-list",
            &st.scroll,
            rows,
            (IconName::Trophy, "bigpicture.activity.empty_achievements"),
            c,
        );

        Self::kpi_tab(kpis, content, c)
    }

    pub(super) fn render_journal_backlog_tab(
        &self,
        st: &MediaActivityState,
        games: &[std::sync::Arc<irori_core::GameInfo>],
        user: &irori_services::UserData,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let counts = journal_backlog_counts(user, games);
        let kpis = [
            ("bigpicture.activity.journal.notes", counts.notes),
            ("bigpicture.activity.journal.playing", counts.playing),
            ("bigpicture.activity.journal.beaten", counts.beaten),
            ("bigpicture.activity.journal.backlog", counts.backlog),
        ]
        .map(|(k, n)| (t(k), n.to_string().into()));

        let list_el = match st.journal_filter {
            JournalBacklogFilter::Notes => {
                let rows: Vec<AnyElement> = collect_journal_notes(user, games)
                    .into_iter()
                    .enumerate()
                    .map(|(ix, note)| {
                        let click_note = note.clone();
                        let preview = note.text.replace('\n', " ");
                        Self::activity_row(format!("bp-act-note-{ix}").into(), st.ix == ix, true, c)
                            .child(Icon::new(IconName::NotebookPen).text_color(c.primary))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                bp_trunc(note.game_title, c.foreground)
                                                    .text_base()
                                                    .font_semibold(),
                                            )
                                            .child(
                                                bp_muted_xs(note.day.to_string().into(), c)
                                                    .flex_shrink_0(),
                                            ),
                                    )
                                    .child(
                                        bp_subtext(preview.into(), c.muted_foreground).text_sm(),
                                    ),
                            )
                            .when(note.screenshot_count > 0, |d| {
                                d.child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .px_2()
                                        .py_0p5()
                                        .gap_1()
                                        .items_center()
                                        .rounded(rems(0.45))
                                        .bg(c.foreground.opacity(0.08))
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .child(Icon::new(IconName::Camera).xsmall())
                                        .child(note.screenshot_count.to_string()),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(st) = &mut this.media_activity {
                                    st.ix = ix;
                                    st.note_reader = Some(click_note.clone());
                                }
                                this.emit_cue(Cue::Confirm, cx);
                                this.refocus(window, cx);
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect();
                Self::list_or_empty(
                    "bp-activity-notes-list",
                    &st.scroll,
                    rows,
                    (IconName::NotebookPen, "bigpicture.activity.empty_notes"),
                    c,
                )
            }
            other => {
                let rows: Vec<AnyElement> = collect_backlog_games(user, games, other)
                    .into_iter()
                    .enumerate()
                    .map(|(ix, row)| {
                        let game_id = row.game.id();
                        Self::activity_row(
                            format!("bp-act-bg-{}", game_id.key()).into(),
                            st.ix == ix,
                            false,
                            c,
                        )
                        .child(Self::portrait_art_box(&row.game, (2.2, 3.0, 0.35), c, cx))
                        .child(Self::row_two_line(
                            row.game.title.clone().into(),
                            store_name(row.game.runner()),
                            c,
                        ))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .items_center()
                                .child(bp_tag(
                                    irori_ui::play_status::label(row.status),
                                    c.primary.opacity(0.18),
                                    c.foreground,
                                ))
                                .when(row.minutes > 0, |d| {
                                    d.child(bp_muted_xs(playtime(row.minutes), c))
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.jump_from_media_activity_to_game(game_id.clone(), cx);
                            this.refocus(window, cx);
                        }))
                        .into_any_element()
                    })
                    .collect();
                Self::list_or_empty(
                    "bp-activity-backlog-list",
                    &st.scroll,
                    rows,
                    (IconName::Gamepad2, "bigpicture.activity.empty_backlog"),
                    c,
                )
            }
        };

        Self::kpi_tab(kpis, list_el, c)
    }
}
