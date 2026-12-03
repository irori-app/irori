//! "Test" tab of [`ButtonMapPanel`]: cross-platform live controller
//! diagnostics (Linux, Windows, macOS).
//!
//! Includes the 72-sector (5°) raw high-rate stick circularity & rest drift
//! canvas (RMS accuracy), vertical trigger full-travel gauges (`Max pull` /
//! `At rest`), live 17-button + 4-axis monitor (`Live input`), hardware polling
//! rate (`Hz · ms`), and clickable 2-motor + 3-pattern vibration tester with
//! automatic stop.

mod dashboard;
mod stage_wing;

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement as _, PathBuilder, Styled as _, canvas, div,
    point, px, rems,
};
use irori_bigpicture::gamepad::bindings::CALIBRATION_ORDER;
use irori_bigpicture::gamepad::telemetry::{
    CIRCULARITY_SECTORS, SECTOR_MIN_RADIUS, button_bit, record_circularity_sector,
};
use irori_bigpicture::gamepad::{LivePadSnapshot, RumblePattern};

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

#[cfg(test)]
mod tests;
