//! Fullscreen 10-foot Capture Lightbox and Journal Note Reader overlays for
//! Big Picture's Media & Activity hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_ui::components::art_img_path;
use irori_ui::i18n::t;
use irori_ui::motion::fade_in;

use super::data::{CaptureRow, NoteViewEntry};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::nav_sound::Cue;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(super) fn render_media_lightbox(
        &self,
        captures: &[CaptureRow],
        cur: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(cap) = captures.get(cur) else {
            return div().into_any_element();
        };
        let kind = active_kind(cx);
        let len = captures.len();
        let art = (!cap.shot.video)
            .then(|| art_img_path(&cap.shot.path, 1600, false, cx))
            .flatten();
        let has_art = art.is_some();
        let game_id = cap.game_id.clone();
        let clip_path = cap.shot.path.clone();

        let stage = v_flex()
            .id("bp-media-lightbox")
            .role(Role::Dialog)
            .aria_label(cap.game_title.clone())
            .w(rems((m.width - 3.0).max(32.0)))
            .h(rems((m.height - 3.5).max(22.0)))
            .p_5()
            .gap_3()
            .rounded(rems(1.15))
            .bg(c.background.opacity(0.96))
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .truncate()
                                    .child(cap.game_title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(cap.date_label.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(rems(0.5))
                                    .bg(c.foreground.opacity(0.08))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(format!("{} / {len}", cur + 1)),
                            )
                            .when_some(game_id.clone(), |d, id| {
                                d.child(
                                    h_flex()
                                        .id("bp-lightbox-open-game")
                                        .role(Role::Button)
                                        .px_3()
                                        .py_1p5()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(rems(0.55))
                                        .bg(c.primary.opacity(0.22))
                                        .border_1()
                                        .border_color(c.primary.opacity(0.65))
                                        .cursor_pointer()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.foreground)
                                        .child(glyph(GamepadInput::Alt, kind, c, cx))
                                        .child(t("bigpicture.activity.open_game"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.jump_from_media_activity_to_game(id.clone(), cx);
                                            this.focus.focus(window, cx);
                                        })),
                                )
                            })
                            .child(
                                h_flex()
                                    .id("bp-lightbox-close")
                                    .role(Role::Button)
                                    .px_3()
                                    .py_1p5()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(rems(0.55))
                                    .bg(c.foreground.opacity(0.08))
                                    .border_1()
                                    .border_color(c.foreground.opacity(0.12))
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(glyph(GamepadInput::Back, kind, c, cx))
                                    .child(t("bigpicture.hint.back"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(st) = &mut this.media_activity {
                                            st.lightbox = None;
                                        }
                                        this.emit_cue(Cue::Back, cx);
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        h_flex()
                            .id("bp-lightbox-prev")
                            .role(Role::Button)
                            .w(rems(2.8))
                            .h(rems(4.5))
                            .items_center()
                            .justify_center()
                            .rounded(rems(0.75))
                            .bg(c.foreground.opacity(if cur > 0 { 0.08 } else { 0.03 }))
                            .text_color(if cur > 0 {
                                c.foreground
                            } else {
                                c.muted_foreground.opacity(0.4)
                            })
                            .when(cur > 0, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(c.foreground.opacity(0.16)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(st) = &mut this.media_activity {
                                            st.lightbox = Some(cur - 1);
                                            st.ix = cur - 1;
                                        }
                                        this.emit_cue(Cue::Move, cx);
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    }))
                            })
                            .child(Icon::new(IconName::ChevronLeft)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .rounded(rems(0.8))
                            .overflow_hidden()
                            .bg(c.foreground.opacity(0.04))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(art, |d, img| {
                                d.child(img.size_full().object_fit(ObjectFit::Contain))
                            })
                            .when(!has_art && cap.shot.video, |d| {
                                let p = clip_path.clone();
                                d.child(
                                    v_flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            Icon::new(IconName::Clapperboard)
                                                .large()
                                                .text_color(c.primary),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_semibold()
                                                .text_color(c.foreground)
                                                .child(
                                                    cap.shot
                                                        .path
                                                        .file_name()
                                                        .map(|n| n.to_string_lossy().into_owned())
                                                        .unwrap_or_default(),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .id("bp-lightbox-play-clip")
                                                .role(Role::Button)
                                                .px_4()
                                                .py_2()
                                                .gap_2()
                                                .items_center()
                                                .rounded(rems(0.65))
                                                .bg(c.primary)
                                                .text_color(c.primary_foreground)
                                                .font_semibold()
                                                .cursor_pointer()
                                                .child(Icon::new(IconName::Play).small())
                                                .child(t("bigpicture.activity.play_clip"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.open_url(&format!("file://{}", p.display()));
                                                    this.emit_cue(Cue::Confirm, cx);
                                                })),
                                        ),
                                )
                            })
                            .when(!has_art && !cap.shot.video, |d| {
                                d.child(
                                    Icon::new(IconName::Camera)
                                        .large()
                                        .text_color(c.muted_foreground),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .id("bp-lightbox-next")
                            .role(Role::Button)
                            .w(rems(2.8))
                            .h(rems(4.5))
                            .items_center()
                            .justify_center()
                            .rounded(rems(0.75))
                            .bg(c
                                .foreground
                                .opacity(if cur + 1 < len { 0.08 } else { 0.03 }))
                            .text_color(if cur + 1 < len {
                                c.foreground
                            } else {
                                c.muted_foreground.opacity(0.4)
                            })
                            .when(cur + 1 < len, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(c.foreground.opacity(0.16)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(st) = &mut this.media_activity {
                                            st.lightbox = Some(cur + 1);
                                            st.ix = cur + 1;
                                        }
                                        this.emit_cue(Cue::Move, cx);
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    }))
                            })
                            .child(Icon::new(IconName::ChevronRight)),
                    ),
            );

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.84))
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-media-lightbox-in", stage))
            .into_any_element()
    }

    pub(super) fn render_note_reader(
        &self,
        note: &NoteViewEntry,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let heading: SharedString = if note.title.is_empty() {
            note.game_title.clone()
        } else {
            note.title.clone()
        };
        let game_id = note.game_id.clone();

        let card = v_flex()
            .id("bp-activity-note-reader")
            .role(Role::Dialog)
            .aria_label(heading.clone())
            .w(rems(46.0))
            .max_w(rems((m.width - 2.0 * m.gutter).max(26.0)))
            .max_h(rems((m.height - 6.0).max(20.0)))
            .p_6()
            .gap_4()
            .rounded(rems(1.15))
            .bg(c.popover.opacity(if is_dark { 0.96 } else { 0.98 }))
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.primary)
                            .child(format!("{} · {}", note.game_title, note.day)),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_bold()
                            .text_color(c.foreground)
                            .child(heading),
                    ),
            )
            .child(
                v_flex()
                    .id("bp-activity-note-body")
                    .flex_1()
                    .min_h(rems(8.0))
                    .overflow_y_scroll()
                    .p_4()
                    .rounded(rems(0.75))
                    .bg(c.foreground.opacity(0.04))
                    .border_1()
                    .border_color(c.foreground.opacity(0.08))
                    .text_base()
                    .text_color(c.foreground.opacity(0.92))
                    .child(note.text.clone()),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2p5()
                    .when_some(game_id, |d, id| {
                        d.child(
                            h_flex()
                                .id("bp-note-open-game")
                                .role(Role::Button)
                                .px_4()
                                .h(rems(2.6))
                                .gap_2()
                                .items_center()
                                .rounded(rems(0.65))
                                .bg(c.primary)
                                .text_color(c.primary_foreground)
                                .font_semibold()
                                .cursor_pointer()
                                .child(glyph(GamepadInput::Confirm, kind, c, cx))
                                .child(t("bigpicture.activity.open_game"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.jump_from_media_activity_to_game(id.clone(), cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .child(
                        h_flex()
                            .id("bp-note-close")
                            .role(Role::Button)
                            .px_4()
                            .h(rems(2.6))
                            .gap_2()
                            .items_center()
                            .rounded(rems(0.65))
                            .bg(c.foreground.opacity(0.08))
                            .border_1()
                            .border_color(c.foreground.opacity(0.12))
                            .text_color(c.foreground)
                            .font_semibold()
                            .cursor_pointer()
                            .child(glyph(GamepadInput::Back, kind, c, cx))
                            .child(t("bigpicture.hint.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(st) = &mut this.media_activity {
                                    st.note_reader = None;
                                }
                                this.emit_cue(Cue::Back, cx);
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    ),
            );

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.7))
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-activity-note-in", card))
            .into_any_element()
    }
}
