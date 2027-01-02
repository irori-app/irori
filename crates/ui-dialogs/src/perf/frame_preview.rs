//! Illustrative frame cadence for the desktop, Big Screen and the in-game drawer.
//! Preview inputs never change launch settings or a session's frame limiter.

use super::perf_domain::{FrameGenMethod, active_frame_gen_method};
use irori_settings_schema::{AfmfSettings, LsfgSettings};

#[derive(Debug, Clone, Copy)]
pub struct FramePreview {
    pub multiplier: u32,
    pub adaptive: bool,
    pub output: u32,
}

impl FramePreview {
    pub fn new(
        lsfg: &LsfgSettings,
        afmf: &AfmfSettings,
        smooth_motion: bool,
        base: u32,
        hz: Option<u32>,
    ) -> Self {
        let method = active_frame_gen_method(lsfg, afmf, smooth_motion);
        let adaptive = method == FrameGenMethod::Mako && lsfg.adaptive_mode;
        let multiplier = match method {
            FrameGenMethod::Mako if adaptive => lsfg.adaptive_max_multiplier.clamp(2, 5),
            FrameGenMethod::Mako => lsfg.multiplier.clamp(2, 5),
            FrameGenMethod::LsfgVk => lsfg.multiplier.clamp(2, 20),
            FrameGenMethod::Afmf | FrameGenMethod::SmoothMotion => 2,
            FrameGenMethod::Off => 1,
        }
        .into();
        let cap = if adaptive && !lsfg.adaptive_target_refresh_rate && lsfg.target_fps > 0 {
            let target = u32::from(lsfg.target_fps.clamp(30, 480));
            Some(hz.map_or(target, |rate| rate.min(target)))
        } else {
            hz
        };
        Self {
            multiplier,
            adaptive,
            output: preview_rate(base, multiplier, cap),
        }
    }
}

pub fn rendered_frame(index: u32, base: u32, output: u32) -> bool {
    output <= base || index.saturating_mul(base) % output < base
}

#[test]
fn preview_bars_respect_capped_output() {
    for (base, output, count) in [(60, 120, 12), (60, 90, 16), (90, 60, 24), (60, 60, 24)] {
        assert_eq!(
            (0..24).filter(|&n| rendered_frame(n, base, output)).count(),
            count
        );
    }
}

fn preview_rate(base: u32, mult: u32, hz: Option<u32>) -> u32 {
    base.saturating_mul(mult).min(hz.unwrap_or(u32::MAX))
}

#[test]
fn simulation_tracks_the_monitor_without_writing_a_cap() {
    assert_eq!(preview_rate(60, 2, Some(180)), 120);
    assert_eq!(preview_rate(60, 2, Some(75)), 75);
    assert_eq!(preview_rate(45, 3, None), 135);
}

#[test]
fn adaptive_generation_respects_the_target_refresh_and_maximum() {
    let mut lsfg = LsfgSettings {
        enabled: true,
        layer: irori_settings_schema::LAYER_MAKO.into(),
        adaptive_mode: true,
        adaptive_max_multiplier: 4,
        target_fps: 100,
        ..Default::default()
    };
    let afmf = AfmfSettings::default();
    let preview = |s: &LsfgSettings, hz| FramePreview::new(s, &afmf, false, 30, hz);
    assert_eq!(preview(&lsfg, Some(144)).output, 100);
    assert_eq!(preview(&lsfg, Some(75)).output, 75);
    assert_eq!(preview(&lsfg, None).output, 100);
    lsfg.adaptive_target_refresh_rate = true;
    assert_eq!(preview(&lsfg, Some(144)).output, 120);
    lsfg.enabled = false;
    assert_eq!(preview(&lsfg, None).output, 30);
}
