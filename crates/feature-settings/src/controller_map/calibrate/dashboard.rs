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
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
    div, rems,
};
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{
    self, ControllerInfo, ControllerKind, LivePadSnapshot, RumbleCommand, RumblePattern,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::widgets::{
    CAPSULE_RADIUS, SegmentedOption, capsule_choice, group_panel, neutral_pill_tag,
    semantic_pill_tag,
};

use super::super::ButtonMapPanel;
use super::super::wizard::calibration_cap_label;

use super::*;

fn pattern_label(pattern: RumblePattern) -> SharedString {
    t(match pattern {
        RumblePattern::Steady => "settings.controller_map.cal.rumble_steady",
        RumblePattern::Burst => "settings.controller_map.cal.rumble_burst",
        RumblePattern::Pulse => "settings.controller_map.cal.rumble_pulse",
        RumblePattern::Alternate => "settings.controller_map.cal.rumble_alternate",
        RumblePattern::Heartbeat => "settings.controller_map.cal.rumble_heartbeat",
    })
}

fn is_stereo_pattern(pattern: RumblePattern) -> bool {
    matches!(pattern, RumblePattern::Alternate | RumblePattern::Heartbeat)
}

fn pattern_duration_ms(pattern: RumblePattern) -> u64 {
    match pattern {
        RumblePattern::Steady => 450,
        RumblePattern::Burst => 485,
        RumblePattern::Pulse => 650,
        RumblePattern::Alternate => 795,
        RumblePattern::Heartbeat => 740,
    }
}

impl ButtonMapPanel {
    fn stop_rumble_test(&mut self, cx: &mut Context<Self>) {
        gamepad::trigger_rumble(RumbleCommand::stop(), cx);
        self.calibrate.rumble_visual = None;
        cx.notify();
    }

    fn run_selected_rumble(&mut self, cx: &mut Context<Self>) {
        let pattern = self.calibrate.rumble_pattern;
        let side = if is_stereo_pattern(pattern) {
            RumbleSide::Both
        } else {
            self.calibrate.rumble_motor
        };
        let (strong, weak) = match side {
            RumbleSide::Left => (0.95, 0.0),
            RumbleSide::Right => (0.0, 0.95),
            RumbleSide::Both => {
                if is_stereo_pattern(pattern) {
                    (0.95, 0.95)
                } else {
                    (0.90, 0.90)
                }
            }
        };
        let dur = Duration::from_millis(pattern_duration_ms(pattern));
        let scale = f32::from(self.calibrate.rumble_intensity_pct.clamp(10, 100)) / 100.0;
        gamepad::trigger_rumble(
            RumbleCommand::with_pattern(strong * scale, weak * scale, dur, pattern),
            cx,
        );
        self.calibrate.rumble_visual = Some((side, Instant::now() + dur));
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
        let (fg, muted_fg, primary, success, secondary, mono_font) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.success,
                theme.secondary,
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let tested = self.calibrate.tested_count();
        let total = CALIBRATION_ORDER.len();

        let tested_str = tested.to_string();
        let total_str = total.to_string();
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
                            .font_semibold()
                            .text_color(fg)
                            .child(t("settings.controller_map.overview.buttons_short")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .font_family(mono_font)
                            .text_color(if tested == total { success } else { muted_fg })
                            .child(t_args(
                                "settings.controller_map.cal.buttons_tested",
                                &[
                                    ("tested", tested_str.as_str()),
                                    ("total", total_str.as_str()),
                                ],
                            )),
                    ),
            )
            .child(
                Button::new("cal-reset-test")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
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
                        .child(div().w_full().h(rems(0.24)).rounded_full().bg(bar_color))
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
            .pt_2p5()
            .border_t_1()
            .border_color(border)
            .gap_2()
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
        let (fg, muted_fg, primary, success) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
                theme.success,
            )
        };

        let has_pad = primary_pad.is_some();
        let rumble_supported =
            snap.rumble_supported || primary_pad.is_some_and(|p| p.rumble_supported);
        let can_rumble = has_pad && rumble_supported;
        let is_vibrating = self.calibrate.active_rumble().is_some();
        let cur_motor = self.calibrate.rumble_motor;
        let cur_pattern = self.calibrate.rumble_pattern;
        let cur_intensity = self.calibrate.rumble_intensity_pct;

        let stereo_active = is_stereo_pattern(cur_pattern);
        let motor_picker = capsule_choice(
            [
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("cal-rumble-motor-left")),
                    debug_id: "cal-rumble-motor-left".into(),
                    label: t("settings.controller_map.cal.rumble_left_grip"),
                    tooltip: Some(t("settings.controller_map.cal.rumble_heavy")),
                    selected: !stereo_active && cur_motor == RumbleSide::Left,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.calibrate.rumble_motor = RumbleSide::Left;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("cal-rumble-both")),
                    debug_id: "cal-rumble-both".into(),
                    label: t("settings.controller_map.cal.rumble_both"),
                    tooltip: None,
                    selected: stereo_active || cur_motor == RumbleSide::Both,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.calibrate.rumble_motor = RumbleSide::Both;
                        cx.notify();
                    })),
                },
                SegmentedOption {
                    id: ElementId::Name(SharedString::new_static("cal-rumble-motor-right")),
                    debug_id: "cal-rumble-motor-right".into(),
                    label: t("settings.controller_map.cal.rumble_right_grip"),
                    tooltip: Some(t("settings.controller_map.cal.rumble_light")),
                    selected: !stereo_active && cur_motor == RumbleSide::Right,
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.calibrate.rumble_motor = RumbleSide::Right;
                        cx.notify();
                    })),
                },
            ],
            !can_rumble || stereo_active,
            cx,
        );

        let panel_view = cx.entity().downgrade();
        let pattern_dropdown = Button::new("cal-rumble-pattern")
            .outline()
            .xsmall()
            .rounded(CAPSULE_RADIUS)
            .disabled(!can_rumble)
            .dropdown_caret(true)
            .label(pattern_label(cur_pattern))
            .dropdown_menu(move |mut menu, _, _| {
                for pat in [
                    RumblePattern::Steady,
                    RumblePattern::Burst,
                    RumblePattern::Pulse,
                    RumblePattern::Alternate,
                    RumblePattern::Heartbeat,
                ] {
                    let view = panel_view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(pattern_label(pat))
                            .checked(pat == cur_pattern)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.calibrate.rumble_pattern = pat;
                                    if is_stereo_pattern(pat) {
                                        this.calibrate.rumble_motor = RumbleSide::Both;
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });

        let test_action = if is_vibrating {
            Button::new("cal-rumble-stop")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Square)
                .label(t("settings.controller_map.cal.rumble_stop"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.stop_rumble_test(cx);
                }))
        } else {
            Button::new("cal-rumble-run")
                .primary()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Vibrate)
                .label(t("settings.subtab.controller.test"))
                .disabled(!can_rumble)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.run_selected_rumble(cx);
                }))
        };

        let intensity_tip = t("settings.controller_map.cal.rumble_intensity");
        let intensity_picker = capsule_choice(
            RUMBLE_INTENSITIES.into_iter().map(|pct| SegmentedOption {
                id: ElementId::Name(format!("cal-rumble-intensity-{pct}").into()),
                debug_id: format!("cal-rumble-intensity-{pct}"),
                label: format!("{pct}%").into(),
                tooltip: Some(intensity_tip.clone()),
                selected: cur_intensity == pct,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.calibrate.rumble_intensity_pct = pct;
                    cx.notify();
                })),
            }),
            !can_rumble,
            cx,
        );

        let status_tag = if is_vibrating {
            semantic_pill_tag(
                t("settings.controller_map.cal.rumble_vibrating"),
                primary,
                cx,
            )
        } else if can_rumble {
            semantic_pill_tag(
                t("settings.controller_map.cal.rumble_supported"),
                success,
                cx,
            )
        } else {
            neutral_pill_tag(
                if !has_pad {
                    t("settings.controller_map.cal.no_pad")
                } else {
                    t("settings.controller_map.cal.rumble_unsupported_tag")
                },
                cx,
            )
        };

        group_panel(cx)
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .when(is_vibrating, |d| d.border_color(primary.opacity(0.65)))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        Icon::new(IconName::Vibrate).xsmall().text_color(
                                            if is_vibrating { primary } else { muted_fg },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(fg)
                                            .child(t("settings.controller_map.cal.rumble_title")),
                                    ),
                            )
                            .child(motor_picker)
                            .child(pattern_dropdown)
                            .child(test_action),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(intensity_picker)
                            .child(status_tag),
                    ),
            )
            .into_any_element()
    }
}
