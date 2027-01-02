//! "Test" tab of [`ButtonMapPanel`]: live stick circularity & rest drift,
//! analog triggers, 17-button live monitor, polling rate, and vibration tester.

mod dashboard;

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement as _, PathBuilder, Pixels, Point,
    Styled as _, Window, canvas, div, point, px, rems,
};
use irori_ui::gamepad::bindings::CALIBRATION_ORDER;
use irori_ui::gamepad::telemetry::{
    CIRCULARITY_SECTORS, SECTOR_MIN_RADIUS, button_bit, record_circularity_sector,
};
use irori_ui::gamepad::{self, ControllerInfo, LivePadSnapshot, PadButton, RumblePattern};
use irori_ui::theme::UiColors;

pub(super) const MIN_WING_REM: f32 = 11.5;
const MIN_CIRCULARITY_SECTORS: usize = 8;
const DRIFT_WARN_THRESHOLD: f32 = 0.04;
const DRIFT_MAX_REST_RADIUS: f32 = 0.25;
const DRIFT_SETTLE_TIME: Duration = Duration::from_millis(220);
const TRIGGER_SEGMENTS: usize = 16;
const RUMBLE_INTENSITIES: [u8; 3] = [35, 70, 100];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RumbleSide {
    Left,
    Right,
    Both,
}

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
    fn record(&mut self, pos: (f32, f32), now: Instant) {
        if (pos.0 - self.last_pos.0).hypot(pos.1 - self.last_pos.1) >= 0.015 {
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

    fn rest_drift(&self, live: (f32, f32), now: Instant) -> f32 {
        let r = live.0.hypot(live.1);
        let settled = self
            .last_moved_at
            .is_none_or(|t| now.saturating_duration_since(t) >= DRIFT_SETTLE_TIME);
        if r > 0.025 && r < DRIFT_MAX_REST_RADIUS && settled {
            r
        } else {
            0.0
        }
    }

    fn accuracy_pct(&self) -> Option<f32> {
        circularity_error_pct(&self.sectors).map(|err| (100.0 - err).clamp(0.0, 100.0))
    }
}

#[derive(Default)]
struct TriggerTracker {
    peak: f32,
    release: f32,
    pulled: bool,
}

impl TriggerTracker {
    fn record(&mut self, raw: f32) {
        let v = raw.clamp(0.0, 1.0);
        self.peak = self.peak.max(v);
        if v > 0.25 {
            self.pulled = true;
        }
        if !self.pulled || v < self.release {
            self.release = v;
        }
    }

    fn is_full_travel(&self) -> bool {
        self.peak >= 0.98 && self.release <= 0.03
    }
}

pub(super) struct CalibrateState {
    device: Option<ControllerInfo>,
    left_stick: StickTracker,
    right_stick: StickTracker,
    min_reset_epoch: u64,
    left_trigger: TriggerTracker,
    right_trigger: TriggerTracker,
    pub tested_mask: u32,
    rumble_motor: RumbleSide,
    rumble_pattern: RumblePattern,
    rumble_intensity_pct: u8,
    rumble_visual: Option<(RumbleSide, Instant)>,
}

impl Default for CalibrateState {
    fn default() -> Self {
        Self {
            device: None,
            left_stick: StickTracker::default(),
            right_stick: StickTracker::default(),
            min_reset_epoch: 0,
            left_trigger: TriggerTracker::default(),
            right_trigger: TriggerTracker::default(),
            tested_mask: 0,
            rumble_motor: RumbleSide::Both,
            rumble_pattern: RumblePattern::Steady,
            rumble_intensity_pct: 100,
            rumble_visual: None,
        }
    }
}

impl CalibrateState {
    pub(super) fn track_device(&mut self, pad: &ControllerInfo) {
        if self.device.as_ref().is_none_or(|old| !old.same_device(pad)) {
            self.reset_measurements();
            self.device = Some(pad.clone());
        }
    }

    pub fn reset_measurements(&mut self) {
        self.left_stick = StickTracker::default();
        self.right_stick = StickTracker::default();
        self.left_trigger = TriggerTracker::default();
        self.right_trigger = TriggerTracker::default();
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
        self.left_trigger
            .record(snap.button_level(PadButton::LeftTrigger));
        self.right_trigger
            .record(snap.button_level(PadButton::RightTrigger));
    }

    pub fn active_rumble(&self) -> Option<RumbleSide> {
        let (side, until) = self.rumble_visual?;
        (Instant::now() < until).then_some(side)
    }

    #[cfg(test)]
    pub fn left_accuracy_pct(&self) -> Option<f32> {
        self.left_stick.accuracy_pct()
    }

    #[cfg(test)]
    pub fn left_trigger_peak(&self) -> f32 {
        self.left_trigger.peak
    }

    pub fn triggers_full_travel(&self) -> bool {
        self.left_trigger.is_full_travel() && self.right_trigger.is_full_travel()
    }

    pub fn tested_count(&self) -> usize {
        CALIBRATION_ORDER
            .iter()
            .filter(|&&b| (self.tested_mask & button_bit(b)) != 0)
            .count()
    }
}

pub(super) fn circularity_error_pct(sectors: &[f32; CIRCULARITY_SECTORS]) -> Option<f32> {
    let (mut sum_sq, mut count) = (0.0f32, 0usize);
    for &r in sectors {
        if r >= SECTOR_MIN_RADIUS {
            sum_sq += (r - 1.0) * (r - 1.0);
            count += 1;
        }
    }
    (count >= MIN_CIRCULARITY_SECTORS).then(|| (sum_sq / count as f32).sqrt() * 100.0)
}

fn circle_points(cx: f32, cy: f32, radius: f32, steps: usize) -> Vec<Point<Pixels>> {
    (0..steps)
        .map(|i| {
            let a = (i as f32 / steps as f32) * TAU;
            point(px(cx + a.cos() * radius), px(cy + a.sin() * radius))
        })
        .collect()
}

fn paint_path(pb: PathBuilder, color: Hsla, window: &mut Window) {
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn render_stick_circularity_canvas(
    sectors: [f32; CIRCULARITY_SECTORS],
    stick: (f32, f32),
    drifting: bool,
    size_rem: f32,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mag = stick.0.hypot(stick.1);
    let (ring, grid, poly_fill, poly_stroke, line) = (
        c.muted.opacity(0.45),
        c.border.opacity(0.65),
        c.primary.opacity(0.24),
        c.primary.opacity(0.92),
        c.fg.opacity(0.70),
    );
    let dot_c = if drifting {
        c.warning
    } else if mag <= DRIFT_WARN_THRESHOLD {
        c.success
    } else {
        c.primary
    };

    div()
        .size(rems(size_rem))
        .flex_shrink_0()
        .relative()
        .rounded_full()
        .bg(c.bg.opacity(0.75))
        .border_1()
        .border_color(c.hairline)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let (w, h): (f32, f32) = (bounds.size.width.into(), bounds.size.height.into());
                    let (ox, oy): (f32, f32) = (bounds.origin.x.into(), bounds.origin.y.into());
                    let (cx_p, cy_p) = (ox + w * 0.5, oy + h * 0.5);
                    let unit_r = (w.min(h) * 0.5 - 4.0).max(16.0) * 0.71;
                    let span = unit_r * 1.30;
                    let seg = |a: (f32, f32), b: (f32, f32), width, col, w: &mut Window| {
                        let mut pb = PathBuilder::stroke(px(width));
                        pb.move_to(point(px(a.0), px(a.1)));
                        pb.line_to(point(px(b.0), px(b.1)));
                        paint_path(pb, col, w);
                    };
                    let poly = |mut pb: PathBuilder, pts: &[Point<Pixels>], col, w: &mut Window| {
                        pb.add_polygon(pts, true);
                        paint_path(pb, col, w);
                    };
                    seg((cx_p - span, cy_p), (cx_p + span, cy_p), 1.0, grid, window);
                    seg((cx_p, cy_p - span), (cx_p, cy_p + span), 1.0, grid, window);
                    let poly_pts: Vec<_> = sectors
                        .iter()
                        .enumerate()
                        .filter(|&(_, &r)| r >= SECTOR_MIN_RADIUS)
                        .map(|(i, &r)| {
                            let a = ((i as f32 + 0.5) / CIRCULARITY_SECTORS as f32) * TAU;
                            let dr = r.clamp(0.0, 1.42) * unit_r;
                            point(px(cx_p + a.cos() * dr), px(cy_p + a.sin() * dr))
                        })
                        .collect();
                    if poly_pts.len() >= 3 {
                        poly(PathBuilder::fill(), &poly_pts, poly_fill, window);
                        poly(PathBuilder::stroke(px(1.5)), &poly_pts, poly_stroke, window);
                    }
                    poly(
                        PathBuilder::stroke(px(1.25)).dash_array(&[px(3.0), px(3.0)]),
                        &circle_points(cx_p, cy_p, unit_r, 64),
                        ring,
                        window,
                    );
                    let (sx, sy) = (
                        cx_p + stick.0.clamp(-1.0, 1.0) * unit_r,
                        cy_p + stick.1.clamp(-1.0, 1.0) * unit_r,
                    );
                    seg((cx_p, cy_p), (sx, sy), 1.5, line, window);
                    poly(
                        PathBuilder::fill(),
                        &circle_points(sx, sy, 4.5, 16),
                        dot_c,
                        window,
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

impl super::ButtonMapPanel {
    pub(super) fn device_sample(pad: &ControllerInfo, cx: &App) -> LivePadSnapshot {
        gamepad::shared_config(cx)
            .and_then(|s| s.telemetry.for_controller(pad))
            .unwrap_or_default()
    }

    pub fn set_telemetry_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.telemetry_active == active {
            return;
        }
        self.telemetry_active = active;
        if active && self.mode == super::PanelMode::Test {
            self.calibrate
                .reset_with_epoch(gamepad::reset_telemetry(cx));
            self.acquire_calibration_guards(cx);
            if let Some(pad) = crate::controllers::active_controller(cx) {
                self.calibrate.track_device(&pad);
                self.calibrate.absorb(&Self::device_sample(&pad, cx));
            }
        } else {
            self.release_calibration_guards();
        }
        cx.notify();
    }

    fn acquire_calibration_guards(&mut self, cx: &mut Context<Self>) {
        if self.telemetry_guard.is_none() {
            self.telemetry_guard = gamepad::start_telemetry(cx);
        }
        if self.cal_capture.is_none() {
            self.cal_capture = Some(gamepad::capture_buttons_raw(cx, |_, _, _, _| {}));
        }
    }

    fn release_calibration_guards(&mut self) {
        self.telemetry_guard = None;
        self.cal_capture = None;
    }
}

#[cfg(test)]
mod tests;
