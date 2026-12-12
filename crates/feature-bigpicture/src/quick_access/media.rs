//! Top-bar and Quick Access media mini-player widgets for Big Picture.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Role, ScrollWheelEvent, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div,
    rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::QuickTab;
use crate::gamepad;
use crate::view::{BigPictureView, Colors, Overlay};

impl BigPictureView {
    /// Compact top-bar now-playing pill opening Quick Access on the Audio tab.
    pub(crate) fn render_top_media_pill(
        &self,
        c: Colors,
        capsule_bg: Hsla,
        capsule_border: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let player = models(cx)
            .now_playing
            .read(cx)
            .state
            .active_player()
            .cloned()?;
        let art = irori_ui::models::now_playing_art_img(64, cx);
        let label = if player.title.is_empty() {
            player.identity
        } else {
            player.title
        };
        let has_art = art.is_some();
        Some(
            h_flex()
                .id("bp-top-media")
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_shrink_0()
                .h(rems(2.1))
                .max_w(rems(11.5))
                .pl_1()
                .pr_2p5()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .bg(capsule_bg)
                .border_1()
                .border_color(if player.playing {
                    c.primary.opacity(0.5)
                } else {
                    capsule_border
                })
                .cursor_pointer()
                .text_sm()
                .text_color(c.foreground)
                .hover(|s| s.bg(c.foreground.opacity(0.10)))
                .child(
                    div()
                        .size(rems(1.45))
                        .flex_shrink_0()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(c.primary.opacity(0.16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(art, |d, img| {
                            d.child(img.size_full().rounded_full().object_fit(ObjectFit::Cover))
                        })
                        .when(!has_art, |d| d.child(Icon::new(IconName::Music).xsmall())),
                )
                .child(div().min_w_0().truncate().child(label))
                .child(
                    Icon::new(if player.playing {
                        IconName::Pause
                    } else {
                        IconName::Play
                    })
                    .xsmall()
                    .text_color(if player.playing {
                        c.primary
                    } else {
                        c.muted_foreground
                    }),
                )
                .on_scroll_wheel(|e: &ScrollWheelEvent, window, cx| {
                    let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
                    if dy.abs() < 0.01 {
                        return;
                    }
                    cx.stop_propagation();
                    let step = if dy > 0.0 { 5 } else { -5 };
                    let b = irori_ui::backend(cx);
                    irori_ui::run(cx, async move { b.now_playing_step_volume(step).await })
                        .detach();
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_quick_access(QuickTab::Audio, cx);
                    this.focus.focus(window, cx);
                }))
                .into_any_element(),
        )
    }

    /// Track summary card shown at the top of the Quick Access Audio tab.
    pub(crate) fn render_quick_media_card(
        &self,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let player = models(cx)
            .now_playing
            .read(cx)
            .state
            .active_player()
            .cloned()?;
        let art = irori_ui::models::now_playing_art_img(96, cx);
        let has_art = art.is_some();
        Some(
            h_flex()
                .id("bp-qa-media-card")
                .w_full()
                .px_3()
                .py_2p5()
                .gap_3()
                .items_center()
                .rounded(c.radius_lg)
                .bg(c.foreground.opacity(if is_dark { 0.06 } else { 0.05 }))
                .border_1()
                .border_color(if player.playing {
                    c.primary.opacity(0.45)
                } else {
                    c.border
                })
                .on_scroll_wheel(|e: &ScrollWheelEvent, window, cx| {
                    let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
                    if dy.abs() < 0.01 {
                        return;
                    }
                    cx.stop_propagation();
                    let step = if dy > 0.0 { 5 } else { -5 };
                    let b = irori_ui::backend(cx);
                    irori_ui::run(cx, async move { b.now_playing_step_volume(step).await })
                        .detach();
                })
                .child(
                    div()
                        .size(rems(2.5))
                        .flex_shrink_0()
                        .rounded(c.radius)
                        .overflow_hidden()
                        .bg(c.primary.opacity(0.16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(art, |d, img| {
                            d.child(
                                img.size_full()
                                    .rounded(c.radius)
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        .when(!has_art, |d| d.child(Icon::new(IconName::Music))),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().font_semibold().min_w_0().truncate().child(
                            if player.title.is_empty() {
                                player.identity.clone()
                            } else {
                                player.title.clone()
                            },
                        ))
                        .when(!player.artist.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_sm()
                                    .text_color(c.muted_foreground)
                                    .min_w_0()
                                    .truncate()
                                    .child(player.artist.clone()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .bg(c.foreground.opacity(0.08))
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(player.identity),
                )
                .into_any_element(),
        )
    }

    /// Compact horizontal 3-button Media Transport bar (`Prev | Play/Pause | Next`)
    /// replacing 3 stacked vertical rows in the Audio tab. On controller, Left/Right
    /// skip tracks and Confirm toggles Play/Pause; with mouse, each button clicks directly.
    pub(crate) fn render_quick_media_transport(
        &self,
        row_ix: usize,
        focused: bool,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playing = models(cx)
            .now_playing
            .read(cx)
            .state
            .active_player()
            .is_some_and(|p| p.playing);
        let play_label = t(if playing {
            "bigpicture.media.pause"
        } else {
            "bigpicture.media.play"
        });
        let prev_label = t("bigpicture.media.prev");
        let next_label = t("bigpicture.media.next");
        let side_bg = c.foreground.opacity(if is_dark { 0.06 } else { 0.05 });
        let side_hover = c.foreground.opacity(if is_dark { 0.14 } else { 0.11 });

        h_flex()
            .id("bp-qa-media-transport")
            .w_full()
            .p_1()
            .gap_1p5()
            .items_center()
            .rounded(rems(0.75))
            .border_1()
            .map(|d| {
                if focused {
                    d.bg(c.primary.opacity(if is_dark { 0.16 } else { 0.12 }))
                        .border_color(c.primary.opacity(0.85))
                        .shadow_sm()
                } else {
                    d.bg(c.background.opacity(if is_dark { 0.32 } else { 0.22 }))
                        .border_color(c.foreground.opacity(0.08))
                }
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if matches!(this.overlay, Some(Overlay::Menu { ix: cur }) if cur != row_ix) {
                    this.overlay = Some(Overlay::Menu { ix: row_ix });
                    cx.notify();
                }
            }))
            .child(
                h_flex()
                    .id("bp-qa-media-prev")
                    .role(Role::Button)
                    .aria_label(prev_label)
                    .flex_shrink_0()
                    .w(rems(3.2))
                    .h(rems(2.5))
                    .items_center()
                    .justify_center()
                    .rounded(rems(0.55))
                    .bg(side_bg)
                    .text_color(c.foreground.opacity(0.88))
                    .cursor_pointer()
                    .hover(move |s| s.bg(side_hover).text_color(c.foreground))
                    .child(Icon::new(IconName::SkipBack).small())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.overlay = Some(Overlay::Menu { ix: row_ix });
                        this.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                        let b = irori_ui::backend(cx);
                        irori_ui::run(cx, async move { b.now_playing_previous().await }).detach();
                    })),
            )
            .child(
                h_flex()
                    .id("bp-qa-media-play")
                    .role(Role::Button)
                    .aria_label(play_label.clone())
                    .flex_1()
                    .min_w_0()
                    .h(rems(2.5))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .justify_center()
                    .rounded(rems(0.55))
                    .cursor_pointer()
                    .text_sm()
                    .font_semibold()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary)
                                .text_color(c.primary_foreground)
                                .hover(|s| s.bg(c.primary.opacity(0.9)))
                        } else if playing {
                            d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.16 }))
                                .text_color(c.foreground)
                                .hover(|s| s.bg(c.primary.opacity(0.30)))
                        } else {
                            d.bg(c.foreground.opacity(if is_dark { 0.10 } else { 0.08 }))
                                .text_color(c.foreground)
                                .hover(move |s| s.bg(side_hover))
                        }
                    })
                    .child(
                        Icon::new(if playing {
                            IconName::Pause
                        } else {
                            IconName::Play
                        })
                        .small(),
                    )
                    .child(div().min_w_0().truncate().child(play_label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.overlay = Some(Overlay::Menu { ix: row_ix });
                        this.emit_cue(crate::nav_sound::Cue::Confirm, cx);
                        let b = irori_ui::backend(cx);
                        irori_ui::run(cx, async move { b.now_playing_play_pause().await }).detach();
                    })),
            )
            .child(
                h_flex()
                    .id("bp-qa-media-next")
                    .role(Role::Button)
                    .aria_label(next_label)
                    .flex_shrink_0()
                    .w(rems(3.2))
                    .h(rems(2.5))
                    .items_center()
                    .justify_center()
                    .rounded(rems(0.55))
                    .bg(side_bg)
                    .text_color(c.foreground.opacity(0.88))
                    .cursor_pointer()
                    .hover(move |s| s.bg(side_hover).text_color(c.foreground))
                    .child(Icon::new(IconName::SkipForward).small())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.overlay = Some(Overlay::Menu { ix: row_ix });
                        this.emit_cue(crate::nav_sound::Cue::Toggle, cx);
                        let b = irori_ui::backend(cx);
                        irori_ui::run(cx, async move { b.now_playing_next().await }).detach();
                    })),
            )
            .into_any_element()
    }

    /// Connected controller summary cards shown at the top of `QuickTab::Controllers`.
    pub(crate) fn render_quick_controller_cards(
        &self,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pads = gamepad::model(cx)
            .map(|p| p.read(cx).controllers().to_vec())
            .unwrap_or_default();
        if pads.is_empty() {
            v_flex()
                .w_full()
                .px_3p5()
                .py_3()
                .rounded(rems(0.8))
                .bg(c.foreground.opacity(0.05))
                .border_1()
                .border_color(c.foreground.opacity(0.10))
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.quick.no_controllers"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_2()
                .children(pads.into_iter().enumerate().map(|(i, pad)| {
                    let name = pad.kind.label();
                    let aria = t_args(
                        "bigpicture.controller.connected",
                        &[("controller", name.as_str())],
                    );
                    h_flex()
                        .id(("bp-qa-pad", i))
                        .aria_label(aria)
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .gap_3()
                        .items_center()
                        .rounded(rems(0.8))
                        .bg(c.foreground.opacity(0.06))
                        .border_1()
                        .border_color(c.foreground.opacity(0.11))
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .size(rems(2.1))
                                .rounded(rems(0.5))
                                .bg(c.primary.opacity(0.16))
                                .text_color(c.primary)
                                .child(Icon::new(IconName::Gamepad2).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_semibold()
                                .child(name),
                        )
                        .when_some(pad.battery.label(), |d, bat| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(c.foreground.opacity(0.08))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(c.foreground.opacity(0.85))
                                    .child(bat),
                            )
                        })
                }))
                .into_any_element()
        }
    }
}
