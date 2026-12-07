//! MAKO Renderer environment variable mapping for [`LsfgSettings`].
//!
//! Emits the exact environment keys consumed by `libmako-render.so` so both
//! native Irori launches and composed Steam Launch Options stay identical.

use irori_core::LsfgSettings;

use crate::env::EnvMap;

/// Valid MAKO spatial scaling methods (`MAKO_SCALING_METHOD`).
pub const MAKO_SCALING_METHODS: &[&str] =
    &["nis", "fsr", "sgsm", "bicubic", "catmull_rom", "bilinear"];

/// Populate `env` with MAKO Renderer's environment-only profile variables.
pub fn apply_mako_env(lsfg: &LsfgSettings, env: &mut EnvMap) {
    let flow_scale = (f64::from(lsfg.flow_scale.clamp(25, 100)) / 100.0).to_string();
    env.insert("MAKO_ENV".into(), "1".into());
    env.insert("MAKO_FLOW_SCALE".into(), flow_scale);

    if lsfg.adaptive_mode {
        env.insert("MAKO_ADAPTIVE".into(), "1".into());
        let target_fps = lsfg.target_fps.clamp(30, 480);
        env.insert("MAKO_TARGET_FPS".into(), target_fps.to_string());
    } else {
        env.insert(
            "MAKO_MULTIPLIER".into(),
            lsfg.multiplier.clamp(2, 5).to_string(),
        );
    }

    if lsfg.gpu_headroom_percent > 0 {
        env.insert(
            "MAKO_GPU_HEADROOM_PERCENT".into(),
            lsfg.gpu_headroom_percent.clamp(1, 50).to_string(),
        );
    }
    let gpu = lsfg.target_gpu.trim();
    if !gpu.is_empty() {
        env.insert("MAKO_GPU".into(), gpu.to_string());
    }
    if lsfg.base_fps_cap > 0 {
        env.insert(
            "MAKO_BASE_FPS_CAP".into(),
            lsfg.base_fps_cap.clamp(15, 360).to_string(),
        );
    }
    if lsfg.refresh_threshold > 0 {
        env.insert(
            "MAKO_FRAME_GENERATION_REFRESH_THRESHOLD".into(),
            lsfg.refresh_threshold.clamp(30, 480).to_string(),
        );
    }
    if lsfg.performance_mode {
        env.insert("MAKO_FG_MODE".into(), "performance".into());
        env.insert("MAKO_PERFORMANCE_MODE".into(), "1".into());
    }
    if lsfg.ultra_performance {
        env.insert("MAKO_ULTRA_PERFORMANCE".into(), "1".into());
    }
    if !lsfg.fp16_acceleration {
        env.insert("MAKO_NO_FP16".into(), "1".into());
    }
    if lsfg.live_fg_switch {
        env.insert("MAKO_FRAME_GENERATION_PROVISIONED".into(), "1".into());
    }

    let method = lsfg.scaling_method.trim().to_ascii_lowercase();
    if MAKO_SCALING_METHODS.contains(&method.as_str()) {
        env.insert("MAKO_SCALING_ENABLED".into(), "1".into());
        env.insert("MAKO_SCALING_METHOD".into(), method);
        let factor = f64::from(lsfg.scaling_factor.clamp(100, 400)) / 100.0;
        env.insert("MAKO_SCALING_FACTOR".into(), format!("{factor:.2}"));
        let sharp = f64::from(lsfg.scaling_sharpness.clamp(0, 100)) / 100.0;
        env.insert("MAKO_SCALING_SHARPNESS".into(), format!("{sharp:.2}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_fixed_adaptive_and_spatial_scaling_vars() {
        let mut lsfg = LsfgSettings {
            enabled: true,
            layer: irori_core::LAYER_MAKO.into(),
            multiplier: 3,
            flow_scale: 75,
            gpu_headroom_percent: 10,
            base_fps_cap: 60,
            refresh_threshold: 120,
            ultra_performance: true,
            fp16_acceleration: false,
            live_fg_switch: true,
            scaling_method: "fsr".into(),
            scaling_factor: 150,
            scaling_sharpness: 80,
            ..Default::default()
        };
        let mut env = EnvMap::new();
        apply_mako_env(&lsfg, &mut env);
        assert_eq!(env["MAKO_ENV"], "1");
        assert_eq!(env["MAKO_MULTIPLIER"], "3");
        assert_eq!(env["MAKO_FLOW_SCALE"], "0.75");
        assert_eq!(env["MAKO_GPU_HEADROOM_PERCENT"], "10");
        assert_eq!(env["MAKO_BASE_FPS_CAP"], "60");
        assert_eq!(env["MAKO_FRAME_GENERATION_REFRESH_THRESHOLD"], "120");
        assert_eq!(env["MAKO_ULTRA_PERFORMANCE"], "1");
        assert_eq!(env["MAKO_NO_FP16"], "1");
        assert_eq!(env["MAKO_FRAME_GENERATION_PROVISIONED"], "1");
        assert_eq!(env["MAKO_SCALING_ENABLED"], "1");
        assert_eq!(env["MAKO_SCALING_METHOD"], "fsr");
        assert_eq!(env["MAKO_SCALING_FACTOR"], "1.50");
        assert_eq!(env["MAKO_SCALING_SHARPNESS"], "0.80");

        lsfg.adaptive_mode = true;
        lsfg.target_fps = 144;
        let mut adaptive = EnvMap::new();
        apply_mako_env(&lsfg, &mut adaptive);
        assert_eq!(adaptive["MAKO_ADAPTIVE"], "1");
        assert_eq!(adaptive["MAKO_TARGET_FPS"], "144");
        assert!(!adaptive.contains_key("MAKO_MULTIPLIER"));
    }
}
