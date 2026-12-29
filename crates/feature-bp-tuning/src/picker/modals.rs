//! Switch-running-game and slider modal renderers for `Overlay::Picker`.

use gpui_kit::component::slider::Slider;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::GameCover;
use irori_ui::i18n::{t, t_args};

use crate::BpTuningView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_dot, bp_glyph_btn, bp_h_box, bp_modal_shell, bp_muted, bp_tag, bp_title,
};
use irori_ui_bigpicture::tab_rail::bp_modal_surface;

use super::*;

impl BpTuningView {
    pub(super) fn render_switch_running_game(
        &self,
        kind: &PickerKind,
        choice: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let PickerKind::SwitchRunningGame {
            generation,
            running,
            next,
            platform,
            vanilla,
            with_log,
        } = kind
        else {
            return div().into_any_element();
        };
        let running_title = self.game_title_or_id(running, cx);
        let next_title = self.game_title_or_id(next, cx);
        let title = t("bigpicture.switch_game.title");
        let body = t_args(
            "bigpicture.switch_game.body",
            &[("running", &running_title), ("next", &next_title)],
        );
        let close_play = t_args(
            "bigpicture.switch_game.close_and_play",
            &[("next", &next_title)],
        );
        let back_to = t_args(
            "bigpicture.switch_game.back_to",
            &[("running", &running_title)],
        );
        let generation = *generation;
        let (r_stop, n_stop, r_resume) = (running.clone(), next.clone(), running.clone());
        let (platform, vanilla, with_log) = (*platform, *vanilla, *with_log);

        let dialog = bp_modal_shell(
            "bp-switch-running-dialog",
            Role::AlertDialog,
            title.clone(),
            38.0,
            m,
            bp_modal_surface(c, 0.88, 0.96, cx),
            c,
        )
        .border_color(c.foreground.opacity(0.18))
        .child(bp_title(title, c))
        .child(
            bp_h_box(0.85, c.foreground.opacity(0.06), c.green.opacity(0.35))
                .p_3()
                .gap_3p5()
                .when_some(
                    irori_ui::models(cx)
                        .library
                        .read(cx)
                        .snapshot
                        .get(running)
                        .cloned(),
                    |row, g| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .rounded(rems(0.55))
                                .overflow_hidden()
                                .border_1()
                                .border_color(c.green.opacity(0.65))
                                .child(
                                    GameCover::new(g).width(rems(4.8)).radius(gpui_kit::px(8.0)),
                                ),
                        )
                    },
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1p5()
                        .child(
                            bp_h_box(999.0, c.green.opacity(0.20), c.green.opacity(0.65))
                                .w_auto()
                                .flex_shrink_0()
                                .self_start()
                                .px_2p5()
                                .py_0p5()
                                .gap_1p5()
                                .text_xs()
                                .font_bold()
                                .text_color(c.foreground)
                                .child(bp_dot(0.375, c.green))
                                .child(irori_ui_bigpicture::types::live_playing_label(running, cx)),
                        )
                        .child(
                            div()
                                .text_lg()
                                .font_bold()
                                .text_color(c.foreground)
                                .line_clamp(2)
                                .child(running_title),
                        )
                        .child(bp_muted(body, c).line_height(rems(1.35))),
                ),
        )
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(Self::picker_action_row(
                    "bp-switch-cancel",
                    IconName::X,
                    t("bigpicture.uninstall.cancel"),
                    (choice == 0, false),
                    c,
                    move |this, _, cx| this.close_picker(cx),
                    cx,
                ))
                .child(Self::picker_action_row(
                    "bp-switch-confirm",
                    IconName::Play,
                    close_play,
                    (choice == 1, true),
                    c,
                    move |this, window, cx| {
                        this.close_picker(cx);
                        this.host.run_action(
                            irori_ui_bigpicture::hooks::BpHostAction::SwitchRunningGame {
                                generation,
                                running: r_stop.clone(),
                                next: n_stop.clone(),
                                platform,
                                vanilla,
                                with_log,
                            },
                            window,
                            cx,
                        );
                    },
                    cx,
                ))
                .child(Self::picker_action_row(
                    "bp-switch-resume",
                    IconName::AppWindow,
                    back_to,
                    (choice == 2, false),
                    c,
                    move |this, window, cx| {
                        this.close_picker(cx);
                        this.host.run_action(
                            irori_ui_bigpicture::hooks::BpHostAction::ResumeRunningGame(
                                r_resume.clone(),
                            ),
                            window,
                            cx,
                        );
                    },
                    cx,
                )),
        );

        bp_centered_overlay("bp-switch-running-in", dialog.into_any_element())
    }

    pub(super) fn render_slider_picker(
        &self,
        slider: &SliderModalState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = slider.row.title();
        let (min, max) = slider.row.bounds();
        let value = slider.value;
        let kind = active_kind(cx);

        let presets = slider.row.presets().iter().copied().map(|preset| {
            let active = preset == value;
            let (bg, bd, fg) = if active {
                (c.primary, c.primary, c.primary_foreground)
            } else {
                (
                    c.foreground.opacity(0.07),
                    c.foreground.opacity(0.12),
                    c.foreground.opacity(0.86),
                )
            };
            bp_h_box(0.6, bg, bd)
                .id(SharedString::from(format!("bp-slider-preset-{preset}")))
                .flex_1()
                .py_1p5()
                .justify_center()
                .text_color(fg)
                .when(!active, |d| d.hover(|s| s.bg(c.foreground.opacity(0.14))))
                .cursor_pointer()
                .text_xs()
                .font_bold()
                .child(format!("{preset}%"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_slider_value(preset, window, cx);
                    this.refocus(window, cx);
                }))
        });

        let dialog = bp_modal_shell(
            "bp-slider-dialog",
            Role::Dialog,
            title.clone(),
            32.0,
            m,
            bp_modal_surface(c, 0.88, 0.96, cx),
            c,
        )
        .gap_5()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_4()
                .child(bp_title(title, c).truncate())
                .child(
                    bp_tag(
                        format!("{value}%").into(),
                        c.primary.opacity(0.16),
                        c.primary,
                    )
                    .px_3()
                    .py_1()
                    .rounded(rems(0.65))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
                    .text_2xl()
                    .font_extrabold(),
                ),
        )
        .child(
            v_flex()
                .w_full()
                .gap_2()
                .child(div().w_full().py_1().child(Slider::new(&slider.state)))
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .text_xs()
                        .font_semibold()
                        .text_color(c.muted_foreground)
                        .child(format!("{min}%"))
                        .child(format!("{max}%")),
                ),
        )
        .child(h_flex().w_full().gap_2().children(presets))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .pt_2()
                .border_t_1()
                .border_color(c.foreground.opacity(0.08))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(glyph(GamepadInput::Left, kind, c, cx))
                        .child(glyph(GamepadInput::Right, kind, c, cx))
                        .child("±5%")
                        .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                        .child(glyph(GamepadInput::NextPage, kind, c, cx))
                        .child("±1%"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(bp_glyph_btn(
                            "bp-slider-cancel",
                            glyph(GamepadInput::Back, kind, c, cx),
                            t("bigpicture.uninstall.cancel"),
                            false,
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.cancel_slider_picker(cx);
                                this.refocus(window, cx);
                            })),
                        ))
                        .child(bp_glyph_btn(
                            "bp-slider-done",
                            glyph(GamepadInput::Confirm, kind, c, cx),
                            t("bigpicture.hint.select"),
                            true,
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.close_picker(cx);
                                this.refocus(window, cx);
                            })),
                        )),
                ),
        );

        bp_centered_overlay("bp-slider-in", dialog.into_any_element())
    }
}
