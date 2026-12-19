//! The splash's timeline, in seconds from the Play press, as the mockup in
//! the issue (#753) plays it: the splash fades in over the page, the art
//! sharpens and brightens, the logo glides from the page header to its spot,
//! the status and the cancel prompt rise in, the art pushes in slowly, and
//! the bar sweeps while the game starts.
//!
//! Every step is a one-shot GPUI animation started when the splash first
//! renders, so nothing is scheduled once the entry is over except the
//! sweep, which runs only while the splash is up and is capped at
//! [`SWEEP_FPS`]. With reduced motion GPUI draws one-shot animations in
//! their end state; the push-in and the sweep check it themselves.

use std::time::Duration;

/// A span of the timeline, in seconds.
#[derive(Debug, Clone, Copy)]
pub(super) struct Span {
    pub from: f32,
    pub to: f32,
}

/// The splash fades in over the page.
pub(super) const FADE_IN: Span = Span { from: 0.0, to: 0.7 };
/// The art goes from blurred and dim to sharp.
pub(super) const SHARPEN: Span = Span {
    from: 0.35,
    to: 1.25,
};
/// The logo glides from the page header (or fades in, without one).
pub(super) const GLIDE: Span = Span { from: 0.4, to: 1.2 };
/// The status, the bar and the cancel prompt rise in.
pub(super) const UI_IN: Span = Span { from: 0.9, to: 1.5 };
/// The slow push-in on the art.
pub(super) const PUSH_IN: Span = Span {
    from: 0.35,
    to: 4.75,
};
/// How much larger the art ends up.
pub(super) const PUSH_IN_SCALE: f32 = 0.045;
/// How far the status and the prompt rise, in rem (10 px at 1 rem = 16 px).
pub(super) const RISE_REM: f32 = 0.625;
/// How dim the art starts, as the opacity of a black layer over it.
pub(super) const DIM_START: f32 = 0.3;
/// One pass of the bar's segment, and how often it redraws.
pub(super) const SWEEP: Duration = Duration::from_millis(1400);
pub(super) const SWEEP_FPS: f32 = 30.0;
/// The segment's width, as a share of the bar.
pub(super) const SWEEP_WIDTH: f32 = 0.38;
/// The fade when the splash leaves.
pub(crate) const FADE_OUT: Duration = Duration::from_millis(300);

/// Length of the entry, from the press to the last step that isn't the
/// push-in.
pub(super) fn entry() -> Duration {
    Duration::from_secs_f32(UI_IN.to)
}

pub(super) fn push_in() -> Duration {
    Duration::from_secs_f32(PUSH_IN.to)
}

/// Slow start, slow stop, as the mockup's CSS easing.
pub(super) fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// How far into `span` the timeline is at `seconds`, eased, 0 to 1.
pub(super) fn progress(seconds: f32, span: Span) -> f32 {
    ease((seconds - span.from) / (span.to - span.from))
}

/// `t` of an animation that lasts `total` as seconds on the timeline.
pub(super) fn at(t: f32, total: Duration) -> f32 {
    t * total.as_secs_f32()
}

pub(super) fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// The segment's left edge, as a share of the bar, `p` into a pass: it
/// enters from the left and leaves at the right.
pub(super) fn sweep_left(p: f32) -> f32 {
    lerp(-SWEEP_WIDTH, 1.0, ease(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_starts_and_ends_on_time() {
        for span in [FADE_IN, SHARPEN, GLIDE, UI_IN, PUSH_IN] {
            assert_eq!(progress(span.from - 0.1, span), 0.0);
            assert_eq!(progress(span.from, span), 0.0);
            assert!((progress((span.from + span.to) / 2.0, span) - 0.5).abs() < 1e-6);
            assert_eq!(progress(span.to, span), 1.0);
            assert_eq!(progress(span.to + 1.0, span), 1.0);
        }
    }

    #[test]
    fn the_entry_settles_before_the_push_in_ends() {
        for span in [FADE_IN, SHARPEN, GLIDE, UI_IN] {
            assert!(span.to <= entry().as_secs_f32(), "{span:?}");
        }
        assert!(entry() < push_in());
        assert_eq!(at(1.0, entry()), UI_IN.to);
    }

    #[test]
    fn the_segment_crosses_the_whole_bar() {
        assert_eq!(sweep_left(0.0), -SWEEP_WIDTH);
        assert_eq!(sweep_left(1.0), 1.0);
        assert!(sweep_left(0.25) < sweep_left(0.75));
    }
}
