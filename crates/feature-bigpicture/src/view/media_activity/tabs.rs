//! Achievements and Journal & Backlog tab renderers for Big Picture's Media & Activity hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_ui::components::art_img;
use irori_ui::i18n::t;

use super::MediaActivityState;
use super::data::{
    JournalBacklogFilter, collect_backlog_games, collect_journal_notes, journal_backlog_counts,
    summarize_achievements,
};
use crate::nav_sound::Cue;
use crate::text::{playtime, store_name};
use crate::theme::CoverShape;
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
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
        let rarest_val = totals
            .rarest
            .as_ref()
            .map(|(_, u)| SharedString::from(format!("{} ({:.1}%)", u.name, u.rarity)))
            .unwrap_or_else(|| SharedString::from("-"));

        let kpis = h_flex()
            .w_full()
            .gap_3()
            .child(Self::kpi_card(
                t("bigpicture.activity.ach.unlocked"),
                format!("{} / {}", totals.unlocked, totals.total).into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.ach.completion"),
                format!("{pct}%").into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.ach.perfect"),
                totals.perfect.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.ach.rarest"),
                rarest_val,
                c,
            ));

        if recent.is_empty() {
            return v_flex()
                .flex_1()
                .min_h_0()
                .gap_4()
                .child(kpis)
                .child(Self::empty_pane(
                    IconName::Trophy,
                    t("bigpicture.activity.empty_achievements"),
                    c,
                ))
                .into_any_element();
        }

        let rows = recent.into_iter().enumerate().map(|(ix, row)| {
            let focused = st.ix == ix;
            let icon = (!row.unlock.icon.is_empty())
                .then(|| art_img(&row.unlock.icon, 96, true, cx))
                .flatten();
            let has_icon = icon.is_some();
            let game_id = row.game_id.clone();

            h_flex()
                .id(SharedString::from(format!("bp-act-ach-{ix}")))
                .role(Role::MenuItem)
                .w_full()
                .px_3p5()
                .py_2p5()
                .gap_3()
                .items_center()
                .rounded(rems(0.8))
                .border_2()
                .border_color(if focused {
                    c.primary
                } else {
                    c.foreground.opacity(0.07)
                })
                .bg(if focused {
                    c.primary.opacity(0.16)
                } else {
                    c.foreground.opacity(0.03)
                })
                .cursor_pointer()
                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                .child(
                    div()
                        .size(rems(2.9))
                        .flex_shrink_0()
                        .rounded(rems(0.45))
                        .overflow_hidden()
                        .bg(c.foreground.opacity(0.08))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(icon, |d, img| {
                            d.child(img.size_full().object_fit(ObjectFit::Cover))
                        })
                        .when(!has_icon, |d| {
                            d.child(Icon::new(IconName::Trophy).text_color(c.primary))
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(c.foreground)
                                .truncate()
                                .child(row.unlock.name),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .truncate()
                                .child(format!("{} · {}", row.game_title, row.date_label)),
                        ),
                )
                .when(row.unlock.rarity > 0.0, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .py_0p5()
                            .rounded(rems(0.45))
                            .bg(c.primary.opacity(0.18))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(format!("{:.1}%", row.unlock.rarity)),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(id) = game_id.clone() {
                        this.jump_from_media_activity_to_game(id, cx);
                    }
                    this.focus.focus(window, cx);
                }))
                .into_any_element()
        });

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(kpis)
            .child(
                v_flex()
                    .id("bp-activity-ach-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&st.scroll)
                    .gap_2()
                    .children(rows),
            )
            .into_any_element()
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
        let kpis = h_flex()
            .w_full()
            .gap_3()
            .child(Self::kpi_card(
                t("bigpicture.activity.journal.notes"),
                counts.notes.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.journal.playing"),
                counts.playing.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.journal.beaten"),
                counts.beaten.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.journal.backlog"),
                counts.backlog.to_string().into(),
                c,
            ));

        let list_el = match st.journal_filter {
            JournalBacklogFilter::Notes => {
                let notes = collect_journal_notes(user, games);
                if notes.is_empty() {
                    Self::empty_pane(
                        IconName::NotebookPen,
                        t("bigpicture.activity.empty_notes"),
                        c,
                    )
                } else {
                    let rows = notes.into_iter().enumerate().map(|(ix, note)| {
                        let focused = st.ix == ix;
                        let click_note = note.clone();
                        let preview = note.text.replace('\n', " ");
                        h_flex()
                            .id(SharedString::from(format!("bp-act-note-{ix}")))
                            .role(Role::MenuItem)
                            .w_full()
                            .px_3p5()
                            .py_3()
                            .gap_3()
                            .items_center()
                            .rounded(rems(0.8))
                            .border_2()
                            .border_color(if focused {
                                c.primary
                            } else {
                                c.foreground.opacity(0.07)
                            })
                            .bg(if focused {
                                c.primary.opacity(0.16)
                            } else {
                                c.foreground.opacity(0.03)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.08)))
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
                                                div()
                                                    .text_base()
                                                    .font_semibold()
                                                    .text_color(c.foreground)
                                                    .truncate()
                                                    .child(note.game_title),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(c.muted_foreground)
                                                    .child(note.day.to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(c.muted_foreground)
                                            .truncate()
                                            .child(preview),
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
                                this.focus.focus(window, cx);
                                cx.notify();
                            }))
                            .into_any_element()
                    });
                    v_flex()
                        .id("bp-activity-notes-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&st.scroll)
                        .gap_2()
                        .children(rows)
                        .into_any_element()
                }
            }
            other => {
                let items = collect_backlog_games(user, games, other);
                if items.is_empty() {
                    Self::empty_pane(
                        IconName::Gamepad2,
                        t("bigpicture.activity.empty_backlog"),
                        c,
                    )
                } else {
                    let rows = items.into_iter().enumerate().map(|(ix, row)| {
                        let focused = st.ix == ix;
                        let cover = CoverShape::Portrait
                            .art(&row.game)
                            .and_then(|url| art_img(url, 120, false, cx));
                        let has_cover = cover.is_some();
                        let game_id = row.game.id();
                        h_flex()
                            .id(SharedString::from(format!("bp-act-bg-{}", game_id.key())))
                            .role(Role::MenuItem)
                            .w_full()
                            .px_3p5()
                            .py_2p5()
                            .gap_3()
                            .items_center()
                            .rounded(rems(0.8))
                            .border_2()
                            .border_color(if focused {
                                c.primary
                            } else {
                                c.foreground.opacity(0.07)
                            })
                            .bg(if focused {
                                c.primary.opacity(0.16)
                            } else {
                                c.foreground.opacity(0.03)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.08)))
                            .child(
                                div()
                                    .w(rems(2.2))
                                    .h(rems(3.0))
                                    .flex_shrink_0()
                                    .rounded(rems(0.35))
                                    .overflow_hidden()
                                    .bg(c.foreground.opacity(0.08))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when_some(cover, |d, img| {
                                        d.child(img.size_full().object_fit(ObjectFit::Cover))
                                    })
                                    .when(!has_cover, |d| {
                                        d.child(
                                            Icon::new(IconName::Gamepad2)
                                                .small()
                                                .text_color(c.muted_foreground),
                                        )
                                    }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_semibold()
                                            .text_color(c.foreground)
                                            .truncate()
                                            .child(row.game.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c.muted_foreground)
                                            .child(store_name(row.game.runner())),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(rems(0.45))
                                            .bg(c.primary.opacity(0.18))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(c.foreground)
                                            .child(irori_ui::play_status::label(row.status)),
                                    )
                                    .when(row.minutes > 0, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(c.muted_foreground)
                                                .child(playtime(row.minutes)),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.jump_from_media_activity_to_game(game_id.clone(), cx);
                                this.focus.focus(window, cx);
                            }))
                            .into_any_element()
                    });
                    v_flex()
                        .id("bp-activity-backlog-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&st.scroll)
                        .gap_2()
                        .children(rows)
                        .into_any_element()
                }
            }
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(kpis)
            .child(list_el)
            .into_any_element()
    }
}
