//! Frosted-glass widescreen renderer for Big Picture's 10-foot Media & Activity hub.

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_ui::components::{StoreLogo, art_img, art_img_path};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::rise_in;

use super::MediaActivityState;
use super::data::{
    ActivityScope, MediaActivityTab, compute_activity_summary, filter_captures,
    games_for_activity_scope,
};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::nav_sound::Cue;
use crate::osk::OskState;
use crate::text::{playtime, store_name};
use crate::theme::CoverShape;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(crate) fn render_media_activity(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = &self.media_activity else {
            return div().into_any_element();
        };
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);

        let (snapshot, games, user, categories) = {
            let lib = models(cx).library.read(cx);
            (
                lib.snapshot.clone(),
                lib.snapshot.games.clone(),
                lib.user.clone(),
                lib.categories.clone(),
            )
        };
        let activity_games =
            games_for_activity_scope(&st.activity_scope, &snapshot, &user, &categories);

        let captures = filter_captures(&st.screenshots, &games, st.media_filter, &st.media_query);

        let filter_chip = match st.tab {
            MediaActivityTab::Activity => Some((IconName::CalendarDays, st.period.label())),
            MediaActivityTab::Media => Some((IconName::SlidersHorizontal, st.media_filter.label())),
            MediaActivityTab::JournalBacklog => {
                Some((IconName::NotebookPen, st.journal_filter.label()))
            }
            MediaActivityTab::Achievements => None,
        };

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(Icon::new(IconName::ChartColumn).text_color(c.primary))
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .text_color(c.foreground)
                            .child(t("bigpicture.drawer.media_activity")),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when_some(filter_chip, |d, (icon, label)| {
                        d.child(
                            h_flex()
                                .id("bp-activity-filter-btn")
                                .role(Role::Button)
                                .h(rems(2.15))
                                .px_3()
                                .gap_1p5()
                                .items_center()
                                .rounded(rems(0.6))
                                .bg(c.foreground.opacity(0.07))
                                .border_1()
                                .border_color(c.foreground.opacity(0.11))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(glyph(GamepadInput::Alt, kind, c, cx))
                                .child(Icon::new(icon).xsmall())
                                .child(label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.media_activity_cycle_filter(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .when(st.tab == MediaActivityTab::Activity, |d| {
                        let custom_scope = st.activity_scope != ActivityScope::Installed;
                        d.child(
                            h_flex()
                                .id("bp-activity-scope-btn")
                                .role(Role::Button)
                                .h(rems(2.15))
                                .px_3()
                                .gap_1p5()
                                .items_center()
                                .rounded(rems(0.6))
                                .bg(if custom_scope {
                                    c.primary.opacity(0.22)
                                } else {
                                    c.foreground.opacity(0.07)
                                })
                                .border_1()
                                .border_color(if custom_scope {
                                    c.primary.opacity(0.65)
                                } else {
                                    c.foreground.opacity(0.11)
                                })
                                .cursor_pointer()
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(glyph(GamepadInput::Search, kind, c, cx))
                                .child(Icon::new(IconName::Layers).xsmall())
                                .child(st.activity_scope.label())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.media_activity_cycle_scope(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .when(st.tab == MediaActivityTab::Media, |d| {
                        d.child(
                            h_flex()
                                .id("bp-activity-search-btn")
                                .role(Role::Button)
                                .h(rems(2.15))
                                .px_3()
                                .gap_1p5()
                                .items_center()
                                .rounded(rems(0.6))
                                .bg(if st.media_query.is_empty() {
                                    c.foreground.opacity(0.07)
                                } else {
                                    c.primary.opacity(0.22)
                                })
                                .border_1()
                                .border_color(if st.media_query.is_empty() {
                                    c.foreground.opacity(0.11)
                                } else {
                                    c.primary.opacity(0.65)
                                })
                                .cursor_pointer()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(glyph(GamepadInput::Search, kind, c, cx))
                                .child(Icon::new(IconName::Search).xsmall())
                                .child(if st.media_query.is_empty() {
                                    t("bigpicture.mods.filter_games")
                                } else {
                                    SharedString::from(format!("\"{}\"", st.media_query))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(st) = &mut this.media_activity {
                                        st.osk = Some(OskState::default());
                                    }
                                    this.emit_cue(Cue::KeyboardOpen, cx);
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(st.loading, |d| d.child(Spinner::new())),
            );

        let tab_rail = h_flex()
            .id("bp-activity-tabs")
            .role(Role::TabList)
            .w_full()
            .p_1()
            .gap_1()
            .items_center()
            .rounded(rems(0.75))
            .bg(c.foreground.opacity(if is_dark { 0.055 } else { 0.045 }))
            .border_1()
            .border_color(c.foreground.opacity(0.08))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
            )
            .children(MediaActivityTab::ALL.into_iter().map(|tab| {
                let active = st.tab == tab;
                h_flex()
                    .id(SharedString::from(format!("bp-activity-tab-{tab:?}")))
                    .role(Role::Tab)
                    .aria_selected(active)
                    .flex_1()
                    .w_0()
                    .h(rems(2.2))
                    .px_2p5()
                    .gap_2()
                    .justify_center()
                    .items_center()
                    .rounded(rems(0.55))
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .map(|d| {
                        if active {
                            d.bg(c.primary.opacity(if is_dark { 0.24 } else { 0.18 }))
                                .border_color(c.primary.opacity(0.68))
                                .font_semibold()
                                .text_color(c.foreground)
                        } else {
                            d.border_color(gpui_kit::transparent_black())
                                .text_color(c.muted_foreground)
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
                    .child(Icon::new(tab.icon()).small())
                    .child(div().min_w_0().truncate().child(tab.label()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(st) = &mut this.media_activity {
                            st.tab = tab;
                            st.ix = 0;
                            st.scroll.scroll_to_item(0);
                        }
                        this.emit_cue(Cue::Tab, cx);
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
            }))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::NextPage, kind, c, cx)),
            );

        let body = match st.tab {
            MediaActivityTab::Activity => {
                self.render_activity_tab(st, &activity_games, &user, c, cx)
            }
            MediaActivityTab::Media => self.render_media_tab(st, &captures, c, m, cx),
            MediaActivityTab::Achievements => {
                self.render_media_activity_achievements_tab(st, &games, c, cx)
            }
            MediaActivityTab::JournalBacklog => {
                self.render_journal_backlog_tab(st, &games, &user, c, cx)
            }
        };

        let lightbox_el = st
            .lightbox
            .map(|cur| self.render_media_lightbox(&captures, cur, c, m, cx));
        let note_el = st
            .note_reader
            .as_ref()
            .map(|note| self.render_note_reader(note, c, m, cx));
        let osk_el = st
            .osk
            .is_some()
            .then(|| self.render_osk(c, m, cx))
            .flatten();

        let dialog_w = if m.compact {
            (m.width - 2.0 * m.gutter).max(24.0)
        } else {
            78.0_f32.min((m.width - 2.0 * m.gutter).max(40.0))
        };
        let dialog_h = (m.height - 4.8).max(24.0);

        let dialog = v_flex()
            .id("bp-media-activity")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.drawer.media_activity"))
            .relative()
            .w(rems(dialog_w))
            .h(rems(dialog_h))
            .p_5()
            .gap_3p5()
            .rounded(rems(1.25))
            .overflow_hidden()
            .bg(c.popover.opacity(if is_dark { 0.93 } else { 0.96 }))
            .border_1()
            .border_color(c.foreground.opacity(if is_dark { 0.11 } else { 0.14 }))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(tab_rail)
            .child(body);

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(rise_in("bp-media-activity-in", dialog, 12.0))
            .when_some(lightbox_el, |d, el| d.child(el))
            .when_some(note_el, |d, el| d.child(el))
            .when_some(osk_el, |d, osk| d.child(osk))
            .into_any_element()
    }

    pub(super) fn kpi_card(label: SharedString, value: SharedString, c: Colors) -> AnyElement {
        v_flex()
            .flex_1()
            .w_0()
            .px_4()
            .py_3()
            .gap_1()
            .rounded(rems(0.8))
            .bg(c.foreground.opacity(0.045))
            .border_1()
            .border_color(c.foreground.opacity(0.08))
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .text_xl()
                    .font_bold()
                    .text_color(c.foreground)
                    .truncate()
                    .child(value),
            )
            .into_any_element()
    }

    fn render_activity_tab(
        &self,
        st: &MediaActivityState,
        games: &[std::sync::Arc<irori_core::GameInfo>],
        user: &irori_services::UserData,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = compute_activity_summary(
            &st.sessions,
            games,
            user,
            st.period,
            Local::now().date_naive(),
        );
        let max_mins = summary
            .top_games
            .first()
            .map(|r| r.minutes.max(1))
            .unwrap_or(1);

        let kpis = h_flex()
            .w_full()
            .gap_3()
            .child(Self::kpi_card(
                t("bigpicture.activity.kpi.playtime"),
                playtime(summary.total_minutes),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.kpi.sessions"),
                summary.sessions.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.kpi.days"),
                summary.days_played.to_string().into(),
                c,
            ))
            .child(Self::kpi_card(
                t("bigpicture.activity.kpi.streak"),
                t_args(
                    "bigpicture.activity.days_count",
                    &[("count", summary.streak_days.to_string().as_str())],
                ),
                c,
            ));

        if summary.top_games.is_empty() {
            return v_flex()
                .flex_1()
                .min_h_0()
                .gap_4()
                .child(kpis)
                .child(Self::empty_pane(
                    IconName::ChartColumn,
                    t("bigpicture.activity.empty_activity"),
                    c,
                ))
                .into_any_element();
        }

        let rows = summary.top_games.into_iter().enumerate().map(|(ix, row)| {
            let focused = st.ix == ix;
            let ratio = (row.minutes as f32 / max_mins as f32).clamp(0.04, 1.0);
            let cover = CoverShape::Portrait
                .art(&row.game)
                .and_then(|url| art_img(url, 120, false, cx));
            let has_cover = cover.is_some();
            let game_id = row.game.id();

            h_flex()
                .id(SharedString::from(format!("bp-act-game-{}", game_id.key())))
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
                        .w(rems(2.3))
                        .h(rems(3.15))
                        .flex_shrink_0()
                        .rounded(rems(0.38))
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
                        .gap_1()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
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
                                        .flex_shrink_0()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(c.foreground)
                                        .child(playtime(row.minutes)),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(rems(0.3))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(c.foreground.opacity(0.10))
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(c.primary)
                                        .w(gpui_kit::relative(ratio)),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .when_some(StoreLogo::of_runner(row.game.runner()), |h, logo| {
                                    h.child(logo.icon().xsmall().text_color(c.muted_foreground))
                                })
                                .child(store_name(row.game.runner()))
                                .when(row.sessions > 0, |h| {
                                    h.child(format!(
                                        "· {}",
                                        t_args(
                                            "bigpicture.activity.sessions_count",
                                            &[("count", row.sessions.to_string().as_str())],
                                        )
                                    ))
                                }),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_from_media_activity_to_game(game_id.clone(), cx);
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
                    .id("bp-activity-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&st.scroll)
                    .gap_2()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_media_tab(
        &self,
        st: &MediaActivityState,
        captures: &[super::data::CaptureRow],
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if captures.is_empty() {
            return Self::empty_pane(IconName::Camera, t("bigpicture.activity.empty_media"), c);
        }
        let cols = if m.compact { 1 } else { 3 };
        let mut row_els = Vec::new();
        for (row_idx, chunk) in captures.chunks(cols).enumerate() {
            let mut row = h_flex().w_full().gap_3().items_stretch();
            for (offset, cap) in chunk.iter().enumerate() {
                let item_ix = row_idx * cols + offset;
                let focused = st.ix == item_ix;
                let art = (!cap.shot.video)
                    .then(|| art_img_path(&cap.shot.path, 360, false, cx))
                    .flatten();
                let has_art = art.is_some();
                let is_video = cap.shot.video;
                let path = cap.shot.path.clone();

                row =
                    row.child(
                        v_flex()
                            .id(SharedString::from(format!("bp-media-cap-{item_ix}")))
                            .role(Role::MenuItem)
                            .flex_1()
                            .w_0()
                            .rounded(rems(0.8))
                            .overflow_hidden()
                            .border_2()
                            .border_color(if focused {
                                c.primary
                            } else {
                                c.foreground.opacity(0.08)
                            })
                            .bg(if focused {
                                c.primary.opacity(0.16)
                            } else {
                                c.foreground.opacity(0.035)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.08)))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(rems(8.2))
                                    .bg(c.foreground.opacity(0.06))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .when_some(art, |d, img| {
                                        d.child(img.size_full().object_fit(ObjectFit::Cover))
                                    })
                                    .when(!has_art, |d| {
                                        d.child(
                                            Icon::new(if is_video {
                                                IconName::Clapperboard
                                            } else {
                                                IconName::Camera
                                            })
                                            .large()
                                            .text_color(if is_video {
                                                c.primary
                                            } else {
                                                c.muted_foreground
                                            }),
                                        )
                                    })
                                    .when(is_video, |d| {
                                        d.child(
                                            h_flex()
                                                .absolute()
                                                .top_2()
                                                .right_2()
                                                .px_2()
                                                .py_0p5()
                                                .gap_1()
                                                .items_center()
                                                .rounded(rems(0.4))
                                                .bg(c.primary)
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(c.primary_foreground)
                                                .child(Icon::new(IconName::Play).xsmall())
                                                .child(t("bigpicture.activity.clip_badge")),
                                        )
                                    }),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(c.foreground)
                                            .truncate()
                                            .child(cap.game_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c.muted_foreground)
                                            .truncate()
                                            .child(cap.date_label.clone()),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if is_video {
                                    cx.open_url(&format!("file://{}", path.display()));
                                } else if let Some(st) = &mut this.media_activity {
                                    st.ix = item_ix;
                                    st.lightbox = Some(item_ix);
                                }
                                this.emit_cue(Cue::Confirm, cx);
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    );
            }
            for _ in chunk.len()..cols {
                row = row.child(div().flex_1().w_0());
            }
            row_els.push(row.into_any_element());
        }

        v_flex()
            .id("bp-activity-media-grid")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&st.scroll)
            .gap_3()
            .children(row_els)
            .into_any_element()
    }

    pub(super) fn empty_pane(icon: IconName, msg: SharedString, c: Colors) -> AnyElement {
        v_flex()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .gap_2p5()
            .text_base()
            .text_color(c.muted_foreground)
            .child(Icon::new(icon).large())
            .child(msg)
            .into_any_element()
    }
}
