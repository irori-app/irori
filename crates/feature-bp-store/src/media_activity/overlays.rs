//! Fullscreen 10-foot Capture Lightbox and Journal Note Reader overlays for
//! Big Picture's Media & Activity hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled, StyledImage as _, div, rems,
};
use irori_ui::components::art_img_path;
use irori_ui::i18n::t;
use irori_ui::motion::fade_in;

use super::data::{CaptureRow, NoteViewEntry};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_glyph_btn, bp_modal_shell, bp_subtext, bp_tag, bp_trunc, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;

fn dim_overlay(
    alpha: f32,
    fade_id: &'static str,
    card: impl IntoElement + Styled + 'static,
    c: Colors,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .bg(c.background.opacity(alpha))
        .flex()
        .items_center()
        .justify_center()
        .child(fade_in(fade_id, card))
        .into_any_element()
}

impl BpStoreView {
    fn activity_modal_btns(
        open: Option<(irori_core::GameId, &'static str, GamepadInput)>,
        (close_id, close_note): (&'static str, bool),
        kind: Option<irori_ui::gamepad::ControllerKind>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut btns = Vec::with_capacity(2);
        if let Some((game_id, id, input)) = open {
            btns.push(bp_glyph_btn(
                id,
                glyph(input, kind, c, cx),
                t("bigpicture.activity.open_game"),
                true,
                c,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.jump_from_media_activity_to_game(game_id.clone(), cx);
                    this.refocus(window, cx);
                })),
            ));
        }
        btns.push(bp_glyph_btn(
            close_id,
            glyph(GamepadInput::Back, kind, c, cx),
            t("bigpicture.hint.back"),
            false,
            c,
            Box::new(cx.listener(move |this, _, window, cx| {
                if let Some(st) = &mut this.media_activity {
                    if close_note {
                        st.note_reader = None;
                    } else {
                        st.lightbox = None;
                    }
                }
                this.emit_cue(Cue::Back, cx);
                this.refocus(window, cx);
                cx.notify();
            })),
        ));
        btns
    }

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
        let clip_path = cap.shot.path.clone();

        let nav_btn =
            |id: &'static str, icon: IconName, target: Option<usize>, cx: &mut Context<Self>| {
                h_flex()
                    .id(id)
                    .role(Role::Button)
                    .w(rems(2.8))
                    .h(rems(4.5))
                    .items_center()
                    .justify_center()
                    .rounded(rems(0.75))
                    .bg(c
                        .foreground
                        .opacity(if target.is_some() { 0.08 } else { 0.03 }))
                    .text_color(if target.is_some() {
                        c.foreground
                    } else {
                        c.muted_foreground.opacity(0.4)
                    })
                    .when_some(target, |d, next| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.16)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(st) = &mut this.media_activity {
                                    st.lightbox = Some(next);
                                    st.ix = next;
                                }
                                this.emit_cue(Cue::Move, cx);
                                this.refocus(window, cx);
                                cx.notify();
                            }))
                    })
                    .child(Icon::new(icon))
            };

        let stage = bp_v_box(1.15, c.background.opacity(0.96), c.foreground.opacity(0.14))
            .id("bp-media-lightbox")
            .role(Role::Dialog)
            .aria_label(cap.game_title.clone())
            .w(rems((m.width - 3.0).max(32.0)))
            .h(rems((m.height - 3.5).max(22.0)))
            .p_5()
            .gap_3()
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
                                bp_trunc(cap.game_title.clone(), c.foreground)
                                    .text_xl()
                                    .font_bold(),
                            )
                            .child(bp_subtext(cap.date_label.clone(), c.muted_foreground)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                bp_tag(
                                    format!("{} / {len}", cur + 1).into(),
                                    c.foreground.opacity(0.08),
                                    c.foreground,
                                )
                                .px_2p5()
                                .py_1(),
                            )
                            .children(Self::activity_modal_btns(
                                cap.game_id
                                    .clone()
                                    .map(|id| (id, "bp-lightbox-open-game", GamepadInput::Alt)),
                                ("bp-lightbox-close", false),
                                kind,
                                c,
                                cx,
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(nav_btn(
                        "bp-lightbox-prev",
                        IconName::ChevronLeft,
                        cur.checked_sub(1),
                        cx,
                    ))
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
                                let name = cap
                                    .shot
                                    .path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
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
                                                .child(name),
                                        )
                                        .child(bp_glyph_btn(
                                            "bp-lightbox-play-clip",
                                            Icon::new(IconName::Play).small().into_any_element(),
                                            t("bigpicture.activity.play_clip"),
                                            true,
                                            c,
                                            Box::new(cx.listener(move |this, _, _, cx| {
                                                cx.open_url(&format!("file://{}", p.display()));
                                                this.emit_cue(Cue::Confirm, cx);
                                            })),
                                        )),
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
                    .child(nav_btn(
                        "bp-lightbox-next",
                        IconName::ChevronRight,
                        (cur + 1 < len).then_some(cur + 1),
                        cx,
                    )),
            );

        dim_overlay(0.84, "bp-media-lightbox-in", stage, c)
    }

    pub(super) fn render_note_reader(
        &self,
        note: &NoteViewEntry,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let heading = if note.title.is_empty() {
            note.game_title.clone()
        } else {
            note.title.clone()
        };

        let card = bp_modal_shell(
            "bp-activity-note-reader",
            Role::Dialog,
            heading.clone(),
            46.0,
            m,
            bp_modal_surface(c, 0.96, 0.98, cx),
            c,
        )
        .max_h(rems((m.height - 6.0).max(20.0)))
        .child(
            v_flex()
                .gap_1()
                .child(
                    bp_subtext(
                        format!("{} · {}", note.game_title, note.day).into(),
                        c.primary,
                    )
                    .font_semibold(),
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
            bp_v_box(0.75, c.foreground.opacity(0.04), c.foreground.opacity(0.08))
                .id("bp-activity-note-body")
                .flex_1()
                .min_h(rems(8.0))
                .overflow_y_scroll()
                .p_4()
                .text_base()
                .text_color(c.foreground.opacity(0.92))
                .child(note.text.clone()),
        )
        .child(
            h_flex()
                .w_full()
                .justify_end()
                .gap_2p5()
                .children(Self::activity_modal_btns(
                    note.game_id
                        .clone()
                        .map(|id| (id, "bp-note-open-game", GamepadInput::Confirm)),
                    ("bp-note-close", true),
                    kind,
                    c,
                    cx,
                )),
        );

        dim_overlay(0.7, "bp-activity-note-in", card, c)
    }
}
