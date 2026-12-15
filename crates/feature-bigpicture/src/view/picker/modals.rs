//! Switch-running-game and slider modal renderers for `Overlay::Picker`.

use gpui_kit::component::slider::Slider;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{GameId, InstallPlatform};
use irori_ui::components::GameCover;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::super::glyphs::{active_kind, glyph};
use super::super::{BigPictureView, Colors};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;

use super::*;

impl BigPictureView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_switch_running_game(
        &self,
        running: GameId,
        next: GameId,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        with_log: bool,
        choice: usize,
        c: Colors,
        m: Metrics,
        bg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running_game = self.find_game(&running).cloned();
        let running_title = running_game
            .as_ref()
            .map(|g| g.title.clone())
            .unwrap_or_else(|| running.app_name.to_string());
        let next_title = self
            .find_game(&next)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| next.app_name.to_string());
        let live_label = Self::live_playing_label(&running, cx);
        let body = t_args(
            "bigpicture.switch_game.body",
            &[
                ("running", running_title.as_str()),
                ("next", next_title.as_str()),
            ],
        );
        let close_play_label = t_args(
            "bigpicture.switch_game.close_and_play",
            &[("next", next_title.as_str())],
        );
        let back_to_label = t_args(
            "bigpicture.switch_game.back_to",
            &[("running", running_title.as_str())],
        );

        let r_stop = running.clone();
        let n_stop = next.clone();
        let r_resume = running.clone();

        let dialog = v_flex()
            .id("bp-switch-running-dialog")
            .role(Role::AlertDialog)
            .aria_label(t("bigpicture.switch_game.title"))
            .w(rems(38.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_6()
            .gap_4()
            .rounded(rems(1.1))
            .bg(bg)
            .border_1()
            .border_color(c.foreground.opacity(0.18))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_xl()
                    .font_extrabold()
                    .text_color(c.foreground)
                    .child(t("bigpicture.switch_game.title")),
            )
            .child(
                h_flex()
                    .w_full()
                    .p_3()
                    .gap_3p5()
                    .items_center()
                    .rounded(rems(0.85))
                    .bg(c.foreground.opacity(0.06))
                    .border_1()
                    .border_color(c.green.opacity(0.35))
                    .when_some(running_game, |row, g| {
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
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1p5()
                                    .self_start()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(c.green.opacity(0.20))
                                    .border_1()
                                    .border_color(c.green.opacity(0.65))
                                    .text_xs()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(
                                        div().size_1p5().rounded_full().flex_shrink_0().bg(c.green),
                                    )
                                    .child(live_label),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .line_clamp(2)
                                    .child(running_title),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .line_height(rems(1.35))
                                    .text_color(c.muted_foreground)
                                    .child(body),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(Self::overlay_row(
                        "bp-switch-cancel".into(),
                        IconName::X,
                        t("bigpicture.uninstall.cancel"),
                        choice == 0,
                        false,
                        false,
                        c,
                        move |this, _, cx| {
                            this.close_picker(cx);
                        },
                        cx,
                    ))
                    .child(Self::overlay_row(
                        "bp-switch-confirm".into(),
                        IconName::Play,
                        close_play_label,
                        choice == 1,
                        true,
                        false,
                        c,
                        move |this, window, cx| {
                            this.close_picker(cx);
                            this.switch_running_game_and_launch(
                                r_stop.clone(),
                                n_stop.clone(),
                                platform,
                                vanilla,
                                with_log,
                                window,
                                cx,
                            );
                        },
                        cx,
                    ))
                    .child(Self::overlay_row(
                        "bp-switch-resume".into(),
                        IconName::AppWindow,
                        back_to_label,
                        choice == 2,
                        false,
                        false,
                        c,
                        move |this, window, cx| {
                            this.close_picker(cx);
                            this.resume_running_game(r_resume.clone(), window, cx);
                        },
                        cx,
                    )),
            );

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-switch-running-in", dialog))
            .into_any_element()
    }

    pub(super) fn render_slider_picker(
        &self,
        slider: &SliderModalState,
        c: Colors,
        m: Metrics,
        bg: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = slider.row.title();
        let (min, max) = slider.row.bounds();
        let value = slider.value;
        let kind = active_kind(cx);
        let presets: Vec<AnyElement> = slider
            .row
            .presets()
            .iter()
            .copied()
            .map(|preset| {
                let active = preset == value;
                div()
                    .id(SharedString::from(format!("bp-slider-preset-{preset}")))
                    .flex_1()
                    .py_1p5()
                    .rounded(rems(0.6))
                    .border_1()
                    .cursor_pointer()
                    .text_center()
                    .text_xs()
                    .font_bold()
                    .map(|d| {
                        if active {
                            d.bg(c.primary)
                                .border_color(c.primary)
                                .text_color(c.primary_foreground)
                        } else {
                            d.bg(c.foreground.opacity(0.07))
                                .border_color(c.foreground.opacity(0.12))
                                .text_color(c.foreground.opacity(0.86))
                                .hover(|s| s.bg(c.foreground.opacity(0.14)))
                        }
                    })
                    .child(format!("{preset}%"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_slider_value(preset, window, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let dialog = v_flex()
            .id("bp-slider-dialog")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(rems(32.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_6()
            .gap_5()
            .rounded(rems(1.1))
            .bg(bg)
            .border_1()
            .border_color(c.foreground.opacity(0.16))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .text_xl()
                            .font_extrabold()
                            .text_color(c.foreground)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded(rems(0.65))
                            .bg(c.primary.opacity(0.16))
                            .border_1()
                            .border_color(c.primary.opacity(0.45))
                            .text_2xl()
                            .font_extrabold()
                            .text_color(c.primary)
                            .child(format!("{value}%")),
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
                            .child(
                                h_flex()
                                    .id("bp-slider-cancel")
                                    .px_3p5()
                                    .h(rems(2.2))
                                    .items_center()
                                    .gap_1p5()
                                    .rounded_full()
                                    .bg(c.foreground.opacity(0.08))
                                    .border_1()
                                    .border_color(c.foreground.opacity(0.12))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(c.foreground.opacity(0.14)))
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(glyph(GamepadInput::Back, kind, c, cx))
                                    .child(t("bigpicture.uninstall.cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.cancel_slider_picker(cx);
                                        this.focus.focus(window, cx);
                                    })),
                            )
                            .child(
                                h_flex()
                                    .id("bp-slider-done")
                                    .px_4()
                                    .h(rems(2.2))
                                    .items_center()
                                    .gap_1p5()
                                    .rounded_full()
                                    .bg(c.primary)
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.92))
                                    .text_sm()
                                    .font_bold()
                                    .text_color(c.primary_foreground)
                                    .child(glyph(GamepadInput::Confirm, kind, c, cx))
                                    .child(t("bigpicture.hint.select"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_picker(cx);
                                        this.focus.focus(window, cx);
                                    })),
                            ),
                    ),
            );

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-slider-in", dialog))
            .into_any_element()
    }
}
