//! Header telemetry badges and flanking stick/trigger wings for the tester tab.

//! "Test" tab of [`ButtonMapPanel`]: cross-platform live controller
//! diagnostics (Linux, Windows, macOS).
//!
//! Includes the 72-sector (5°) raw high-rate stick circularity & rest drift
//! canvas (RMS accuracy), vertical trigger full-travel gauges (`Max pull` /
//! `At rest`), live 17-button + 4-axis monitor (`Live input`), hardware polling
//! rate (`Hz · ms`), and clickable 2-motor + 3-pattern vibration tester with
//! automatic stop.

use std::time::Instant;

use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, rems};
use irori_bigpicture::gamepad::{ControllerKind, LivePadSnapshot, PadButton};
use irori_ui::i18n::t;
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_color;

use crate::widgets::{neutral_pill_tag, semantic_pill_tag};

use super::super::ButtonMapPanel;
use super::super::wizard::calibration_cap_label;

use super::*;

impl ButtonMapPanel {
    /// Header badges inside the Hero SVG stage when on Test: drift summary,
    /// full-range trigger check, and live hardware polling rate (`Hz · ms`).
    pub(in crate::controller_map) fn render_cal_header_badges(
        &self,
        snap: &LivePadSnapshot,
        has_pad: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, bg, success, warning, mono_font) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.background,
                theme.success,
                theme.warning,
                theme.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);

        let now = Instant::now();
        let left_drift = self.calibrate.left_stick.rest_drift(snap.left_stick, now);
        let right_drift = self.calibrate.right_stick.rest_drift(snap.right_stick, now);
        let any_drift = left_drift > DRIFT_WARN_THRESHOLD || right_drift > DRIFT_WARN_THRESHOLD;
        let drift_tag = if any_drift {
            semantic_pill_tag(t("settings.controller_map.cal.drift_detected"), warning, cx)
        } else {
            semantic_pill_tag(
                t("settings.controller_map.cal.centers_normally"),
                success,
                cx,
            )
        };
        let triggers_tag = self.calibrate.triggers_full_travel().then(|| {
            semantic_pill_tag(
                t("settings.controller_map.cal.triggers_full_travel"),
                success,
                cx,
            )
        });

        let hz = snap.polling_hz;
        let value_text = if !has_pad {
            t("settings.controller_map.cal.no_pad")
        } else if hz == 0 {
            t("settings.controller_map.cal.polling_idle")
        } else {
            let ms = 1000.0 / f32::from(hz);
            format!("{hz} Hz · {ms:.1} ms").into()
        };

        let polling_pill = h_flex()
            .gap_1p5()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(bg.opacity(0.6))
            .border_1()
            .border_color(if hz > 0 {
                success.opacity(0.45)
            } else {
                border
            })
            .when(hz > 0, |row| {
                row.child(div().size_1p5().rounded_full().bg(success))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child(t("settings.controller_map.cal.polling")),
            )
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .font_family(mono_font)
                    .text_color(if hz > 0 { fg } else { muted_fg })
                    .child(value_text),
            );

        h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(drift_tag)
            .children(triggers_tag)
            .child(polling_pill)
            .into_any_element()
    }

    /// Unified side wing flanking the Hero SVG on Test:
    /// left wing holds `LT` trigger travel + `LS` 72-sector RMS circularity & drift,
    /// right wing mirrors `RT` trigger travel + `RS` circularity & drift.
    pub(in crate::controller_map) fn render_cal_stage_wing(
        &self,
        left_side: bool,
        snap: &LivePadSnapshot,
        shown: ControllerKind,
        wing_max_w: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (fg, muted_fg, bg, success, warning, secondary, radius, mono_font) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.background,
                theme.success,
                theme.warning,
                theme.secondary,
                theme.radius,
                theme.mono_font_family.clone(),
            )
        };
        let success_fg = legible(success, &[bg, secondary], TEXT_CONTRAST, cx);
        let warning_fg = legible(warning, &[bg, secondary], TEXT_CONTRAST, cx);

        let now = Instant::now();
        let (
            trig_btn,
            trig_title,
            trig_val,
            trig_peak,
            trig_release,
            stick_btn,
            stick_title,
            stick_xy,
            sectors,
            drift,
            accuracy,
        ) = if left_side {
            (
                PadButton::LeftTrigger,
                t("settings.controller_map.cal.left_trigger"),
                snap.left_trigger.clamp(0.0, 1.0),
                self.calibrate.lt_peak,
                self.calibrate.lt_release,
                PadButton::LeftStickClick,
                t("settings.controller_map.cal.sticks_left"),
                snap.left_stick,
                self.calibrate.left_stick.sectors,
                self.calibrate.left_stick.rest_drift(snap.left_stick, now),
                self.calibrate.left_accuracy_pct(),
            )
        } else {
            (
                PadButton::RightTrigger,
                t("settings.controller_map.cal.right_trigger"),
                snap.right_trigger.clamp(0.0, 1.0),
                self.calibrate.rt_peak,
                self.calibrate.rt_release,
                PadButton::RightStickClick,
                t("settings.controller_map.cal.sticks_right"),
                snap.right_stick,
                self.calibrate.right_stick.sectors,
                self.calibrate.right_stick.rest_drift(snap.right_stick, now),
                self.calibrate.right_accuracy_pct(),
            )
        };

        // Compact 16-segment horizontal analog trigger travel gauge.
        let trig_cap = calibration_cap_label(trig_btn, shown);
        let trig_pct = (trig_val * 100.0).round() as u32;
        let peak_pct = (trig_peak * 100.0).round() as u32;
        let rel_pct = (trig_release * 100.0).round() as u32;
        let trig_active = trig_pct > 2;
        let stuck_at_rest = rel_pct > 3;
        let lit_segments = (trig_val * TRIGGER_SEGMENTS as f32).round() as usize;

        let trigger_bar = (0..TRIGGER_SEGMENTS).fold(
            h_flex()
                .w_full()
                .h(rems(0.65))
                .p(rems(0.1))
                .gap(rems(0.1))
                .rounded_full()
                .bg(bg.opacity(0.8)),
            |row, idx| {
                let is_lit = idx < lit_segments;
                row.child(div().flex_1().h_full().rounded_full().bg(if is_lit {
                    success
                } else {
                    secondary.opacity(0.85)
                }))
            },
        );

        let trigger_box = v_flex()
            .w_full()
            .p_2p5()
            .gap_1p5()
            .rounded(radius)
            .bg(if trig_active {
                success.opacity(0.10)
            } else {
                bg.opacity(0.5)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .min_w_0()
                            .child(neutral_pill_tag(trig_cap, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .truncate()
                                    .child(trig_title),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .font_family(mono_font.clone())
                            .text_color(if trig_active { success_fg } else { muted_fg })
                            .child(format!("{trig_pct}%")),
                    ),
            )
            .child(trigger_bar)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.cal.triggers_peak")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .font_family(mono_font.clone())
                                    .text_color(if peak_pct >= 98 { success_fg } else { fg })
                                    .child(format!("{peak_pct}%")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.cal.triggers_release")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .font_family(mono_font.clone())
                                    .text_color(if stuck_at_rest {
                                        warning_fg
                                    } else {
                                        success_fg
                                    })
                                    .child(format!("{rel_pct}%")),
                            ),
                    ),
            );

        // Compact 72-sector RMS stick circularity & rest drift box.
        let stick_cap = calibration_cap_label(stick_btn, shown);
        let live_mag = stick_xy.0.hypot(stick_xy.1);
        let stick_active = live_mag > DRIFT_WARN_THRESHOLD;
        let drifting = drift > DRIFT_WARN_THRESHOLD;
        let drift_pct = (drift * 100.0).round() as u32;
        let drift_text: gpui_kit::SharedString = if !drifting {
            t("settings.controller_map.cal.sticks_drift_none")
        } else {
            format!("{drift_pct}%").into()
        };
        let acc_text: gpui_kit::SharedString = match accuracy {
            Some(pct) => format!("{pct:.1}%").into(),
            None => t("settings.controller_map.cal.sticks_spin_prompt"),
        };
        let acc_color = match accuracy {
            Some(pct) if pct >= 88.0 => success_fg,
            Some(_) => warning_fg,
            None => muted_fg,
        };
        let coord_text: gpui_kit::SharedString = if !stick_active {
            t("settings.controller_map.cal.raw_center")
        } else {
            format!("{:+.2}, {:+.2}", stick_xy.0, stick_xy.1).into()
        };

        let stick_box = v_flex()
            .w_full()
            .p_2p5()
            .gap_2()
            .items_center()
            .rounded(radius)
            .bg(if drifting {
                warning.opacity(0.09)
            } else {
                bg.opacity(0.5)
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .min_w_0()
                            .child(neutral_pill_tag(stick_cap, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .truncate()
                                    .child(stick_title),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .when(stick_active, |d| d.font_family(mono_font.clone()))
                            .text_color(if stick_active { fg } else { muted_fg })
                            .child(coord_text),
                    ),
            )
            .child(render_stick_circularity_canvas(
                sectors,
                stick_xy,
                drifting,
                (wing_max_w * 0.48).clamp(7.6, 11.4),
                cx,
            ))
            .child(
                v_flex()
                    .w_full()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.cal.sticks_circularity")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .when(accuracy.is_some(), |d| d.font_family(mono_font.clone()))
                                    .text_color(acc_color)
                                    .child(acc_text),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t("settings.controller_map.cal.sticks_drift_label")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .when(drift_pct > 2, |d| d.font_family(mono_font.clone()))
                                    .text_color(if drifting { warning_fg } else { success_fg })
                                    .child(drift_text),
                            ),
                    ),
            );

        v_flex()
            .flex_1()
            .min_w(rems(11.5))
            .max_w(rems(wing_max_w))
            .gap_2()
            .child(trigger_box)
            .child(stick_box)
            .into_any_element()
    }
}
