//! Top-bar and Quick Access media mini-player widgets for Big Picture.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_services::now_playing::MediaPlayerInfo;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::QuickTab;
use crate::gamepad::{self, BatteryExt as _, ControllerKindExt as _};
use crate::nav_sound::Cue;
use crate::view::row_helpers::{
    bp_art_box, bp_chip, bp_h_box, bp_step_media_volume_wheel, bp_subtext, bp_tint, bp_trunc,
    bp_v_box,
};
use crate::view::{BigPictureView, Colors, Overlay};

#[derive(Clone, Copy)]
pub(crate) enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    StepVol(i32),
    LaunchYtm,
}

pub(crate) fn spawn_media_cmd(cmd: MediaCmd, cx: &App) {
    let b = irori_ui::backend(cx);
    irori_ui::run(cx, async move {
        match cmd {
            MediaCmd::PlayPause => b.now_playing_play_pause().await,
            MediaCmd::Next => b.now_playing_next().await,
            MediaCmd::Prev => b.now_playing_previous().await,
            MediaCmd::StepVol(delta) => b.now_playing_step_volume(delta).await,
            MediaCmd::LaunchYtm => b.launch_ytm_rs().await,
        }
    })
    .detach();
}

pub(crate) fn active_media_player(cx: &App) -> Option<MediaPlayerInfo> {
    models(cx)
        .now_playing
        .read(cx)
        .state
        .active_player()
        .cloned()
}

fn player_title(p: &MediaPlayerInfo) -> String {
    if p.title.is_empty() {
        p.identity.clone()
    } else {
        p.title.clone()
    }
}

impl BigPictureView {
    /// Compact top-bar now-playing pill opening Quick Access on the Audio tab.
    pub(crate) fn render_top_media_pill(
        &self,
        c: Colors,
        capsule_bg: Hsla,
        capsule_border: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let player = active_media_player(cx)?;
        let art = models::now_playing_art_img(64, cx);
        let label = player_title(&player);
        let (play_ic, play_col, bd) = if player.playing {
            (IconName::Pause, c.primary, c.primary.opacity(0.5))
        } else {
            (IconName::Play, c.muted_foreground, capsule_border)
        };
        Some(
            bp_h_box(999.0, capsule_bg, bd)
                .id("bp-top-media")
                .role(Role::Button)
                .aria_label(label.clone())
                .w_auto()
                .flex_shrink_0()
                .h(rems(2.1))
                .max_w(rems(11.5))
                .pl_1()
                .pr_2p5()
                .gap_1p5()
                .cursor_pointer()
                .text_sm()
                .text_color(c.foreground)
                .hover(|s| s.bg(c.foreground.opacity(0.10)))
                .child(
                    bp_art_box(
                        art,
                        IconName::Music,
                        c.foreground,
                        c.primary.opacity(0.16),
                        rems(999.0),
                    )
                    .size(rems(1.45)),
                )
                .child(div().min_w_0().truncate().child(label))
                .child(Icon::new(play_ic).xsmall().text_color(play_col))
                .on_scroll_wheel(bp_step_media_volume_wheel)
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
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let player = active_media_player(cx)?;
        let art = models::now_playing_art_img(96, cx);
        let bg = bp_tint(c.foreground, c, 0.06, 0.05);
        let bd = if player.playing {
            c.primary.opacity(0.45)
        } else {
            c.border
        };
        Some(
            bp_h_box(0.75, bg, bd)
                .id("bp-qa-media-card")
                .px_3()
                .py_2p5()
                .gap_3()
                .rounded(c.radius_lg)
                .on_scroll_wheel(bp_step_media_volume_wheel)
                .child(
                    bp_art_box(
                        art,
                        IconName::Music,
                        c.foreground,
                        c.primary.opacity(0.16),
                        c.radius,
                    )
                    .size(rems(2.5)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .font_semibold()
                                .min_w_0()
                                .truncate()
                                .child(player_title(&player)),
                        )
                        .when(!player.artist.is_empty(), |d| {
                            d.child(bp_subtext(player.artist.into(), c.muted_foreground).text_sm())
                        }),
                )
                .child(bp_chip(
                    player.identity.into(),
                    c.foreground.opacity(0.08),
                    c.muted_foreground,
                ))
                .into_any_element(),
        )
    }

    /// Compact horizontal 3-button Media Transport bar (`Prev | Play/Pause | Next`).
    pub(crate) fn render_quick_media_transport(
        &self,
        row_ix: usize,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playing = active_media_player(cx).is_some_and(|p| p.playing);
        let play_label = t(if playing {
            "bigpicture.media.pause"
        } else {
            "bigpicture.media.play"
        });
        let side_bg = bp_tint(c.foreground, c, 0.06, 0.05);
        let side_hover = bp_tint(c.foreground, c, 0.14, 0.11);

        let skip_btn = |id: &'static str,
                        key: &'static str,
                        icon: IconName,
                        cmd: MediaCmd,
                        cx: &mut Context<Self>| {
            h_flex()
                .id(id)
                .role(Role::Button)
                .aria_label(t(key))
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
                .child(Icon::new(icon).small())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.overlay = Some(Overlay::Menu { ix: row_ix });
                    this.emit_cue(Cue::Toggle, cx);
                    spawn_media_cmd(cmd, cx);
                }))
        };

        let prev = skip_btn(
            "bp-qa-media-prev",
            "bigpicture.media.prev",
            IconName::SkipBack,
            MediaCmd::Prev,
            cx,
        );
        let next = skip_btn(
            "bp-qa-media-next",
            "bigpicture.media.next",
            IconName::SkipForward,
            MediaCmd::Next,
            cx,
        );
        let (box_bg, box_bd) = if focused {
            (bp_tint(c.primary, c, 0.16, 0.12), c.primary.opacity(0.85))
        } else {
            (
                bp_tint(c.background, c, 0.32, 0.22),
                c.foreground.opacity(0.08),
            )
        };
        let (play_bg, play_fg, play_hover) = if focused {
            (c.primary, c.primary_foreground, c.primary.opacity(0.9))
        } else if playing {
            (
                bp_tint(c.primary, c, 0.22, 0.16),
                c.foreground,
                c.primary.opacity(0.30),
            )
        } else {
            (
                bp_tint(c.foreground, c, 0.10, 0.08),
                c.foreground,
                side_hover,
            )
        };

        bp_h_box(0.75, box_bg, box_bd)
            .id("bp-qa-media-transport")
            .p_1()
            .gap_1p5()
            .when(focused, |d| d.shadow_sm())
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.hover_quick_row(row_ix, cx)))
            .child(prev)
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
                    .bg(play_bg)
                    .text_color(play_fg)
                    .hover(move |s| s.bg(play_hover))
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
                        this.emit_cue(Cue::Confirm, cx);
                        spawn_media_cmd(MediaCmd::PlayPause, cx);
                    })),
            )
            .child(next)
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
            return bp_v_box(0.8, c.foreground.opacity(0.05), c.foreground.opacity(0.10))
                .px_3p5()
                .py_3()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.quick.no_controllers"))
                .into_any_element();
        }
        v_flex()
            .w_full()
            .gap_2()
            .children(pads.into_iter().enumerate().map(|(i, pad)| {
                let name = pad.kind.label();
                let aria = t_args(
                    "bigpicture.controller.connected",
                    &[("controller", name.as_str())],
                );
                bp_h_box(0.8, c.foreground.opacity(0.06), c.foreground.opacity(0.11))
                    .id(("bp-qa-pad", i))
                    .aria_label(aria)
                    .px_3()
                    .py_2p5()
                    .gap_3()
                    .child(
                        bp_art_box(
                            None,
                            IconName::Gamepad2,
                            c.primary,
                            c.primary.opacity(0.16),
                            rems(0.5),
                        )
                        .size(rems(2.1)),
                    )
                    .child(bp_trunc(name, c.foreground).font_semibold())
                    .when_some(pad.battery.label(), |d, bat| {
                        d.child(bp_chip(
                            bat.into(),
                            c.foreground.opacity(0.08),
                            c.foreground.opacity(0.85),
                        ))
                    })
            }))
            .into_any_element()
    }
}
