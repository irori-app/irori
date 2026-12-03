//! "Test" tab of [`ButtonMapPanel`]: cross-platform live controller
//! diagnostics (Linux, Windows, macOS).
//!
//! Includes the 72-sector (5°) raw high-rate stick circularity & rest drift
//! canvas (RMS accuracy), vertical trigger full-travel gauges (`Max pull` /
//! `At rest`), live 17-button + 4-axis monitor (`Live input`), hardware polling
//! rate (`Hz · ms`), and clickable 2-motor + 3-pattern vibration tester with
//! automatic stop.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    PathBuilder, StatefulInteractiveElement as _, Styled as _, canvas, div, point, px, rems,
};
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::telemetry::{
    CIRCULARITY_SECTORS, SECTOR_MIN_RADIUS, button_bit, record_circularity_sector,
};
use irori_bigpicture::gamepad::{
    self, ControllerInfo, ControllerKind, LivePadSnapshot, PadButton, RumbleCommand, RumblePattern,
};
use irori_ui::i18n::t;

use super::ButtonMapPanel;
use super::wizard::calibration_cap_label;

const MIN_CIRCULARITY_SECTORS: usize = 8;
const DRIFT_WARN_THRESHOLD: f32 = 0.04;
const DRIFT_MAX_REST_RADIUS: f32 = 0.25;
const DRIFT_SETTLE_TIME: Duration = Duration::from_millis(220);
const TRIGGER_SEGMENTS: usize = 16;

/// Which grip motor(s) are currently highlighted during a live vibration test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RumbleSide {
    Left,
    Right,
    Both,
}

/// Active vibration test button / motor preset for highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RumblePreset {
    Left,
    Right,
    Both,
    Burst,
    Pulse,
    Alternate,
    Heartbeat,
}

const RUMBLE_INTENSITIES: [u8; 3] = [35, 70, 100];

#[derive(Clone, Copy)]
struct RumbleSpec {
    side: RumbleSide,
    preset: RumblePreset,
    strong: f32,
    weak: f32,
    duration_ms: u64,
    pattern: RumblePattern,
}

/// Tracks circularity and settled resting position for one analog stick.
struct StickTracker {
    sectors: [f32; CIRCULARITY_SECTORS],
    last_pos: (f32, f32),
    last_moved_at: Option<Instant>,
}

impl Default for StickTracker {
    fn default() -> Self {
        Self {
            sectors: [0.0; CIRCULARITY_SECTORS],
            last_pos: (0.0, 0.0),
            last_moved_at: None,
        }
    }
}

impl StickTracker {
    fn reset(&mut self) {
        self.sectors = [0.0; CIRCULARITY_SECTORS];
        self.last_pos = (0.0, 0.0);
        self.last_moved_at = None;
    }

    fn record(&mut self, pos: (f32, f32), now: Instant) {
        let delta = (pos.0 - self.last_pos.0).hypot(pos.1 - self.last_pos.1);
        if delta >= 0.015 {
            self.last_moved_at = Some(now);
        }
        self.last_pos = pos;
        record_circularity_sector(&mut self.sectors, pos);
    }

    fn merge_sectors(&mut self, incoming: &[f32; CIRCULARITY_SECTORS]) {
        for (dst, &src) in self.sectors.iter_mut().zip(incoming.iter()) {
            if src > *dst {
                *dst = src.min(1.45);
            }
        }
    }

    /// True resting drift magnitude (`0.0` when centered or actively moving).
    /// Only reports drift once the stick has settled motionless near center
    /// (`r < DRIFT_MAX_REST_RADIUS`) for at least `DRIFT_SETTLE_TIME`.
    fn rest_drift(&self, live: (f32, f32), now: Instant) -> f32 {
        let r = live.0.hypot(live.1);
        if r <= 0.025 || r >= DRIFT_MAX_REST_RADIUS {
            return 0.0;
        }
        let settled = self
            .last_moved_at
            .is_none_or(|t| now.saturating_duration_since(t) >= DRIFT_SETTLE_TIME);
        if settled { r } else { 0.0 }
    }
}

/// Live session telemetry accumulated while the user is on the Test tab.
pub(super) struct CalibrateState {
    left_stick: StickTracker,
    right_stick: StickTracker,
    min_reset_epoch: u64,
    pub lt_peak: f32,
    pub rt_peak: f32,
    pub lt_release: f32,
    pub rt_release: f32,
    pub lt_pulled: bool,
    pub rt_pulled: bool,
    pub tested_mask: u32,
    rumble_intensity_pct: u8,
    rumble_visual: Option<(RumbleSide, RumblePreset, Instant)>,
}

impl Default for CalibrateState {
    fn default() -> Self {
        Self {
            left_stick: StickTracker::default(),
            right_stick: StickTracker::default(),
            min_reset_epoch: 0,
            lt_peak: 0.0,
            rt_peak: 0.0,
            lt_release: 0.0,
            rt_release: 0.0,
            lt_pulled: false,
            rt_pulled: false,
            tested_mask: 0,
            rumble_intensity_pct: 100,
            rumble_visual: None,
        }
    }
}

impl CalibrateState {
    pub fn reset_measurements(&mut self) {
        self.left_stick.reset();
        self.right_stick.reset();
        self.lt_peak = 0.0;
        self.rt_peak = 0.0;
        self.lt_release = 0.0;
        self.rt_release = 0.0;
        self.lt_pulled = false;
        self.rt_pulled = false;
        self.tested_mask = 0;
    }

    pub fn reset_with_epoch(&mut self, epoch: u64) {
        self.min_reset_epoch = self.min_reset_epoch.max(epoch);
        self.reset_measurements();
    }

    pub fn absorb(&mut self, snap: &LivePadSnapshot) {
        let now = Instant::now();
        self.tested_mask |= snap.pressed_mask;
        self.left_stick.record(snap.left_stick, now);
        self.right_stick.record(snap.right_stick, now);
        if snap.reset_epoch >= self.min_reset_epoch {
            self.left_stick.merge_sectors(&snap.left_sectors);
            self.right_stick.merge_sectors(&snap.right_sectors);
        }

        let lt = snap.left_trigger.clamp(0.0, 1.0);
        if lt > self.lt_peak {
            self.lt_peak = lt;
        }
        if lt > 0.25 {
            self.lt_pulled = true;
        }
        if !self.lt_pulled || lt < self.lt_release {
            self.lt_release = lt;
        }

        let rt = snap.right_trigger.clamp(0.0, 1.0);
        if rt > self.rt_peak {
            self.rt_peak = rt;
        }
        if rt > 0.25 {
            self.rt_pulled = true;
        }
        if !self.rt_pulled || rt < self.rt_release {
            self.rt_release = rt;
        }
    }

    pub fn active_rumble(&self) -> Option<RumbleSide> {
        let (side, _, until) = self.rumble_visual?;
        (Instant::now() < until).then_some(side)
    }

    fn active_rumble_preset(&self) -> Option<RumblePreset> {
        let (_, preset, until) = self.rumble_visual?;
        (Instant::now() < until).then_some(preset)
    }

    pub fn left_accuracy_pct(&self) -> Option<f32> {
        circularity_error_pct(&self.left_stick.sectors).map(|err| (100.0 - err).clamp(0.0, 100.0))
    }

    pub fn right_accuracy_pct(&self) -> Option<f32> {
        circularity_error_pct(&self.right_stick.sectors).map(|err| (100.0 - err).clamp(0.0, 100.0))
    }

    pub fn triggers_full_travel(&self) -> bool {
        self.lt_peak >= 0.98
            && self.rt_peak >= 0.98
            && self.lt_release <= 0.03
            && self.rt_release <= 0.03
    }

    pub fn tested_count(&self) -> usize {
        CALIBRATION_ORDER
            .iter()
            .filter(|&&b| (self.tested_mask & button_bit(b)) != 0)
            .count()
    }
}

/// Root-mean-square (RMS) circularity error percentage across sampled `5°`
/// angular sectors (`sqrt(mean((r - 1.0)^2)) * 100`), matching standard web
/// gamepad circularity testers.
pub(super) fn circularity_error_pct(sectors: &[f32; CIRCULARITY_SECTORS]) -> Option<f32> {
    let mut sum_sq = 0.0f32;
    let mut count = 0usize;
    for &r in sectors {
        if r >= SECTOR_MIN_RADIUS {
            let diff = r - 1.0;
            sum_sq += diff * diff;
            count += 1;
        }
    }
    (count >= MIN_CIRCULARITY_SECTORS).then(|| (sum_sq / count as f32).sqrt() * 100.0)
}

#[derive(Clone, Copy)]
struct StickPlotColors {
    ring: Hsla,
    grid: Hsla,
    poly_fill: Hsla,
    poly_stroke: Hsla,
    dot: Hsla,
    line: Hsla,
    bg: Hsla,
}

/// Vector GPUI canvas showing the 72-sector (5°) circularity polygon, 100%
/// dashed reference circle, center crosshair, and live stick coordinate dot.
/// Scaled so full `sqrt(2)` (~1.414) square-gate diagonals render unclipped.
fn render_stick_circularity_canvas(
    sectors: [f32; CIRCULARITY_SECTORS],
    stick: (f32, f32),
    drifting: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mag = stick.0.hypot(stick.1);
    let colors = StickPlotColors {
        ring: theme.muted_foreground.opacity(0.45),
        grid: theme.border.opacity(0.65),
        poly_fill: theme.primary.opacity(0.24),
        poly_stroke: theme.primary.opacity(0.92),
        dot: if drifting {
            theme.warning
        } else if mag <= DRIFT_WARN_THRESHOLD {
            theme.success
        } else {
            theme.primary
        },
        line: theme.foreground.opacity(0.70),
        bg: theme.background.opacity(0.75),
    };

    div()
        .size(rems(7.6))
        .flex_shrink_0()
        .relative()
        .rounded_full()
        .bg(colors.bg)
        .border_1()
        .border_color(theme.border)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let w: f32 = bounds.size.width.into();
                    let h: f32 = bounds.size.height.into();
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    let cx_p = ox + w * 0.5;
                    let cy_p = oy + h * 0.5;
                    let unit_r = (w.min(h) * 0.5 - 4.0).max(16.0) * 0.71;

                    let circle_pts = |radius: f32, steps: usize| -> Vec<_> {
                        (0..steps)
                            .map(|i| {
                                let a = (i as f32 / steps as f32) * TAU;
                                point(px(cx_p + a.cos() * radius), px(cy_p + a.sin() * radius))
                            })
                            .collect()
                    };

                    // Crosshair guides.
                    let mut h_line = PathBuilder::stroke(px(1.0));
                    h_line.move_to(point(px(cx_p - unit_r * 1.30), px(cy_p)));
                    h_line.line_to(point(px(cx_p + unit_r * 1.30), px(cy_p)));
                    if let Ok(path) = h_line.build() {
                        window.paint_path(path, colors.grid);
                    }
                    let mut v_line = PathBuilder::stroke(px(1.0));
                    v_line.move_to(point(px(cx_p), px(cy_p - unit_r * 1.30)));
                    v_line.line_to(point(px(cx_p), px(cy_p + unit_r * 1.30)));
                    if let Ok(path) = v_line.build() {
                        window.paint_path(path, colors.grid);
                    }

                    // 72-sector (5°) circularity polygon once the user spins the stick.
                    // Unsampled bins are skipped so fast spins never spike back to (0, 0).
                    let mut poly_pts = Vec::with_capacity(CIRCULARITY_SECTORS);
                    for (i, &r) in sectors.iter().enumerate() {
                        if r < SECTOR_MIN_RADIUS {
                            continue;
                        }
                        let a = ((i as f32 + 0.5) / CIRCULARITY_SECTORS as f32) * TAU;
                        let draw_r = r.clamp(0.0, 1.42) * unit_r;
                        poly_pts.push(point(
                            px(cx_p + a.cos() * draw_r),
                            px(cy_p + a.sin() * draw_r),
                        ));
                    }
                    if poly_pts.len() >= 3 {
                        let mut fill_b = PathBuilder::fill();
                        fill_b.add_polygon(&poly_pts, true);
                        if let Ok(path) = fill_b.build() {
                            window.paint_path(path, colors.poly_fill);
                        }
                        let mut stroke_b = PathBuilder::stroke(px(1.5));
                        stroke_b.add_polygon(&poly_pts, true);
                        if let Ok(path) = stroke_b.build() {
                            window.paint_path(path, colors.poly_stroke);
                        }
                    }

                    // 100% dashed reference circle.
                    let ref_pts = circle_pts(unit_r, 64);
                    let mut ref_b = PathBuilder::stroke(px(1.25)).dash_array(&[px(3.0), px(3.0)]);
                    ref_b.add_polygon(&ref_pts, true);
                    if let Ok(path) = ref_b.build() {
                        window.paint_path(path, colors.ring);
                    }

                    // Vector from center to current stick coordinate + live dot.
                    let sx = cx_p + stick.0.clamp(-1.0, 1.0) * unit_r;
                    let sy = cy_p + stick.1.clamp(-1.0, 1.0) * unit_r;
                    let mut vec_b = PathBuilder::stroke(px(1.5));
                    vec_b.move_to(point(px(cx_p), px(cy_p)));
                    vec_b.line_to(point(px(sx), px(sy)));
                    if let Ok(path) = vec_b.build() {
                        window.paint_path(path, colors.line);
                    }

                    let dot_pts: Vec<_> = (0..16)
                        .map(|i| {
                            let a = (i as f32 / 16.0) * TAU;
                            point(px(sx + a.cos() * 4.5), px(sy + a.sin() * 4.5))
                        })
                        .collect();
                    let mut dot_b = PathBuilder::fill();
                    dot_b.add_polygon(&dot_pts, true);
                    if let Ok(path) = dot_b.build() {
                        window.paint_path(path, colors.dot);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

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

    /// Header badges inside the Hero SVG stage when on Test: drift summary,
    /// full-range trigger check, and live hardware polling rate (`Hz · ms`).
    pub(super) fn render_cal_header_badges(
        &self,
        snap: &LivePadSnapshot,
        has_pad: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted_fg, border, bg, success, mono_font) = (
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.success,
            theme.mono_font_family.clone(),
        );

        let now = Instant::now();
        let left_drift = self.calibrate.left_stick.rest_drift(snap.left_stick, now);
        let right_drift = self.calibrate.right_stick.rest_drift(snap.right_stick, now);
        let any_drift = left_drift > DRIFT_WARN_THRESHOLD || right_drift > DRIFT_WARN_THRESHOLD;
        let drift_tag = if any_drift {
            Tag::warning()
                .xsmall()
                .outline()
                .child(t("settings.controller_map.cal.drift_detected"))
        } else {
            Tag::success()
                .xsmall()
                .outline()
                .child(t("settings.controller_map.cal.centers_normally"))
        };
        let triggers_tag = self.calibrate.triggers_full_travel().then(|| {
            Tag::success()
                .xsmall()
                .outline()
                .child(t("settings.controller_map.cal.triggers_full_travel"))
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
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .bg(bg.opacity(0.75))
            .border_1()
            .border_color(if hz > 0 {
                success.opacity(0.55)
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
    pub(super) fn render_cal_stage_wing(
        &self,
        left_side: bool,
        snap: &LivePadSnapshot,
        shown: ControllerKind,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted_fg, border, bg, success, warning, secondary, radius, mono_font) = (
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.background,
            theme.success,
            theme.warning,
            theme.secondary,
            theme.radius,
            theme.mono_font_family.clone(),
        );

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
                .h(px(12.0))
                .p(px(2.0))
                .gap(px(2.0))
                .rounded(radius)
                .bg(bg.opacity(0.85))
                .border_1()
                .border_color(if trig_active {
                    success.opacity(0.70)
                } else {
                    border
                }),
            |row, idx| {
                let is_lit = idx < lit_segments;
                row.child(div().flex_1().h_full().rounded(px(1.5)).bg(if is_lit {
                    success
                } else {
                    secondary.opacity(0.95)
                }))
            },
        );

        let trigger_box = v_flex()
            .w_full()
            .p_2()
            .gap_1p5()
            .rounded(radius)
            .bg(if trig_active {
                success.opacity(0.08)
            } else {
                bg.opacity(0.55)
            })
            .border_1()
            .border_color(if trig_active {
                success.opacity(0.60)
            } else {
                border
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
                            .child(Tag::secondary().xsmall().outline().child(trig_cap))
                            .child(
                                div()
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
                            .text_color(if trig_active { success } else { muted_fg })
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
                                    .text_color(if peak_pct >= 98 { success } else { fg })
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
                                    .text_color(if stuck_at_rest { warning } else { success })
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
            Some(pct) if pct >= 88.0 => success,
            Some(_) => warning,
            None => muted_fg,
        };
        let coord_text: gpui_kit::SharedString = if !stick_active {
            t("settings.controller_map.cal.raw_center")
        } else {
            format!("{:+.2}, {:+.2}", stick_xy.0, stick_xy.1).into()
        };

        let stick_box = v_flex()
            .w_full()
            .p_2()
            .gap_2()
            .items_center()
            .rounded(radius)
            .bg(if drifting {
                warning.opacity(0.07)
            } else {
                bg.opacity(0.55)
            })
            .border_1()
            .border_color(if drifting {
                warning.opacity(0.55)
            } else {
                border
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
                            .child(Tag::secondary().xsmall().outline().child(stick_cap))
                            .child(
                                div()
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
                sectors, stick_xy, drifting, cx,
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
                                    .text_color(if drifting { warning } else { success })
                                    .child(drift_text),
                            ),
                    ),
            );

        v_flex()
            .flex_1()
            .min_w(rems(11.5))
            .max_w(rems(15.5))
            .gap_2()
            .child(trigger_box)
            .child(stick_box)
            .into_any_element()
    }

    /// Footer inside the Hero SVG card on Test: 17-button live tested strip + Clear test button.
    pub(super) fn render_cal_buttons_dock(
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
    pub(super) fn render_cal_dashboard(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spinning_stick_through_midrange_does_not_flag_false_rest_drift() {
        let mut tracker = StickTracker::default();
        let t0 = Instant::now();
        // Move stick out to the edge through 0.33 and return cleanly to center.
        tracker.record((0.0, 0.0), t0);
        tracker.record((0.33, 0.0), t0 + Duration::from_millis(16));
        tracker.record((1.0, 0.0), t0 + Duration::from_millis(32));
        tracker.record((0.32, 0.0), t0 + Duration::from_millis(48));
        tracker.record((0.0, 0.0), t0 + Duration::from_millis(64));

        // Centered stick has zero rest drift.
        assert_eq!(
            tracker.rest_drift((0.0, 0.0), t0 + Duration::from_millis(400)),
            0.0
        );

        // Actively moving through 0.12 does not flag drift before settling.
        tracker.record((0.12, 0.0), t0 + Duration::from_millis(420));
        assert_eq!(
            tracker.rest_drift((0.12, 0.0), t0 + Duration::from_millis(450)),
            0.0
        );

        // Staying stuck at 0.12 past the settle window flags real rest drift.
        let drift = tracker.rest_drift((0.12, 0.0), t0 + Duration::from_millis(700));
        assert!((drift - 0.12).abs() < 1e-4, "expected 0.12, got {drift}");
    }

    #[test]
    fn accuracy_converts_rms_circularity_error_to_intuitive_score() {
        let mut state = CalibrateState::default();
        let now = Instant::now();
        // Perfect unit circle across all 72 sectors -> 100.0% accuracy.
        for i in 0..CIRCULARITY_SECTORS {
            let a = (i as f32 / CIRCULARITY_SECTORS as f32) * TAU;
            state.left_stick.record((a.cos(), a.sin()), now);
        }
        let acc = state.left_accuracy_pct().expect("sampled sectors");
        assert!((acc - 100.0).abs() < 0.2, "expected ~100%, got {acc}");

        // Uniform 5% overshoot across all sectors -> 95.0% RMS accuracy.
        let mut overshoot = CalibrateState::default();
        for i in 0..CIRCULARITY_SECTORS {
            let a = (i as f32 / CIRCULARITY_SECTORS as f32) * TAU;
            overshoot
                .left_stick
                .record((a.cos() * 1.05, a.sin() * 1.05), now);
        }
        let acc_over = overshoot.left_accuracy_pct().expect("sampled sectors");
        assert!(
            (acc_over - 95.0).abs() < 0.2,
            "expected ~95%, got {acc_over}"
        );

        // RMS penalizes sharp corner spikes more than mean absolute error:
        // half sectors at 1.00 and half at 1.20 -> mean abs = 10%, RMS = sqrt(0.5 * 0.04) = 14.14%.
        let mut spiky = [1.0f32; CIRCULARITY_SECTORS];
        for r in spiky.iter_mut().step_by(2) {
            *r = 1.20;
        }
        let rms_err = circularity_error_pct(&spiky).expect("rms error");
        assert!(
            (rms_err - 14.14).abs() < 0.1,
            "expected ~14.14% RMS error, got {rms_err}"
        );
    }

    #[test]
    fn reset_with_epoch_ignores_stale_in_flight_sector_peaks() {
        let mut state = CalibrateState::default();
        state.reset_with_epoch(2);

        let mut stale = LivePadSnapshot {
            reset_epoch: 1,
            ..LivePadSnapshot::default()
        };
        stale.left_sectors.fill(1.1);
        state.absorb(&stale);
        assert!(
            state.left_accuracy_pct().is_none(),
            "stale pre-reset sectors must be ignored"
        );

        let mut fresh = LivePadSnapshot {
            reset_epoch: 2,
            ..LivePadSnapshot::default()
        };
        fresh.left_sectors.fill(1.0);
        state.absorb(&fresh);
        let acc = state.left_accuracy_pct().expect("fresh sectors merged");
        assert!((acc - 100.0).abs() < 0.1, "expected 100%, got {acc}");
    }
}
