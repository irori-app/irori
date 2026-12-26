//! Frosted-glass widescreen renderer for Big Picture's 10-foot Media & Activity hub.

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, rems,
};
use irori_ui::components::{StoreLogo, art_img, art_img_path};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::rise_in;

use super::MediaActivityState;
use super::data::{
    ActivityScope, CaptureRow, MediaActivityTab, compute_activity_summary, filter_captures,
    games_for_activity_scope,
};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::osk::OskState;
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_card_shell, bp_empty_state, bp_h_box, bp_subtext, bp_tag, bp_tint, bp_trunc,
    bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{
    TabRailItem, bp_modal_surface, bp_progress_bar, bp_toolbar_chip, render_tab_rail,
};
use irori_ui_bigpicture::text::{playtime, store_name};
use irori_ui_bigpicture::theme::CoverShape;

impl BpStoreView {
    pub(crate) fn render_media_activity(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = &self.media_activity else {
            return div().into_any_element();
        };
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
                        d.child(bp_toolbar_chip(
                            "bp-activity-filter-btn",
                            icon,
                            label,
                            false,
                            Some(glyph(GamepadInput::Alt, kind, c, cx)),
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.media_activity_cycle_filter(cx);
                                this.refocus(window, cx);
                            })),
                        ))
                    })
                    .when(st.tab == MediaActivityTab::Activity, |d| {
                        d.child(bp_toolbar_chip(
                            "bp-activity-scope-btn",
                            IconName::Layers,
                            st.activity_scope.label(),
                            st.activity_scope != ActivityScope::Installed,
                            Some(glyph(GamepadInput::Search, kind, c, cx)),
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.media_activity_cycle_scope(cx);
                                this.refocus(window, cx);
                            })),
                        ))
                    })
                    .when(st.tab == MediaActivityTab::Media, |d| {
                        let label = if st.media_query.is_empty() {
                            t("bigpicture.mods.filter_games")
                        } else {
                            SharedString::from(format!("\"{}\"", st.media_query))
                        };
                        d.child(bp_toolbar_chip(
                            "bp-activity-search-btn",
                            IconName::Search,
                            label,
                            !st.media_query.is_empty(),
                            Some(glyph(GamepadInput::Search, kind, c, cx)),
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                if let Some(st) = &mut this.media_activity {
                                    st.osk = Some(OskState::default());
                                }
                                this.emit_cue(Cue::KeyboardOpen, cx);
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                        ))
                    })
                    .when(st.loading, |d| d.child(Spinner::new())),
            );

        let tab_items: Vec<TabRailItem> = MediaActivityTab::ALL
            .into_iter()
            .map(|tab| TabRailItem {
                id: SharedString::from(format!("bp-activity-tab-{tab:?}")),
                label: tab.label(),
                icon: Some(tab.icon().into()),
                badge: None,
                active: st.tab == tab,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    if let Some(st) = &mut this.media_activity {
                        st.tab = tab;
                        st.ix = 0;
                        st.scroll.scroll_to_item(0);
                    }
                    this.emit_cue(Cue::Tab, cx);
                    this.refocus(window, cx);
                    cx.notify();
                })),
            })
            .collect();
        let tab_rail = render_tab_rail(
            "bp-activity-tabs",
            tab_items,
            2.2,
            bp_tint(c.foreground, c, 0.055, 0.045),
            kind,
            c,
            cx,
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
        let dialog = bp_v_box(
            1.25,
            bp_modal_surface(c, 0.93, 0.96, cx),
            bp_tint(c.foreground, c, 0.11, 0.14),
        )
        .id("bp-media-activity")
        .role(Role::Dialog)
        .aria_label(t("bigpicture.drawer.media_activity"))
        .relative()
        .w(rems(dialog_w))
        .h(rems((m.height - 4.8).max(24.0)))
        .p_5()
        .gap_3p5()
        .overflow_hidden()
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

    pub(super) fn kpi_tab(
        items: [(SharedString, SharedString); 4],
        content: AnyElement,
        c: Colors,
    ) -> AnyElement {
        let kpis = h_flex()
            .w_full()
            .gap_3()
            .children(items.into_iter().map(|(label, value)| {
                bp_v_box(0.8, c.foreground.opacity(0.045), c.foreground.opacity(0.08))
                    .flex_1()
                    .w_0()
                    .px_4()
                    .py_3()
                    .gap_1()
                    .child(bp_subtext(label, c.muted_foreground))
                    .child(bp_trunc(value, c.foreground).text_xl().font_bold())
            }));
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(kpis)
            .child(content)
            .into_any_element()
    }

    pub(super) fn activity_row(
        id: SharedString,
        focused: bool,
        tall: bool,
        c: Colors,
    ) -> Stateful<Div> {
        let (bg, border) = if focused {
            (c.primary.opacity(0.16), c.primary)
        } else {
            (c.foreground.opacity(0.03), c.foreground.opacity(0.07))
        };
        bp_h_box(0.8, bg, border)
            .id(id)
            .role(Role::MenuItem)
            .px_3p5()
            .map(|d| if tall { d.py_3() } else { d.py_2p5() })
            .gap_3()
            .border_2()
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
    }

    pub(super) fn row_two_line(title: SharedString, sub: SharedString, c: Colors) -> Div {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(bp_trunc(title, c.foreground).text_base().font_semibold())
            .child(bp_subtext(sub, c.muted_foreground))
    }

    pub(super) fn portrait_art_box(
        game: &irori_core::GameInfo,
        (w, h, r): (f32, f32, f32),
        c: Colors,
        cx: &mut gpui_kit::App,
    ) -> Div {
        let cover = CoverShape::Portrait
            .art(game)
            .and_then(|url| art_img(url, 120, false, cx));
        bp_art_box(
            cover,
            IconName::Gamepad2,
            c.muted_foreground,
            c.foreground.opacity(0.08),
            rems(r),
        )
        .w(rems(w))
        .h(rems(h))
    }

    pub(super) fn list_or_empty(
        id: &'static str,
        scroll: &ScrollHandle,
        rows: Vec<AnyElement>,
        (icon, empty_key): (IconName, &'static str),
        c: Colors,
    ) -> AnyElement {
        if rows.is_empty() {
            bp_empty_state(icon, t(empty_key), c)
        } else {
            v_flex()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .gap_2()
                .children(rows)
                .into_any_element()
        }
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
        let max_mins = summary.top_games.first().map_or(1, |r| r.minutes.max(1));
        let kpis = [
            (
                t("bigpicture.activity.kpi.playtime"),
                playtime(summary.total_minutes),
            ),
            (
                t("bigpicture.activity.kpi.sessions"),
                summary.sessions.to_string().into(),
            ),
            (
                t("bigpicture.activity.kpi.days"),
                summary.days_played.to_string().into(),
            ),
            (
                t("bigpicture.activity.kpi.streak"),
                t_args(
                    "bigpicture.activity.days_count",
                    &[("count", summary.streak_days.to_string().as_str())],
                ),
            ),
        ];

        let rows: Vec<AnyElement> = summary
            .top_games
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                let ratio = (row.minutes as f32 / max_mins as f32).clamp(0.04, 1.0);
                let game_id = row.game.id();
                Self::activity_row(
                    format!("bp-act-game-{}", game_id.key()).into(),
                    st.ix == ix,
                    false,
                    c,
                )
                .child(Self::portrait_art_box(&row.game, (2.3, 3.15, 0.38), c, cx))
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
                                    bp_trunc(row.game.title.clone().into(), c.foreground)
                                        .text_base()
                                        .font_semibold(),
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
                        .child(bp_progress_bar(ratio, 0.3, c.primary, c))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(c.muted_foreground)
                                .when_some(
                                    StoreLogo::of_runner(row.game.runner_ref()),
                                    |h, logo| {
                                        h.child(logo.icon().xsmall().text_color(c.muted_foreground))
                                    },
                                )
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
                    this.refocus(window, cx);
                }))
                .into_any_element()
            })
            .collect();
        let content = Self::list_or_empty(
            "bp-activity-list",
            &st.scroll,
            rows,
            (IconName::ChartColumn, "bigpicture.activity.empty_activity"),
            c,
        );

        Self::kpi_tab(kpis, content, c)
    }

    fn render_media_tab(
        &self,
        st: &MediaActivityState,
        captures: &[CaptureRow],
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if captures.is_empty() {
            return bp_empty_state(IconName::Camera, t("bigpicture.activity.empty_media"), c);
        }
        let cols = if m.compact { 1 } else { 3 };
        let row_els: Vec<AnyElement> = captures
            .chunks(cols)
            .enumerate()
            .map(|(row_idx, chunk)| {
                let mut row = h_flex().w_full().gap_3().items_stretch();
                for (offset, cap) in chunk.iter().enumerate() {
                    let item_ix = row_idx * cols + offset;
                    let is_video = cap.shot.video;
                    let art = (!is_video)
                        .then(|| art_img_path(&cap.shot.path, 360, false, cx))
                        .flatten();
                    let has_art = art.is_some();
                    let path = cap.shot.path.clone();
                    let thumb = div()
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
                                bp_tag(
                                    t("bigpicture.activity.clip_badge"),
                                    c.primary,
                                    c.primary_foreground,
                                )
                                .absolute()
                                .top_2()
                                .right_2(),
                            )
                        });
                    let card = bp_card_shell(
                        format!("bp-media-cap-{item_ix}").into(),
                        st.ix == item_ix,
                        c,
                    )
                    .overflow_hidden()
                    .child(thumb)
                    .child(
                        v_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .gap_0p5()
                            .child(
                                bp_trunc(cap.game_title.clone(), c.foreground)
                                    .text_sm()
                                    .font_semibold(),
                            )
                            .child(bp_subtext(cap.date_label.clone(), c.muted_foreground)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_video {
                            cx.open_url(&format!("file://{}", path.display()));
                        } else if let Some(st) = &mut this.media_activity {
                            st.ix = item_ix;
                            st.lightbox = Some(item_ix);
                        }
                        this.emit_cue(Cue::Confirm, cx);
                        this.refocus(window, cx);
                        cx.notify();
                    }));
                    row = row.child(card);
                }
                for _ in chunk.len()..cols {
                    row = row.child(div().flex_1().w_0());
                }
                row.into_any_element()
            })
            .collect();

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
}
