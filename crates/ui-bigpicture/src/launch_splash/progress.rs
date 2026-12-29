//! Visual launch progress. No timer or progress value participates in the
//! handoff. The game takes the screen as soon as its window is ready.

use super::motion::{Scene, UI_IN};
use crate::{colors::Colors, tab_rail::bp_progress_bar};
use gpui_kit::{
    Div, ParentElement as _, Styled as _, div, linear_color_stop, linear_gradient, relative,
};
use irori_ui::style::{ICON_CONTRAST, legible_towards};

#[derive(Debug, PartialEq)]
struct Rail {
    fill: f32,
    tip_width: f32,
}

impl Rail {
    fn at(percent: Option<f32>, process_started: bool, scene: Scene) -> Self {
        if scene.reduced {
            // Only show a measured change with motion disabled.
            let measured = percent.filter(|p| !process_started && (0.0..=100.).contains(p));
            return Self {
                fill: measured.unwrap_or_default() / 100.,
                tip_width: 0.,
            };
        }

        // Let the empty track become visible first. Ease in with zero
        // initial velocity, then slow continuously for long launches. The
        // step percentage stays in the label: it can restart or reach 100%
        // before the process opens its window.
        let t = (scene.elapsed.as_secs_f32() - UI_IN.to).max(0.);
        let eased = t * (t / (t + 0.45));
        let fill = 0.97 * (eased / (eased + 1.85));
        Self {
            fill,
            tip_width: (fill * 0.45).min(0.11),
        }
    }
}

pub(super) fn rail(percent: Option<f32>, process_started: bool, scene: Scene, c: Colors) -> Div {
    let Rail { fill, tip_width } = Rail::at(percent, process_started, scene);
    let track = c.background.blend(c.foreground.opacity(0.14));
    let accent = |color| legible_towards(color, &[track], ICON_CONTRAST, c.foreground);
    let ember = accent(c.primary);
    let base = bp_progress_bar(fill, 0.26, ember, c).relative();
    if tip_width <= 0. {
        return base;
    }
    // Keep the light attached to the leading edge, inside the filled part.
    base.child(
        div()
            .absolute()
            .top_0()
            .left(relative(fill - tip_width))
            .w(relative(tip_width))
            .h_full()
            .rounded_full()
            .bg(linear_gradient(
                90.,
                linear_color_stop(ember, 0.),
                linear_color_stop(accent(c.yellow), 1.),
            )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(ms: u64) -> Scene {
        Scene::at(Duration::from_millis(ms), true, false)
    }

    #[test]
    fn an_immediate_process_still_starts_with_an_empty_visible_rail() {
        for started in [true, false] {
            for ms in [0, 90, 150] {
                assert_eq!(Rail::at(None, started, at(ms)).fill, 0., "at {ms} ms");
            }
            let entry = Rail::at(None, started, at(560)).fill;
            assert!(entry > 0. && entry < 0.15, "after the logo glides: {entry}");
        }
    }

    #[test]
    fn the_whole_launch_is_one_continuous_fill_across_status_changes() {
        let mut last = 0.;
        for ms in (0..=60_000).step_by(10) {
            let scene = at(ms);
            let rail = Rail::at(None, false, scene);
            assert_eq!(rail, Rail::at(Some(100.), false, scene));
            assert_eq!(rail, Rail::at(Some(0.), false, scene));
            assert_eq!(rail, Rail::at(None, true, scene));
            assert!((last..=last + 0.005).contains(&rail.fill), "jump at {ms}");
            assert!((0.0..=rail.fill).contains(&rail.tip_width));
            last = rail.fill;
        }
        assert!((0.18..0.30).contains(&Rail::at(None, true, at(1_000)).fill));
        for ms in [120_000, 600_000, 3_600_000] {
            let fill = Rail::at(None, true, at(ms)).fill;
            assert!(last < fill && fill < 1.);
            last = fill;
        }
    }

    #[test]
    fn a_temporary_window_neither_resets_the_bar_nor_requests_frames() {
        let inactive = Scene::at(Duration::from_millis(1_000), false, false);
        assert_eq!(inactive.fps, None);
        let covered = Rail::at(None, true, inactive);
        assert_eq!(covered, Rail::at(None, true, at(1_000)));
        assert!(Rail::at(None, true, at(1_500)).fill > covered.fill);
    }

    #[test]
    fn reduced_motion_only_shows_valid_progress_for_the_current_step() {
        for active in [true, false] {
            for ms in [0, 560, 4_000, 60_000] {
                let scene = Scene::at(Duration::from_millis(ms), active, true);
                assert_eq!(scene.fps, None);
                let empty = Rail {
                    fill: 0.,
                    tip_width: 0.,
                };
                assert_eq!(Rail::at(None, false, scene), empty);
                assert_eq!(Rail::at(Some(100.), true, scene), empty);
                for p in [f32::NAN, f32::INFINITY, -1., 101.] {
                    assert_eq!(Rail::at(Some(p), false, scene), empty);
                }
                for p in [0., 42., 100.] {
                    assert_eq!(
                        Rail::at(Some(p), false, scene),
                        Rail {
                            fill: p / 100.,
                            tip_width: 0.
                        }
                    );
                }
            }
        }
    }
}
