//! Pure V2 motion pose engine for in-game achievement unlock toasts.
//!
//! Matches the exact `V2.html` / `v2.css` / `v2.js` keyframe timeline:
//! - `0..360 ms`: card enters from `+26 px`, `opacity 0 -> 1`, `scale 0.974 -> 1.0`,
//!   `cubic-bezier(0.2, 0.75, 0.22, 1.0)`
//! - `70..550 ms`: artwork pops `scale 0.72 -> 1.045 (at 67%) -> 1.0` with
//!   `1.32x` brightness peak
//! - `130..460 ms`: text section rises `+5 px -> 0` with `opacity 0 -> 1`
//! - `280..1888 ms` (rare only): 19 golden ember particles (`v2.js` exact trajectory)
//! - `350..1350 ms` (rare only): single pass of the `-26deg` skewed glint band
//! - `480..1030 ms`: bottom progress bar advances from previous fraction to current
//! - `3900 ms` (common) / `5700 ms` (rare): `240 ms` `ease-in` exit (`+14 px`, `opacity -> 0`)
//! - `+300 ms` after exit start (`4200 ms` / `6000 ms`): next queued unlock begins
//!
//! During the resting window (`1030..3900 ms` common, `1888..5700 ms` rare),
//! [`moving`] returns `false` so GPUI requests zero frames (0% idle CPU).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui_kit::{Image, ImageFormat};

const TROPHY_PATH: &str = "M6 3h12v6a6 6 0 01-12 0zM6 5H2q0 7 5 7m11-7h4q0 7-5 7m-5 3v5m-5 1h10";
const DIAMOND_PATH: &str = "M3 9l4-5h10l4 5-9 11zM3 9h18M10 4L8 9l4 11 4-11-2-5";

/// V2 color tokens for one rarity slot (`0` Common, `1` Rare/VeryRare, `2` UltraRare).
#[derive(Clone, Copy)]
pub struct V2Colors {
    pub accent_rgb: [u8; 3],
    pub accent_hex: &'static str,
    pub halo_rgb: [u8; 3],
    pub tint_rgba: [u8; 4],
}

/// Return V2 palette tokens for rarity slot `0` (Common), `1` (Rare), or `2` (UltraRare).
pub const fn v2_colors_for_slot(slot: usize) -> V2Colors {
    match slot {
        1 => V2Colors {
            accent_rgb: [255, 208, 123],
            accent_hex: "#FFD07B",
            halo_rgb: [255, 152, 30],
            tint_rgba: [0x1B, 0x15, 0x12, 0xF5],
        },
        2 => V2Colors {
            accent_rgb: [224, 184, 255],
            accent_hex: "#E0B8FF",
            halo_rgb: [168, 85, 247],
            tint_rgba: [0x18, 0x12, 0x22, 0xF5],
        },
        _ => V2Colors {
            accent_rgb: [137, 212, 255],
            accent_hex: "#89D4FF",
            halo_rgb: [42, 153, 255],
            tint_rgba: [0x10, 0x17, 0x21, 0xEE],
        },
    }
}

fn build_svg_icon(path: &str, color_hex: &str) -> Arc<Image> {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" \
         fill=\"none\" stroke=\"{color_hex}\" stroke-width=\"1.7\" stroke-linejoin=\"round\" \
         stroke-linecap=\"round\"><path d=\"{path}\"/></svg>"
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

/// Cached exact V2 `trofeu.svg` tinted for rarity slot `0..=2`.
pub fn trophy_svg_for_slot(slot: usize) -> Arc<Image> {
    static CACHE: [OnceLock<Arc<Image>>; 3] = [const { OnceLock::new() }; 3];
    let idx = slot.min(2);
    Arc::clone(
        CACHE[idx].get_or_init(|| build_svg_icon(TROPHY_PATH, v2_colors_for_slot(idx).accent_hex)),
    )
}

/// Cached exact V2 `diamante.svg` tinted for rarity slot `0..=2`.
pub fn diamond_svg_for_slot(slot: usize) -> Arc<Image> {
    static CACHE: [OnceLock<Arc<Image>>; 3] = [const { OnceLock::new() }; 3];
    let idx = slot.min(2);
    Arc::clone(
        CACHE[idx].get_or_init(|| build_svg_icon(DIAMOND_PATH, v2_colors_for_slot(idx).accent_hex)),
    )
}

/// Anti-aliased signed-distance coverage (`0.0..=1.0`) for a rounded rectangle.
pub fn rounded_rect_alpha(x: u32, y: u32, w: u32, h: u32, radius: f32) -> f32 {
    let (half_w, half_h) = (w as f32 * 0.5, h as f32 * 0.5);
    let qx = (x as f32 + 0.5 - half_w).abs() - (half_w - radius);
    let qy = (y as f32 + 0.5 - half_h).abs() - (half_h - radius);
    let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
    (0.5 - dist).clamp(0.0, 1.0)
}

const ENTER_MS: u64 = 360;
const ART_DELAY_MS: u64 = 70;
const ART_DUR_MS: u64 = 480;
const TEXT_DELAY_MS: u64 = 130;
const TEXT_DUR_MS: u64 = 330;
const SPARK_START_MS: u64 = 280;
const SPARK_STEP_MS: u64 = 26;
const SPARK_DUR_MS: u64 = 1_140;
/// Total number of rare ember particles (`v2.js`).
pub const SPARK_COUNT: usize = 19;
const SPARK_END_MS: u64 = SPARK_START_MS + (SPARK_COUNT as u64 - 1) * SPARK_STEP_MS + SPARK_DUR_MS;
const GLINT_DELAY_MS: u64 = 350;
const GLINT_DUR_MS: u64 = 1_000;
const TRACK_DELAY_MS: u64 = 480;
const TRACK_DUR_MS: u64 = 550;
const COMMON_ENTRY_END_MS: u64 = TRACK_DELAY_MS + TRACK_DUR_MS;
const COMMON_EXIT_START_MS: u64 = 3_900;
const RARE_EXIT_START_MS: u64 = 5_700;
const EXIT_DUR_MS: u64 = 240;
const NEXT_AFTER_EXIT_START_MS: u64 = 300;

/// Total slot duration before the next queued unlock enters.
pub fn toast_slot_duration(rare: bool) -> Duration {
    Duration::from_millis(exit_start_ms(rare) + NEXT_AFTER_EXIT_START_MS)
}

const fn exit_start_ms(rare: bool) -> u64 {
    if rare {
        RARE_EXIT_START_MS
    } else {
        COMMON_EXIT_START_MS
    }
}

const fn exit_end_ms(rare: bool) -> u64 {
    exit_start_ms(rare) + EXIT_DUR_MS
}

/// Visual pose of a V2 achievement toast at a point in its lifetime.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Whole-card opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Horizontal slide offset in logical px (`0.0` at rest; positive = toward outer edge).
    pub shift_x_px: f32,
    /// Card scale (`0.974..=1.0`).
    pub card_scale: f32,
    /// Artwork opacity (`0.0..=1.0`).
    pub art_opacity: f32,
    /// Artwork scale (`0.72..=1.045`).
    pub art_scale: f32,
    /// Extra white flash overlay opacity (`0.0..=0.32`) matching `filter: brightness(1.32)` at 67%.
    pub art_flash: f32,
    /// Text section opacity (`0.0..=1.0`).
    pub text_opacity: f32,
    /// Text section vertical reveal offset in logical px (`5.0 -> 0.0`).
    pub text_shift_y_px: f32,
    /// Progress track interpolation factor (`0.0` = previous fraction, `1.0` = current fraction).
    pub track_t: f32,
    /// Rare skewed glint progress (`0.0..=1.0` maps `-120%` to `+120%`), if active.
    pub glint_t: Option<f32>,
    /// Elapsed ms forwarded to [`spark_at`] for rare particles, if any ember is live.
    pub spark_elapsed_ms: Option<u64>,
}

impl Pose {
    /// Static resting pose used for Settings previews and `prefers-reduced-motion`.
    pub const RESTING: Self = Self {
        opacity: 1.0,
        shift_x_px: 0.0,
        card_scale: 1.0,
        art_opacity: 1.0,
        art_scale: 1.0,
        art_flash: 0.0,
        text_opacity: 1.0,
        text_shift_y_px: 0.0,
        track_t: 1.0,
        glint_t: None,
        spark_elapsed_ms: None,
    };
}

/// Position, scale, and opacity of one rare ember particle at `elapsed_ms`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spark {
    /// Horizontal displacement from origin (`left: 56px`, `top: 50%`) in logical px.
    pub dx_px: f32,
    /// Vertical displacement from origin in logical px.
    pub dy_px: f32,
    /// Scale factor (`1.0 -> 0.25`).
    pub scale: f32,
    /// Opacity (`0.0..=0.96`).
    pub alpha: f32,
}

/// Whether the toast needs another animation frame at `elapsed_ms`.
///
/// Returns `false` throughout the entire resting window (and at all times
/// under `reduce_motion`) so the overlay view stays at 0% idle CPU.
pub fn moving(elapsed_ms: u64, rare: bool, reduce_motion: bool) -> bool {
    if reduce_motion {
        return false;
    }
    let exit_start = exit_start_ms(rare);
    let exit_end = exit_end_ms(rare);
    if elapsed_ms >= exit_end {
        return false;
    }
    let entry_end = if rare {
        SPARK_END_MS
    } else {
        COMMON_ENTRY_END_MS
    };
    elapsed_ms < entry_end || elapsed_ms >= exit_start
}

/// Milliseconds until the exit animation begins when currently resting, or
/// `None` if already moving, finished, or under `reduce_motion`.
pub fn sleep_until_exit_ms(elapsed_ms: u64, rare: bool, reduce_motion: bool) -> Option<u64> {
    if reduce_motion || moving(elapsed_ms, rare, reduce_motion) {
        return None;
    }
    let exit_start = exit_start_ms(rare);
    (elapsed_ms < exit_start).then(|| exit_start.saturating_sub(elapsed_ms))
}

/// Compute the visual [`Pose`] at `elapsed_ms` after the card appeared.
pub fn pose_at(elapsed_ms: u64, rare: bool, reduce_motion: bool) -> Pose {
    let exit_start = exit_start_ms(rare);
    let exit_end = exit_end_ms(rare);
    if reduce_motion {
        return if elapsed_ms < exit_end {
            Pose::RESTING
        } else {
            Pose {
                opacity: 0.0,
                ..Pose::RESTING
            }
        };
    }

    if elapsed_ms >= exit_end {
        return Pose {
            opacity: 0.0,
            shift_x_px: 14.0,
            ..Pose::RESTING
        };
    }

    let (opacity, shift_x_px, card_scale) = if elapsed_ms < ENTER_MS {
        let t = (elapsed_ms as f32 / ENTER_MS as f32).clamp(0.0, 1.0);
        let e = cubic_bezier_v2_enter(t);
        (e.clamp(0.0, 1.0), 26.0 * (1.0 - e), 0.974 + 0.026 * e)
    } else if elapsed_ms >= exit_start {
        let t = ((elapsed_ms - exit_start) as f32 / EXIT_DUR_MS as f32).clamp(0.0, 1.0);
        let e = ease_in_quad(t);
        ((1.0 - e).clamp(0.0, 1.0), 14.0 * e, 1.0)
    } else {
        (1.0, 0.0, 1.0)
    };

    let (art_opacity, art_scale, art_flash) = if elapsed_ms < ART_DELAY_MS {
        (0.0, 0.72, 0.0)
    } else if elapsed_ms < ART_DELAY_MS + ART_DUR_MS {
        let t = ((elapsed_ms - ART_DELAY_MS) as f32 / ART_DUR_MS as f32).clamp(0.0, 1.0);
        if t < 0.67 {
            let u = ease_in_out(t / 0.67);
            (u, 0.72 + (1.045 - 0.72) * u, 0.32 * u)
        } else {
            let u = ease_in_out((t - 0.67) / 0.33);
            (1.0, 1.045 - (1.045 - 1.0) * u, 0.32 * (1.0 - u))
        }
    } else {
        (1.0, 1.0, 0.0)
    };

    let (text_opacity, text_shift_y_px) = if elapsed_ms < TEXT_DELAY_MS {
        (0.0, 5.0)
    } else if elapsed_ms < TEXT_DELAY_MS + TEXT_DUR_MS {
        let t = ((elapsed_ms - TEXT_DELAY_MS) as f32 / TEXT_DUR_MS as f32).clamp(0.0, 1.0);
        let e = ease_out_cubic(t);
        (e, 5.0 * (1.0 - e))
    } else {
        (1.0, 0.0)
    };

    let track_t = if elapsed_ms < TRACK_DELAY_MS {
        0.0
    } else if elapsed_ms < TRACK_DELAY_MS + TRACK_DUR_MS {
        let t = ((elapsed_ms - TRACK_DELAY_MS) as f32 / TRACK_DUR_MS as f32).clamp(0.0, 1.0);
        ease_out_cubic(t)
    } else {
        1.0
    };

    let glint_t = (rare && (GLINT_DELAY_MS..GLINT_DELAY_MS + GLINT_DUR_MS).contains(&elapsed_ms))
        .then(|| ((elapsed_ms - GLINT_DELAY_MS) as f32 / GLINT_DUR_MS as f32).clamp(0.0, 1.0));

    let spark_elapsed_ms =
        (rare && (SPARK_START_MS..SPARK_END_MS).contains(&elapsed_ms)).then_some(elapsed_ms);

    Pose {
        opacity,
        shift_x_px,
        card_scale,
        art_opacity,
        art_scale,
        art_flash,
        text_opacity,
        text_shift_y_px,
        track_t,
        glint_t,
        spark_elapsed_ms,
    }
}

/// Evaluate rare ember particle `index` (`0..19`) at `elapsed_ms`, using the
/// exact `v2.js` formula: `a = i * 2.4`, `d = 39 + (i % 8) * 5`,
/// `tx = cos(a) * d`, `ty = sin(a) * d - 22`, `wait = 280 + i * 26 ms`.
pub fn spark_at(index: usize, elapsed_ms: u64) -> Option<Spark> {
    if index >= SPARK_COUNT {
        return None;
    }
    let wait_ms = SPARK_START_MS + index as u64 * SPARK_STEP_MS;
    if elapsed_ms < wait_ms || elapsed_ms >= wait_ms + SPARK_DUR_MS {
        return None;
    }
    let t = ((elapsed_ms - wait_ms) as f32 / SPARK_DUR_MS as f32).clamp(0.0, 1.0);
    let eased = ease_out_quad(t);
    let angle = index as f32 * 2.4;
    let dist = (39 + (index % 8) * 5) as f32;
    let dx_px = angle.cos() * dist * eased;
    let dy_px = (angle.sin() * dist - 22.0) * eased;
    let alpha = if t < 0.20 {
        0.96 * (t / 0.20)
    } else {
        0.96 * (1.0 - (t - 0.20) / 0.80)
    };
    let scale = 1.0 - 0.75 * eased;
    Some(Spark {
        dx_px,
        dy_px,
        scale,
        alpha: alpha.clamp(0.0, 0.96),
    })
}

fn cubic_bezier_v2_enter(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (0.2_f32, 0.75_f32, 0.22_f32, 1.0_f32);
    let mut t = x;
    for _ in 0..5 {
        let bx = sample_bezier(x1, x2, t) - x;
        let dx = sample_bezier_deriv(x1, x2, t);
        if dx.abs() < 1e-5 {
            break;
        }
        t = (t - bx / dx).clamp(0.0, 1.0);
    }
    sample_bezier(y1, y2, t)
}

fn sample_bezier(p1: f32, p2: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

fn sample_bezier_deriv(p1: f32, p2: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * p1 + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

fn ease_out_quad(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv
}

fn ease_in_quad(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn ease_in_out(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        2.0 * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(2) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_window_requests_zero_frames_and_matches_v2_exit_timings() {
        assert!(moving(0, false, false));
        assert!(moving(500, false, false));
        assert!(!moving(COMMON_ENTRY_END_MS, false, false));
        assert!(!moving(2_200, false, false));
        assert_eq!(
            sleep_until_exit_ms(2_200, false, false),
            Some(COMMON_EXIT_START_MS - 2_200)
        );
        assert!(moving(COMMON_EXIT_START_MS, false, false));
        assert!(!moving(exit_end_ms(false), false, false));

        assert!(moving(1_800, true, false));
        assert!(!moving(SPARK_END_MS, true, false));
        assert_eq!(
            sleep_until_exit_ms(SPARK_END_MS, true, false),
            Some(RARE_EXIT_START_MS - SPARK_END_MS)
        );
        assert!(moving(RARE_EXIT_START_MS, true, false));
        assert!(!moving(exit_end_ms(true), true, false));

        assert_eq!(toast_slot_duration(false), Duration::from_millis(4_200));
        assert_eq!(toast_slot_duration(true), Duration::from_millis(6_000));
    }

    #[test]
    fn reduce_motion_stays_static_for_full_v2_duration() {
        for &ms in &[0_u64, 150, 2_200, 3_899] {
            assert_eq!(pose_at(ms, false, true), Pose::RESTING);
            assert!(!moving(ms, false, true));
        }
        assert_eq!(pose_at(exit_end_ms(false), false, true).opacity, 0.0);
        assert_eq!(pose_at(5_699, true, true), Pose::RESTING);
        assert_eq!(pose_at(exit_end_ms(true), true, true).opacity, 0.0);
    }

    #[test]
    fn rare_pose_activates_glint_and_19_embers_while_common_does_not() {
        let common = pose_at(600, false, false);
        assert!(common.glint_t.is_none());
        assert!(common.spark_elapsed_ms.is_none());

        let rare = pose_at(800, true, false);
        assert!(rare.glint_t.is_some());
        let elapsed = rare.spark_elapsed_ms.expect("rare sparks active at 800 ms");
        let active = (0..SPARK_COUNT)
            .filter_map(|i| spark_at(i, elapsed))
            .filter(|s| s.alpha > 0.0)
            .count();
        assert_eq!(active, SPARK_COUNT);
    }

    #[test]
    fn v2_sub_animations_follow_exact_keyframe_windows() {
        let at_0 = pose_at(0, false, false);
        assert_eq!(at_0.shift_x_px, 26.0);
        assert_eq!(at_0.art_opacity, 0.0);
        assert_eq!(at_0.text_opacity, 0.0);
        assert_eq!(at_0.track_t, 0.0);

        let art_peak = pose_at(392, false, false);
        assert!(art_peak.art_scale > 1.03);
        assert!(art_peak.art_flash > 0.25);

        assert_eq!(pose_at(2_200, false, false), Pose::RESTING);
        assert_eq!(pose_at(2_200, true, false), Pose::RESTING);
    }
}
