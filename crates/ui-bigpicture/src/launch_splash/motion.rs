//! One clock for the launch scene. Wall time continues when a helper takes
//! focus, but rendering stops. None of these durations gate the handoff.

use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub from: f32,
    pub to: f32,
}

pub const FADE_IN: Span = Span { from: 0., to: 0.18 };
pub const GLIDE: Span = Span {
    from: 0.052,
    to: 0.56,
};
pub const UI_IN: Span = Span {
    from: 0.035,
    to: 0.15,
};
pub const FADE_OUT: Duration = Duration::from_millis(180);
const CAMERA_END: f32 = 2.38;
const MAX_ZOOM: f32 = 0.02;

pub fn entry() -> Duration {
    Duration::from_millis(560)
}

pub fn progress(seconds: f32, span: Span) -> f32 {
    let k = ((seconds - span.from) / (span.to - span.from)).clamp(0., 1.);
    k * k * (3. - 2. * k)
}

fn out(seconds: f32, span: Span) -> f32 {
    let k = ((seconds - span.from) / (span.to - span.from)).clamp(0., 1.);
    1. - (1. - k).powi(3)
}

pub fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

#[derive(Clone, Copy)]
pub(super) struct Scene {
    pub alpha: f32,
    pub glide: f32,
    pub ui: f32,
    pub zoom: f32,
    pub elapsed: Duration,
    pub reduced: bool,
    pub fps: Option<f32>,
}

impl Scene {
    pub fn at(elapsed: Duration, active: bool, reduced: bool) -> Self {
        if !active || reduced {
            return Self {
                alpha: 1.,
                glide: 1.,
                ui: 1.,
                zoom: 0.,
                // A last repaint under a temporary launcher must not reset
                // the rail. No frame is scheduled while the view is inactive.
                elapsed: if reduced { Duration::ZERO } else { elapsed },
                reduced,
                fps: None,
            };
        }
        let seconds = elapsed.as_secs_f32();
        let fps = if elapsed < entry() {
            60.
        } else if seconds < CAMERA_END {
            24.
        } else {
            10.
        };
        Self {
            alpha: progress(seconds, FADE_IN),
            glide: out(seconds, GLIDE),
            ui: progress(seconds, UI_IN),
            zoom: MAX_ZOOM
                * out(
                    seconds,
                    Span {
                        from: 0.,
                        to: CAMERA_END,
                    },
                ),
            elapsed,
            reduced,
            fps: Some(fps),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_precedes_fast_native_launches() {
        let at = |ms| Scene::at(Duration::from_millis(ms), true, false);
        assert!(at(150).ui > 0.99 && at(150).alpha > 0.9);
        assert_eq!(at(560).glide, 1.);
        assert!(entry() <= Duration::from_millis(600));
        assert!(at(100).zoom < at(500).zoom);
        assert_eq!(at(2380).zoom, MAX_ZOOM);
        assert_eq!(at(60_000).zoom, MAX_ZOOM);
        assert!(at(560).fps < at(150).fps && at(2400).fps < at(560).fps);
    }

    #[test]
    fn no_hidden_or_reduced_motion_and_no_second_entry_after_a_helper() {
        for (active, reduced) in [(false, false), (true, true), (false, true)] {
            let still = Scene::at(Duration::from_millis(40), active, reduced);
            assert_eq!(still.fps, None);
            assert_eq!(
                (still.alpha, still.ui, still.glide, still.zoom),
                (1., 1., 1., 0.)
            );
        }
        let returned = Scene::at(Duration::from_secs(3), true, false);
        assert_eq!((returned.alpha, returned.ui, returned.glide), (1., 1., 1.));
    }
}
