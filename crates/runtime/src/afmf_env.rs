//! `afmf-linux` (`VK_LAYER_AFMF`) environment variable mapping for
//! [`AfmfSettings`].
//!
//! Emits the exact environment keys consumed by `libafmf-linux.so` so both
//! native Irori launches and composed Steam Launch Options stay identical.

use irori_settings_schema::AfmfSettings;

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
    if !afmf.gpu_governor {
        env.insert("AFMF_GOVERNOR".into(), "0".into());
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
    if !afmf.direct_ingest {
        env.insert("AFMF_DIRECT_INGEST".into(), "0".into());
    }
    if afmf.direct_output {
        env.insert("AFMF_DIRECT_OUTPUT".into(), "1".into());
    }
    if !afmf.async_compute {
        env.insert("AFMF_ASYNC".into(), "0".into());
    }
    if afmf.extra_images > 0 {
        env.insert(
            "AFMF_EXTRA_IMAGES".into(),
            afmf.extra_images.clamp(1, 8).to_string(),
        );
    }
    if afmf.static_block_sad != 128 {
        env.insert(
            "AFMF_STATIC_BLOCK_SAD".into(),
            afmf.static_block_sad.min(512).to_string(),
        );
    }

    if let Some(level) = normalize_afmf_log_level(&afmf.log_level) {
        env.insert("AFMF_LOG".into(), level.into());
    }

    if afmf.profiling_timers {
        env.insert("AFMF_PROFILE".into(), "1".into());
    }
}

/// Map both numeric (`"1".."3"`) and legacy string (`"warn" | "info" | "debug"`)
/// values to upstream `afmf-linux`'s integer `AFMF_LOG` levels (`0` is the
/// default errors-only level and is omitted).
fn normalize_afmf_log_level(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "warn" => Some("1"),
        "2" | "info" => Some("2"),
        "3" | "debug" => Some("3"),
        _ => None,
    }
}

#[cfg(test)]
#[path = "afmf_env_tests.rs"]
mod tests;
