//! Header badges, stick/trigger wings, button dock, and vibration tester for Test tab.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, rems,
};
use irori_ui::components::CapsuleBtnVariant as V;
use irori_ui::gamepad::bindings::CALIBRATION_ORDER;
use irori_ui::gamepad::telemetry::button_bit;
use irori_ui::gamepad::{
    self, ControllerInfo, ControllerKind, LivePadSnapshot, PadButton, RumbleCommand,
    RumblePattern as P,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use irori_ui::settings_widgets::{
    SegmentedOption, capsule_choice, group_panel, neutral_pill_tag, semantic_pill_tag,
};

use super::super::wizard::calibration_cap_label;
use super::super::{
    ButtonMapPanel, btn_ic, capsule_dropdown, col, dot, menu_choice, row, row_between, txt_xs,
    txt_xs_bold, wrap_row,
};

use super::*;

const RUMBLE_PATTERNS: &[(P, &str, u64)] = &[
    (P::Steady, "settings.controller_map.cal.rumble_steady", 450),
    (P::Burst, "settings.controller_map.cal.rumble_burst", 485),
    (P::Pulse, "settings.controller_map.cal.rumble_pulse", 650),
    (
        P::Alternate,
        "settings.controller_map.cal.rumble_alternate",
        795,
    ),
    (
        P::Heartbeat,
        "settings.controller_map.cal.rumble_heartbeat",
        740,
    ),
];

fn pattern_spec(pattern: P) -> (&'static str, u64) {
    RUMBLE_PATTERNS
        .iter()
        .find_map(|&(p, key, ms)| (p == pattern).then_some((key, ms)))
        .unwrap_or(("settings.controller_map.cal.rumble_steady", 450))
}

fn is_stereo_pattern(pattern: P) -> bool {
    matches!(pattern, P::Alternate | P::Heartbeat)
}

impl ButtonMapPanel {
    fn stop_rumble_test(&mut self, cx: &mut Context<Self>) {
        gamepad::trigger_rumble(RumbleCommand::stop(), cx);
        self.calibrate.rumble_visual = None;
        cx.notify();
    }

    fn run_selected_rumble(&mut self, cx: &mut Context<Self>) {
        let pattern = self.calibrate.rumble_pattern;
        let stereo = is_stereo_pattern(pattern);
        let side = if stereo {
            RumbleSide::Both
        } else {
            self.calibrate.rumble_motor
        };
        let (strong, weak) = match side {
            RumbleSide::Left => (0.95, 0.0),
            RumbleSide::Right => (0.0, 0.95),
            RumbleSide::Both if stereo => (0.95, 0.95),
            RumbleSide::Both => (0.90, 0.90),
        };
        let dur = Duration::from_millis(pattern_spec(pattern).1);
        let scale = f32::from(self.calibrate.rumble_intensity_pct.clamp(10, 100)) / 100.0;
        let Some(pad) = crate::controllers::active_controller(cx) else {
            return;
        };
        gamepad::trigger_rumble(
            RumbleCommand::with_pattern(strong * scale, weak * scale, dur, pattern)
                .for_controller(&pad),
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

    pub(in crate::controller_map) fn render_cal_header_badges(
        &self,
        snap: &LivePadSnapshot,
        has_pad: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !has_pad {
            return div().into_any_element();
        }
        let (c, mono, now) = (
            UiColors::of(cx),
            cx.theme().mono_font_family.clone(),
            Instant::now(),
        );
        let any_drift = self.calibrate.left_stick.rest_drift(snap.left_stick, now)
            > DRIFT_WARN_THRESHOLD
            || self.calibrate.right_stick.rest_drift(snap.right_stick, now) > DRIFT_WARN_THRESHOLD;
        let drift_tag = has_pad.then(|| {
            semantic_pill_tag(
                t(if any_drift {
                    "settings.controller_map.cal.drift_detected"
                } else {
                    "settings.controller_map.cal.centers_normally"
                }),
                if any_drift { c.warning } else { c.success },
                cx,
            )
        });
        let triggers_tag = (has_pad && self.calibrate.triggers_full_travel()).then(|| {
            semantic_pill_tag(
                t("settings.controller_map.cal.triggers_full_travel"),
                c.success,
                cx,
            )
        });
        let hz = snap.polling_hz;
        let val: SharedString = if hz == 0 {
            t("settings.controller_map.cal.polling_idle")
        } else {
            format!("{hz} Hz · {:.1} ms", 1000.0 / f32::from(hz)).into()
        };
        let polling = row()
            .gap_1p5()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(c.bg.opacity(0.6))
            .border_1()
            .border_color(if hz > 0 {
                c.success.opacity(0.45)
            } else {
                c.hairline
            })
            .when(hz > 0, |r| r.child(dot(0.375, c.success)))
            .child(txt_xs(t("settings.controller_map.cal.polling"), c.muted))
            .child(txt_xs_bold(val, if hz > 0 { c.fg } else { c.muted }).font_family(mono));

        wrap_row()
            .gap_1p5()
            .children(drift_tag)
            .children(triggers_tag)
            .child(polling)
            .into_any_element()
    }

    pub(in crate::controller_map) fn render_cal_stage_wing(
        &self,
        left: bool,
        snap: &LivePadSnapshot,
        shown: ControllerKind,
        wing_max_w: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (c, radius, mono) = (
            UiColors::of(cx),
            cx.theme().radius,
            cx.theme().mono_font_family.clone(),
        );
        let (t_btn, t_key, t_tr) = if left {
            (
                PadButton::LeftTrigger,
                "settings.controller_map.cal.left_trigger",
                &self.calibrate.left_trigger,
            )
        } else {
            (
                PadButton::RightTrigger,
                "settings.controller_map.cal.right_trigger",
                &self.calibrate.right_trigger,
            )
        };
        let (s_btn, s_key, s_xy, s_tr) = if left {
            (
                PadButton::LeftStickClick,
                "settings.controller_map.cal.sticks_left",
                snap.left_stick,
                &self.calibrate.left_stick,
            )
        } else {
            (
                PadButton::RightStickClick,
                "settings.controller_map.cal.sticks_right",
                snap.right_stick,
                &self.calibrate.right_stick,
            )
        };

        let t_stat = |key, pct: u32, vc| {
            row()
                .gap_1()
                .child(txt_xs(t(key), c.muted))
                .child(txt_xs_bold(format!("{pct}%"), vc).font_family(mono.clone()))
        };
        let s_stat = |key, val: SharedString, vc, m_on: bool| {
            row_between()
                .child(txt_xs(t(key), c.muted))
                .child(txt_xs_bold(val, vc).when(m_on, |d| d.font_family(mono.clone())))
        };

        let t_val = snap.button_level(t_btn);
        let (t_pct, pk, rel) = (
            (t_val * 100.0).round() as u32,
            (t_tr.peak * 100.0).round() as u32,
            (t_tr.release * 100.0).round() as u32,
        );
        let (t_act, lit) = (
            t_pct > 2,
            (t_val * TRIGGER_SEGMENTS as f32).round() as usize,
        );
        let bar = h_flex()
            .w_full()
            .h(rems(0.65))
            .p(rems(0.1))
            .gap(rems(0.1))
            .rounded_full()
            .bg(c.bg.opacity(0.8))
            .children((0..TRIGGER_SEGMENTS).map(|i| {
                div().flex_1().h_full().rounded_full().bg(if i < lit {
                    c.success
                } else {
                    c.secondary.opacity(0.85)
                })
            }));
        let trigger_box = v_flex()
            .w_full()
            .p_2p5()
            .gap_1p5()
            .rounded(radius)
            .bg(if t_act {
                c.success.opacity(0.10)
            } else {
                c.bg.opacity(0.5)
            })
            .child(
                row_between()
                    .gap_1p5()
                    .child(
                        row()
                            .gap_1p5()
                            .min_w_0()
                            .child(neutral_pill_tag(calibration_cap_label(t_btn, shown), cx))
                            .child(txt_xs_bold(t(t_key), c.fg).min_w_0().truncate()),
                    )
                    .child(
                        txt_xs_bold(
                            format!("{t_pct}%"),
                            if t_act { c.success_fg } else { c.muted },
                        )
                        .font_family(mono.clone()),
                    ),
            )
            .child(bar)
            .child(
                row_between()
                    .gap_2()
                    .child(t_stat(
                        "settings.controller_map.cal.triggers_peak",
                        pk,
                        if pk >= 98 { c.success_fg } else { c.fg },
                    ))
                    .child(t_stat(
                        "settings.controller_map.cal.triggers_release",
                        rel,
                        if rel > 3 { c.warn_fg } else { c.success_fg },
                    )),
            );

        let (drift, acc) = (s_tr.rest_drift(s_xy, Instant::now()), s_tr.accuracy_pct());
        let (s_act, drifting, dp) = (
            s_xy.0.hypot(s_xy.1) > DRIFT_WARN_THRESHOLD,
            drift > DRIFT_WARN_THRESHOLD,
            (drift * 100.0).round() as u32,
        );
        let d_txt = if drifting {
            format!("{dp}%").into()
        } else {
            t("settings.controller_map.cal.sticks_drift_none")
        };
        let a_txt = acc
            .map(|p| format!("{p:.1}%").into())
            .unwrap_or_else(|| t("settings.controller_map.cal.sticks_spin_prompt"));
        let a_c = match acc {
            Some(p) if p >= 88.0 => c.success_fg,
            Some(_) => c.warn_fg,
            None => c.muted,
        };
        let coord = if s_act {
            format!("{:+.2}, {:+.2}", s_xy.0, s_xy.1).into()
        } else {
            t("settings.controller_map.cal.raw_center")
        };
        let stick_box = v_flex()
            .w_full()
            .p_2p5()
            .gap_2()
            .items_center()
            .rounded(radius)
            .bg(if drifting {
                c.warning.opacity(0.09)
            } else {
                c.bg.opacity(0.5)
            })
            .child(
                row()
                    .gap_1p5()
                    .child(neutral_pill_tag(calibration_cap_label(s_btn, shown), cx))
                    .child(txt_xs_bold(t(s_key), c.fg)),
            )
            .child(txt_xs(coord, if s_act { c.fg } else { c.muted }).font_family(mono.clone()))
            .child(render_stick_circularity_canvas(
                s_tr.sectors,
                s_xy,
                drifting,
                (wing_max_w * 0.48).clamp(7.6, 11.4),
                cx,
            ))
            .child(
                v_flex()
                    .w_full()
                    .gap_0p5()
                    .child(s_stat(
                        "settings.controller_map.cal.sticks_circularity",
                        a_txt,
                        a_c,
                        acc.is_some(),
                    ))
                    .child(s_stat(
                        "settings.controller_map.cal.sticks_drift_label",
                        d_txt,
                        if drifting { c.warn_fg } else { c.success_fg },
                        dp > 2,
                    )),
            );

        v_flex()
            .debug_selector(move || format!("test-{}-panel", if left { "left" } else { "right" }))
            .flex_1()
            .min_w(rems(super::MIN_WING_REM))
            .max_w(rems(wing_max_w))
            .gap_2()
            .child(trigger_box)
            .child(stick_box)
            .into_any_element()
    }

    pub(in crate::controller_map) fn render_cal_buttons_dock(
        &self,
        snap: &LivePadSnapshot,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let (tested, total) = (self.calibrate.tested_count(), CALIBRATION_ORDER.len());
        let (ts, tots) = (tested.to_string(), total.to_string());
        let count_el = txt_xs_bold(
            t_args(
                "settings.controller_map.cal.buttons_tested",
                &[("tested", ts.as_str()), ("total", tots.as_str())],
            ),
            if tested == total { c.success } else { c.muted },
        )
        .font_family(mono);
        let reset_btn = btn_ic(
            "cal-reset-test",
            V::Outline,
            Size::XSmall,
            IconName::RotateCcw,
            Some(t("settings.controller_map.cal.reset_test")),
            cx.listener(|this, _, _, cx| {
                let epoch = gamepad::reset_telemetry(cx);
                this.calibrate.reset_with_epoch(epoch);
                cx.notify();
            }),
        );
        let header = row_between()
            .flex_wrap()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(txt_xs_bold(
                        t("settings.controller_map.overview.buttons_short"),
                        c.fg,
                    ))
                    .child(count_el),
            )
            .child(reset_btn);
        let chips = wrap_row()
            .w_full()
            .gap_1()
            .children(CALIBRATION_ORDER.into_iter().map(|btn| {
                let bit = button_bit(btn);
                let (bar_c, txt_c) = if (snap.pressed_mask & bit) != 0 {
                    (c.success, c.success)
                } else if (self.calibrate.tested_mask & bit) != 0 {
                    (c.success.opacity(0.4), c.fg)
                } else {
                    (c.secondary, c.muted)
                };
                v_flex()
                    .flex_1()
                    .min_w(rems(
                        if matches!(btn, PadButton::Select | PadButton::Start) {
                            3.7
                        } else {
                            2.15
                        },
                    ))
                    .gap_1()
                    .items_center()
                    .child(div().w_full().h(rems(0.24)).rounded_full().bg(bar_c))
                    .child(txt_xs(calibration_cap_label(btn, shown), txt_c).font_medium())
            }));

        col()
            .pt_2p5()
            .border_t_1()
            .border_color(c.hairline)
            .gap_2()
            .child(header)
            .child(chips)
            .into_any_element()
    }

    pub(in crate::controller_map) fn render_cal_dashboard(
        &self,
        snap: &LivePadSnapshot,
        primary_pad: Option<&ControllerInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let has_pad = primary_pad.is_some();
        let can_rumble =
            has_pad && (snap.rumble_supported || primary_pad.is_some_and(|p| p.rumble_supported));
        let is_vib = self.calibrate.active_rumble().is_some();
        let (cur_motor, cur_pattern, cur_int) = (
            self.calibrate.rumble_motor,
            self.calibrate.rumble_pattern,
            self.calibrate.rumble_intensity_pct,
        );
        let stereo = is_stereo_pattern(cur_pattern);

        let motor_picker = capsule_choice(
            [
                (
                    "cal-rumble-motor-left",
                    RumbleSide::Left,
                    "settings.controller_map.cal.rumble_left_grip",
                    Some("settings.controller_map.cal.rumble_heavy"),
                ),
                (
                    "cal-rumble-both",
                    RumbleSide::Both,
                    "settings.controller_map.cal.rumble_both",
                    None,
                ),
                (
                    "cal-rumble-motor-right",
                    RumbleSide::Right,
                    "settings.controller_map.cal.rumble_right_grip",
                    Some("settings.controller_map.cal.rumble_light"),
                ),
            ]
            .into_iter()
            .map(|(id, side, lbl, tip)| SegmentedOption {
                id: ElementId::Name(SharedString::new_static(id)),
                debug_id: id.into(),
                label: t(lbl),
                tooltip: tip.map(t),
                selected: if side == RumbleSide::Both {
                    stereo || cur_motor == side
                } else {
                    !stereo && cur_motor == side
                },
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.calibrate.rumble_motor = side;
                    cx.notify();
                })),
            }),
            !can_rumble || stereo,
            cx,
        );

        let view = cx.entity().downgrade();
        let pattern_dropdown = capsule_dropdown("cal-rumble-pattern", Size::XSmall)
            .disabled(!can_rumble)
            .label(t(pattern_spec(cur_pattern).0))
            .dropdown_menu(move |mut menu, _, _| {
                for &(pat, key, _) in RUMBLE_PATTERNS {
                    let view = view.clone();
                    menu = menu.item(menu_choice(t(key), pat == cur_pattern, move |cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.calibrate.rumble_pattern = pat;
                            if is_stereo_pattern(pat) {
                                this.calibrate.rumble_motor = RumbleSide::Both;
                            }
                            cx.notify();
                        });
                    }));
                }
                menu
            });

        let (a_id, a_var, a_ic, a_key) = if is_vib {
            (
                "cal-rumble-stop",
                V::Outline,
                IconName::Square,
                "settings.controller_map.cal.rumble_stop",
            )
        } else {
            (
                "cal-rumble-run",
                V::Primary,
                IconName::Vibrate,
                "settings.controller_map.overview.test_rumble",
            )
        };
        let mut test_action = btn_ic(
            a_id,
            a_var,
            Size::Small,
            a_ic,
            Some(t(a_key)),
            cx.listener(move |this, _, _, cx| {
                if is_vib {
                    this.stop_rumble_test(cx)
                } else {
                    this.run_selected_rumble(cx)
                }
            }),
        );
        test_action.disabled = !is_vib && !can_rumble;

        let int_tip = t("settings.controller_map.cal.rumble_intensity");
        let intensity_picker = capsule_choice(
            RUMBLE_INTENSITIES.into_iter().map(|pct| SegmentedOption {
                id: ElementId::Name(format!("cal-rumble-intensity-{pct}").into()),
                debug_id: format!("cal-rumble-intensity-{pct}"),
                label: format!("{pct}%").into(),
                tooltip: Some(int_tip.clone()),
                selected: cur_int == pct,
                on_click: Box::new(cx.listener(move |this, _, _, cx| {
                    this.calibrate.rumble_intensity_pct = pct;
                    cx.notify();
                })),
            }),
            !can_rumble,
            cx,
        );

        let status_tag = if is_vib {
            semantic_pill_tag(
                t("settings.controller_map.cal.rumble_vibrating"),
                c.primary,
                cx,
            )
        } else if can_rumble {
            semantic_pill_tag(
                t("settings.controller_map.cal.rumble_supported"),
                c.success,
                cx,
            )
        } else {
            neutral_pill_tag(
                t(if !has_pad {
                    "settings.controller_map.cal.no_pad"
                } else {
                    "settings.controller_map.cal.rumble_unsupported_tag"
                }),
                cx,
            )
        };

        let title = row()
            .gap_1p5()
            .child(Icon::new(IconName::Vibrate).xsmall().text_color(if is_vib {
                c.primary
            } else {
                c.muted
            }))
            .child(txt_xs_bold(
                t("settings.controller_map.cal.rumble_title"),
                c.fg,
            ));
        let left = wrap_row()
            .gap_2()
            .child(title)
            .child(motor_picker)
            .child(pattern_dropdown)
            .child(test_action);
        let right = wrap_row().gap_2().child(intensity_picker).child(status_tag);

        group_panel(cx)
            .min_w_0()
            .px_3p5()
            .py_2p5()
            .when(is_vib, |d| d.border_color(c.primary.opacity(0.65)))
            .child(row_between().flex_wrap().gap_2p5().child(left).child(right))
            .into_any_element()
    }
}
