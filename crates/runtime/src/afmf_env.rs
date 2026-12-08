//! `afmf-linux` (`VK_LAYER_AFMF`) environment variable mapping for
//! [`AfmfSettings`].
//!
//! Emits the exact environment keys consumed by `libafmf-linux.so` so both
//! native Irori launches and composed Steam Launch Options stay identical.

use irori_core::AfmfSettings;

use crate::env::EnvMap;

/// Populate `env` with `afmf-linux` environment variables.
///
/// Always sets `AFMF_ENABLE=1` and emits only non-default overrides so composed
/// Steam Launch Options stay clean and readable.
pub fn apply_afmf_env(afmf: &AfmfSettings, env: &mut EnvMap) {
    env.insert("AFMF_ENABLE".into(), "1".into());

    match afmf.performance_mode.trim().to_ascii_lowercase().as_str() {
        "quality" => {
            env.insert("AFMF_PERFORMANCE_MODE".into(), "quality".into());
        }
        "performance" => {
            env.insert("AFMF_PERFORMANCE_MODE".into(), "performance".into());
        }
        _ => {}
    }

    match afmf.search_mode.trim().to_ascii_lowercase().as_str() {
        "standard" => {
            env.insert("AFMF_SEARCH_MODE".into(), "standard".into());
        }
        "high" => {
            env.insert("AFMF_SEARCH_MODE".into(), "high".into());
        }
        _ => {}
    }

    if afmf
        .fast_motion_response
        .trim()
        .eq_ignore_ascii_case("repeat")
    {
        env.insert("AFMF_FAST_MOTION_RESPONSE".into(), "repeat".into());
    }

    if !afmf.frame_pacing {
        env.insert("AFMF_PACING".into(), "0".into());
    }
    if afmf.gpu_governor {
        env.insert("AFMF_GOVERNOR".into(), "1".into());
    }

    if afmf.present_mode.trim().eq_ignore_ascii_case("keep") {
        env.insert("AFMF_PRESENT_MODE".into(), "keep".into());
    }

    if afmf.min_fps != 30 {
        let clamped = if afmf.min_fps == 0 {
            0
        } else {
            afmf.min_fps.clamp(1, 240)
        };
        env.insert("AFMF_MIN_FPS".into(), clamped.to_string());
    }

    if !afmf.hud_detect {
        env.insert("AFMF_HUD_DETECT".into(), "0".into());
    }
    if afmf.gamescope_compat {
        env.insert("AFMF_GAMESCOPE".into(), "1".into());
    }
    if afmf.direct_ingest {
        env.insert("AFMF_DIRECT_INGEST".into(), "1".into());
    }
    if afmf.direct_output {
        env.insert("AFMF_DIRECT_OUTPUT".into(), "1".into());
    }
    if afmf.async_compute {
        env.insert("AFMF_ASYNC".into(), "1".into());
    }
    if afmf.static_block_sad > 0 {
        env.insert(
            "AFMF_STATIC_BLOCK_SAD".into(),
            afmf.static_block_sad.min(512).to_string(),
        );
    }

    let log_level = afmf.log_level.trim().to_ascii_lowercase();
    if matches!(log_level.as_str(), "error" | "warn" | "info" | "debug") {
        env.insert("AFMF_LOG".into(), log_level);
    }

    if afmf.profiling_timers {
        env.insert("AFMF_PROFILE".into(), "1".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_afmf_only_emits_enable_flag() {
        let afmf = AfmfSettings {
            enabled: true,
            ..Default::default()
        };
        let mut env = EnvMap::new();
        apply_afmf_env(&afmf, &mut env);
        assert_eq!(env.len(), 1);
        assert_eq!(env["AFMF_ENABLE"], "1");
    }

    #[test]
    fn emits_all_non_default_afmf_variables() {
        let afmf = AfmfSettings {
            enabled: true,
            performance_mode: "performance".into(),
            search_mode: "high".into(),
            fast_motion_response: "repeat".into(),
            frame_pacing: false,
            gpu_governor: true,
            present_mode: "keep".into(),
            min_fps: 45,
            hud_detect: false,
            gamescope_compat: true,
            direct_ingest: true,
            direct_output: true,
            async_compute: true,
            static_block_sad: 64,
            log_level: "info".into(),
            profiling_timers: true,
        };
        let mut env = EnvMap::new();
        apply_afmf_env(&afmf, &mut env);
        assert_eq!(env["AFMF_ENABLE"], "1");
        assert_eq!(env["AFMF_PERFORMANCE_MODE"], "performance");
        assert_eq!(env["AFMF_SEARCH_MODE"], "high");
        assert_eq!(env["AFMF_FAST_MOTION_RESPONSE"], "repeat");
        assert_eq!(env["AFMF_PACING"], "0");
        assert_eq!(env["AFMF_GOVERNOR"], "1");
        assert_eq!(env["AFMF_PRESENT_MODE"], "keep");
        assert_eq!(env["AFMF_MIN_FPS"], "45");
        assert_eq!(env["AFMF_HUD_DETECT"], "0");
        assert_eq!(env["AFMF_GAMESCOPE"], "1");
        assert_eq!(env["AFMF_DIRECT_INGEST"], "1");
        assert_eq!(env["AFMF_DIRECT_OUTPUT"], "1");
        assert_eq!(env["AFMF_ASYNC"], "1");
        assert_eq!(env["AFMF_STATIC_BLOCK_SAD"], "64");
        assert_eq!(env["AFMF_LOG"], "info");
        assert_eq!(env["AFMF_PROFILE"], "1");
    }
}
