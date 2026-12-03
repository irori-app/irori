//! Live button dock, polling diagnostics, and vibration tester for the tester tab.

//! "Test" tab of [`ButtonMapPanel`]: cross-platform live controller
//! diagnostics (Linux, Windows, macOS).
//!
//! Includes the 72-sector (5°) raw high-rate stick circularity & rest drift
//! canvas (RMS accuracy), vertical trigger full-travel gauges (`Max pull` /
//! `At rest`), live 17-button + 4-axis monitor (`Live input`), hardware polling
//! rate (`Hz · ms`), and clickable 2-motor + 3-pattern vibration tester with
//! automatic stop.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{
    self, ControllerInfo, ControllerKind, LivePadSnapshot, RumbleCommand, RumblePattern,
};
use irori_ui::i18n::t;

use super::super::ButtonMapPanel;
use super::super::wizard::calibration_cap_label;

use super::*;

impl ButtonMapPanel {
    fn stop_rumble_test(&mut self, cx: &mut Context<Self>) {
        gamepad::trigger_rumble(RumbleCommand::stop(), cx);
        self.calibrate.rumble_visual = None;
        cx.notify();
    }

    fn trigger_rumble_test(&mut self, spec: RumbleSpec, cx: &mut Context<Self>) {
        let dur = Duration::from_millis(spec.duration_ms);
        let scale = f32::from(self.calibrate.rumble_intensity_pct.clamp(10, 100)) / 100.0;
        gamepad::trigger_rumble(
            RumbleCommand::with_pattern(spec.strong * scale, spec.weak * scale, dur, spec.pattern),
            cx,
        );
        self.calibrate.rumble_visual = Some((spec.side, spec.preset, Instant::now() + dur));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(dur).await;
            let _ = this.update(cx, |this, cx| {
                if this.calibrate.active_rumble().is_none() {
                    this.calibrate.rumble_visual = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Footer inside the Hero SVG card on Test: 17-button live tested strip + Clear test button.
    pub(in crate::controller_map) fn render_cal_buttons_dock(
        &self,
        snap: &LivePadSnapshot,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, border, bg, primary, success, secondary, radius, mono_font) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.border,
                theme.background,
                theme.primary,
                theme.success,
                theme.secondary,
                theme.radius,
                theme.mono_font_family.clone(),
            )
        };
        let tested = self.calibrate.tested_count();
        let total = CALIBRATION_ORDER.len();

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child(t("settings.controller_map.cal.buttons_one_press")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .font_family(mono_font)
                            .text_color(if tested == total { success } else { fg })
                            .child(format!("{tested} / {total}")),
                    ),
            )
            .child(
                Button::new("cal-reset-test")
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .label(t("settings.controller_map.cal.reset_test"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let epoch = gamepad::reset_telemetry(cx);
                        this.calibrate.reset_with_epoch(epoch);
                        cx.notify();
                    })),
            );

        let chips = CALIBRATION_ORDER.into_iter().fold(
            h_flex().w_full().gap_1().flex_wrap().items_center(),
            |row, btn| {
                let bit = button_bit(btn);
                let pressed = (snap.pressed_mask & bit) != 0;
                let was_tested = (self.calibrate.tested_mask & bit) != 0;
                let bar_color = if pressed {
                    primary
                } else if was_tested {
                    success
                } else {
                    secondary
                };
                row.child(
                    v_flex()
                        .flex_1()
                        .min_w(rems(2.15))
                        .gap_1()
                        .items_center()
                        .child(div().w_full().h(px(4.0)).rounded_full().bg(bar_color))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(if pressed {
                                    primary
                                } else if was_tested {
                                    fg
                                } else {
                                    muted_fg
                                })
                                .child(calibration_cap_label(btn, shown)),
                        ),
                )
            },
        );

        v_flex()
            .w_full()
            .min_w_0()
            .p_2p5()
            .gap_2()
            .rounded(radius)
            .bg(bg.opacity(0.75))
            .border_1()
            .border_color(border)
            .child(header)
            .child(chips)
            .into_any_element()
    }

    /// Compact full-width Vibration tester bar rendered beneath the unified Hero controller card.
    pub(in crate::controller_map) fn render_cal_dashboard(
        &self,
        snap: &LivePadSnapshot,
        primary_pad: Option<&ControllerInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_rumble_card(snap, primary_pad, cx)
    }

    fn render_rumble_card(
        &self,
        snap: &LivePadSnapshot,
        primary_pad: Option<&ControllerInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, border, bg, primary, secondary, radius, radius_lg, mono_font) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.border,
                theme.background,
                theme.primary,
                theme.secondary,
                theme.radius,
                theme.radius_lg,
                theme.mono_font_family.clone(),
            )
        };

        let has_pad = primary_pad.is_some();
        let rumble_supported =
            snap.rumble_supported || primary_pad.is_some_and(|p| p.rumble_supported);
        let can_rumble = has_pad && rumble_supported;
        let active_side = self.calibrate.active_rumble();
        let active_preset = self.calibrate.active_rumble_preset();
        let is_vibrating = active_side.is_some();
        let left_lit = matches!(active_side, Some(RumbleSide::Left | RumbleSide::Both));
        let right_lit = matches!(active_side, Some(RumbleSide::Right | RumbleSide::Both));
        let cur_intensity = self.calibrate.rumble_intensity_pct;

        let intensity_picker = RUMBLE_INTENSITIES.into_iter().fold(
            h_flex()
                .gap_0p5()
                .p_0p5()
                .rounded_full()
                .bg(bg.opacity(0.65))
                .border_1()
                .border_color(border),
            |row, pct| {
                let selected = cur_intensity == pct;
                let mut btn = Button::new(("cal-rumble-intensity", usize::from(pct)))
                    .xsmall()
                    .rounded_full()
                    .disabled(!can_rumble)
                    .label(format!("{pct}%"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.calibrate.rumble_intensity_pct = pct;
                        cx.notify();
                    }));
                btn = if selected { btn.primary() } else { btn.ghost() };
                row.child(btn)
            },
        );

        let status_el = if is_vibrating {
            Button::new("cal-rumble-stop")
                .outline()
                .xsmall()
                .rounded_full()
                .icon(IconName::Square)
                .label(t("settings.controller_map.cal.rumble_stop"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stop_rumble_test(cx);
                }))
                .into_any_element()
        } else if can_rumble {
            Tag::success()
                .xsmall()
                .outline()
                .child(t("settings.controller_map.cal.rumble_supported"))
                .into_any_element()
        } else {
            Tag::secondary()
                .xsmall()
                .outline()
                .child(t("settings.controller_map.cal.rumble_unsupported_tag"))
                .into_any_element()
        };

        let header = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(IconName::Vibrate)
                                    .xsmall()
                                    .text_color(if is_vibrating { primary } else { muted_fg }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(t("settings.controller_map.cal.rumble_title")),
                            ),
                    )
                    .when(!has_pad || !rumble_supported, |row| {
                        row.child(div().text_xs().text_color(muted_fg).child(if !has_pad {
                            t("settings.controller_map.cal.no_pad")
                        } else {
                            t("settings.controller_map.cal.rumble_unsupported")
                        }))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.cal.rumble_intensity")),
                            )
                            .child(intensity_picker),
                    )
                    .child(status_el),
            );

        let motor_pill = |id: &'static str,
                          title: gpui_kit::SharedString,
                          sub: gpui_kit::SharedString,
                          lit: bool,
                          heavy: bool,
                          cx: &mut Context<Self>| {
            let mut card = h_flex()
                .id(id)
                .px_2p5()
                .py_1p5()
                .gap_2()
                .items_center()
                .rounded(radius)
                .bg(if lit {
                    primary.opacity(0.16)
                } else {
                    bg.opacity(0.60)
                })
                .border_1()
                .border_color(if lit { primary } else { border })
                .when(can_rumble, |el| {
                    el.cursor_pointer().hover(move |s| {
                        s.bg(primary.opacity(0.10))
                            .border_color(primary.opacity(0.65))
                    })
                })
                .when(!can_rumble, |el| el.opacity(0.55))
                .child(
                    div()
                        .size(rems(1.75))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(if lit {
                            primary.opacity(0.24)
                        } else {
                            secondary.opacity(0.80)
                        })
                        .border_1()
                        .border_color(if lit { primary } else { border })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(if heavy {
                                IconName::Vibrate
                            } else {
                                IconName::Zap
                            })
                            .xsmall()
                            .text_color(if lit {
                                primary
                            } else {
                                muted_fg
                            }),
                        ),
                )
                .child(
                    v_flex()
                        .gap_0()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(if lit { primary } else { fg })
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono_font.clone())
                                .text_color(if lit { primary } else { muted_fg })
                                .child(if lit {
                                    t("settings.controller_map.cal.rumble_vibrating")
                                } else {
                                    sub
                                }),
                        ),
                );
            if can_rumble {
                card = card.on_click(cx.listener(move |this, _, _, cx| {
                    let preset = if heavy {
                        RumblePreset::Left
                    } else {
                        RumblePreset::Right
                    };
                    if this.calibrate.active_rumble_preset() == Some(preset) {
                        this.stop_rumble_test(cx);
                    } else if heavy {
                        this.trigger_rumble_test(
                            RumbleSpec {
                                side: RumbleSide::Left,
                                preset: RumblePreset::Left,
                                strong: 0.95,
                                weak: 0.0,
                                duration_ms: 450,
                                pattern: RumblePattern::Steady,
                            },
                            cx,
                        );
                    } else {
                        this.trigger_rumble_test(
                            RumbleSpec {
                                side: RumbleSide::Right,
                                preset: RumblePreset::Right,
                                strong: 0.0,
                                weak: 0.95,
                                duration_ms: 450,
                                pattern: RumblePattern::Steady,
                            },
                            cx,
                        );
                    }
                }));
            }
            card
        };

        let pattern_btn = |id: &'static str,
                           icon: IconName,
                           label: gpui_kit::SharedString,
                           spec: RumbleSpec,
                           cx: &mut Context<Self>| {
            let active = active_preset == Some(spec.preset);
            let mut btn = Button::new(id)
                .small()
                .rounded_full()
                .icon(icon)
                .label(label)
                .disabled(!can_rumble)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.calibrate.active_rumble_preset() == Some(spec.preset) {
                        this.stop_rumble_test(cx);
                    } else {
                        this.trigger_rumble_test(spec, cx);
                    }
                }));
            btn = if active { btn.primary() } else { btn.outline() };
            btn
        };

        let controls_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(motor_pill(
                        "cal-rumble-motor-left",
                        t("settings.controller_map.cal.rumble_left_grip"),
                        t("settings.controller_map.cal.rumble_heavy"),
                        left_lit,
                        true,
                        cx,
                    ))
                    .child(motor_pill(
                        "cal-rumble-motor-right",
                        t("settings.controller_map.cal.rumble_right_grip"),
                        t("settings.controller_map.cal.rumble_light"),
                        right_lit,
                        false,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(pattern_btn(
                        "cal-rumble-both",
                        IconName::Vibrate,
                        t("settings.controller_map.cal.rumble_both"),
                        RumbleSpec {
                            side: RumbleSide::Both,
                            preset: RumblePreset::Both,
                            strong: 0.90,
                            weak: 0.90,
                            duration_ms: 450,
                            pattern: RumblePattern::Steady,
                        },
                        cx,
                    ))
                    .child(pattern_btn(
                        "cal-rumble-burst",
                        IconName::Zap,
                        t("settings.controller_map.cal.rumble_burst"),
                        RumbleSpec {
                            side: RumbleSide::Both,
                            preset: RumblePreset::Burst,
                            strong: 0.90,
                            weak: 0.90,
                            duration_ms: 485,
                            pattern: RumblePattern::Burst,
                        },
                        cx,
                    ))
                    .child(pattern_btn(
                        "cal-rumble-pulse",
                        IconName::AudioWaveform,
                        t("settings.controller_map.cal.rumble_pulse"),
                        RumbleSpec {
                            side: RumbleSide::Both,
                            preset: RumblePreset::Pulse,
                            strong: 0.85,
                            weak: 0.85,
                            duration_ms: 650,
                            pattern: RumblePattern::Pulse,
                        },
                        cx,
                    ))
                    .child(pattern_btn(
                        "cal-rumble-alternate",
                        IconName::Radio,
                        t("settings.controller_map.cal.rumble_alternate"),
                        RumbleSpec {
                            side: RumbleSide::Both,
                            preset: RumblePreset::Alternate,
                            strong: 0.95,
                            weak: 0.95,
                            duration_ms: 795,
                            pattern: RumblePattern::Alternate,
                        },
                        cx,
                    ))
                    .child(pattern_btn(
                        "cal-rumble-heartbeat",
                        IconName::Heart,
                        t("settings.controller_map.cal.rumble_heartbeat"),
                        RumbleSpec {
                            side: RumbleSide::Both,
                            preset: RumblePreset::Heartbeat,
                            strong: 0.95,
                            weak: 0.95,
                            duration_ms: 740,
                            pattern: RumblePattern::Heartbeat,
                        },
                        cx,
                    )),
            );

        v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2p5()
            .gap_2()
            .rounded(radius_lg)
            .bg(bg.opacity(0.45))
            .border_1()
            .border_color(if is_vibrating {
                primary.opacity(0.75)
            } else {
                border
            })
            .child(header)
            .child(controls_row)
            .into_any_element()
    }
}
