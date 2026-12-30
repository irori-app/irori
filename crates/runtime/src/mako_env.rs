//! MAKO Renderer environment variable mapping for [`LsfgSettings`].
//!
//! Emits the exact environment keys consumed by `libmako-render.so` so both
//! native Irori launches and composed Steam Launch Options stay identical.

use std::path::{Path, PathBuf};

use irori_settings_schema::{GameSettings, LsfgSettings};
use parking_lot::Mutex;

use crate::env::{EnvMap, HostEnv};

/// Layer Linux graphics variables onto `vars`, stripping stale NVIDIA PRIME
/// variables when automatic discrete GPU selection picked an AMD/Intel `DRI_PRIME` GPU.
pub(crate) fn layer_graphics(vars: &mut EnvMap, settings: &GameSettings, graphics: &EnvMap) {
    if settings.nvidia_prime
        && settings.gpu.trim().is_empty()
        && graphics.contains_key("DRI_PRIME")
        && !graphics.contains_key("__NV_PRIME_RENDER_OFFLOAD")
    {
        vars.remove("__NV_PRIME_RENDER_OFFLOAD");
        vars.remove("__GLX_VENDOR_LIBRARY_NAME");
    }
    crate::env::layer(vars, graphics.clone());
}

/// Apply `vkBasalt` configuration and optional MAKO implicit layer path unless
/// the user explicitly overrode `ENABLE_VKBASALT` in custom environment options.
pub(crate) fn apply_vkbasalt_env(
    vars: &mut EnvMap,
    settings: &GameSettings,
    conf: Option<&Path>,
    layer_dir: Option<&Path>,
    host: &HostEnv,
) {
    let Some(conf) = conf else {
        return;
    };
    if settings
        .environment_options
        .iter()
        .any(|v| v.key.trim() == "ENABLE_VKBASALT")
    {
        return;
    }
    vars.insert("ENABLE_VKBASALT".into(), "1".into());
    vars.insert(
        "VKBASALT_CONFIG_FILE".into(),
        conf.to_string_lossy().into_owned(),
    );
    if let Some(layer_dir) = layer_dir {
        let cur = vars
            .get("VK_ADD_IMPLICIT_LAYER_PATH")
            .map(String::as_str)
            .or_else(|| host.get("VK_ADD_IMPLICIT_LAYER_PATH"));
        let merged = merge_implicit_layer_path(cur, layer_dir);
        vars.insert("VK_ADD_IMPLICIT_LAYER_PATH".into(), merged);
    }
}

static VKBASALT_EXTRA_LAYER_CACHE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// Valid MAKO v2 spatial scaling methods (`MAKO_SCALING_METHOD`).
pub const MAKO_SCALING_METHODS: &[&str] = &["mako", "ls1", "ls1-performance", "native"];

/// Valid MAKO FG modes (`MAKO_FG_MODE`). `"balanced"` is the upstream default.
pub const MAKO_FG_MODES: &[&str] = &["quality", "balanced", "performance", "extra-performance"];

/// Valid MAKO built-in overlay styles (`MAKO_OVERLAY_STYLE`).
pub const MAKO_OVERLAY_STYLES: &[&str] = &["bar", "rectangle", "fps-only"];

/// Valid MAKO HDR quality tiers (`MAKO_HDR_QUALITY`). `"performance"` is the upstream default.
pub const MAKO_HDR_QUALITIES: &[&str] = &["quality", "balanced", "performance"];

/// Populate `env` with MAKO Renderer's environment-only profile variables.
pub fn apply_mako_env(lsfg: &LsfgSettings, env: &mut EnvMap) {
    let flow_scale = (f64::from(lsfg.flow_scale.clamp(25, 100)) / 100.0).to_string();
    env.insert("MAKO_ENV".into(), "1".into());
    env.insert("MAKO_FLOW_SCALE".into(), flow_scale);

    if lsfg
        .fg_model
        .trim()
        .eq_ignore_ascii_case("lossless-scaling")
    {
        env.insert(
            "MAKO_FRAME_GENERATION_MODEL".into(),
            "lossless-scaling".into(),
        );
    }

    if lsfg.adaptive_mode {
        env.insert("MAKO_ADAPTIVE".into(), "1".into());
        let target_fps = lsfg.target_fps.clamp(30, 480);
        env.insert("MAKO_TARGET_FPS".into(), target_fps.to_string());
        let max_mult = lsfg.adaptive_max_multiplier.clamp(2, 5);
        if max_mult != 3 {
            env.insert("MAKO_ADAPTIVE_MAX_MULTIPLIER".into(), max_mult.to_string());
        }
        if lsfg.adaptive_target_refresh_rate {
            env.insert("MAKO_ADAPTIVE_TARGET_REFRESH_RATE".into(), "1".into());
        }
        if !lsfg.adaptive_auto_base_fps_cap {
            env.insert("MAKO_ADAPTIVE_AUTO_BASE_FPS_CAP".into(), "0".into());
        }
    } else {
        env.insert(
            "MAKO_MULTIPLIER".into(),
            lsfg.multiplier.clamp(2, 5).to_string(),
        );
    }

    // Upstream MAKO treats GPU Headroom and Dynamic Cadence Recovery as mutually exclusive.
    if lsfg.gpu_headroom_percent > 0 {
        let reserve = match lsfg.gpu_headroom_percent {
            1..=7 => 5,
            8..=12 => 10,
            13..=17 => 15,
            _ => 20,
        };
        env.insert("MAKO_GPU_HEADROOM_PERCENT".into(), reserve.to_string());
    } else if lsfg.dynamic_cadence_recovery {
        env.insert("MAKO_DYNAMIC_CADENCE_RECOVERY".into(), "1".into());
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

    let fg_mode = lsfg.fg_mode.trim().to_ascii_lowercase();
    if lsfg.ultra_performance {
        env.insert("MAKO_ULTRA_PERFORMANCE".into(), "1".into());
    } else if matches!(
        fg_mode.as_str(),
        "quality" | "performance" | "extra-performance"
    ) {
        env.insert("MAKO_FG_MODE".into(), fg_mode.clone());
        if fg_mode == "performance" || fg_mode == "extra-performance" {
            env.insert("MAKO_PERFORMANCE_MODE".into(), "1".into());
        }
    } else if lsfg.performance_mode {
        env.insert("MAKO_FG_MODE".into(), "performance".into());
        env.insert("MAKO_PERFORMANCE_MODE".into(), "1".into());
    }

    if !lsfg.fp16_acceleration {
        env.insert("MAKO_NO_FP16".into(), "1".into());
    }
    if !lsfg.live_fg_switch {
        env.insert("MAKO_FRAME_GENERATION_PROVISIONED".into(), "0".into());
    }
    if lsfg.preserve_swapchain_image_count {
        env.insert(
            "MAKO_SWAPCHAIN_IMAGE_COUNT_COMPATIBILITY".into(),
            "1".into(),
        );
    }
    if lsfg.mailbox_presentation_compat {
        env.insert("MAKO_MAILBOX_PRESENTATION_COMPATIBILITY".into(), "1".into());
    }

    let method = lsfg.scaling_method.trim().to_ascii_lowercase();
    if MAKO_SCALING_METHODS.contains(&method.as_str()) {
        env.insert("MAKO_SCALING_ENABLED".into(), "1".into());
        env.insert("MAKO_SCALING_METHOD".into(), method.clone());
        if method != "native" {
            let factor = f64::from(lsfg.scaling_factor.clamp(100, 200)) / 100.0;
            env.insert("MAKO_SCALING_FACTOR".into(), format!("{factor:.2}"));
            if lsfg.scaling_supersampling {
                env.insert("MAKO_SCALING_SUPERSAMPLING".into(), "1".into());
            }
        }
        let sharp = f64::from(lsfg.scaling_sharpness.clamp(0, 100)) / 100.0;
        env.insert("MAKO_SCALING_SHARPNESS".into(), format!("{sharp:.2}"));
    }

    let overlay = lsfg.overlay_style.trim().to_ascii_lowercase();
    if MAKO_OVERLAY_STYLES.contains(&overlay.as_str()) {
        env.insert("MAKO_OVERLAY".into(), "1".into());
        env.insert("MAKO_OVERLAY_STYLE".into(), overlay);
    }

    let hdr = lsfg.hdr_quality.trim().to_ascii_lowercase();
    if matches!(hdr.as_str(), "quality" | "balanced") {
        env.insert("MAKO_HDR_QUALITY".into(), hdr);
    }
}

/// Populate `env` with `lsfg-vk` v2/v2.1+ environment-only profile variables.
pub fn apply_lsfg_vk_env(lsfg: &LsfgSettings, env: &mut EnvMap) {
    let flow_scale = (f64::from(lsfg.flow_scale.clamp(25, 100)) / 100.0).to_string();
    env.insert("LSFGVK_ENV".into(), "1".into());
    let model = lsfg.normalized_lsfg_model();
    if !model.is_empty() {
        env.insert("LSFGVK_MODEL".into(), model.into());
    }
    env.insert(
        "LSFGVK_MULTIPLIER".into(),
        lsfg.multiplier.clamp(2, 20).to_string(),
    );
    env.insert("LSFGVK_FLOW_SCALE".into(), flow_scale);
    // In lsfg-vk 2.1+, performance mode applies to LSFG 3.1 (and Default fallback).
    if lsfg.performance_mode && model != irori_settings_schema::LSFG_MODEL_4_0 {
        env.insert("LSFGVK_PERFORMANCE_MODE".into(), "1".into());
    }
    let color_space = lsfg.normalized_color_space();
    if !color_space.is_empty() {
        env.insert("LSFGVK_COLOR_SPACE".into(), color_space.into());
    }
    let transfer = lsfg.normalized_transfer_function();
    if !transfer.is_empty() {
        env.insert("LSFGVK_TRANSFER_FUNCTION".into(), transfer.into());
    }
    if !lsfg.fp16_acceleration {
        env.insert("LSFGVK_NO_FP16".into(), "1".into());
    }
    if !lsfg.override_present_mode {
        env.insert("LSFGVK_OVERRIDE_PRESENT_MODE".into(), "0".into());
    }
    if lsfg.preserve_swapchain_image_count {
        env.insert("LSFGVK_PRESERVE_SWAPCHAIN_IMAGE_COUNT".into(), "1".into());
    }
}

/// Detect whether Linux `vkBasalt` is only provided by MAKO Renderer's private
/// implicit layer directory (and not already registered in standard Vulkan
/// implicit layer directories), updating the in-memory cache for sync callers.
pub fn vkbasalt_extra_implicit_layer_dir() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        set_cached_vkbasalt_extra_implicit_layer_dir(None);
        return None;
    }
    let home = dirs::home_dir();
    let xdg_data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));

    let mut standard_dirs = vec![
        PathBuf::from("/usr/share/vulkan/implicit_layer.d"),
        PathBuf::from("/usr/local/share/vulkan/implicit_layer.d"),
    ];
    if let Some(data) = &xdg_data {
        standard_dirs.push(data.join("vulkan/implicit_layer.d"));
    }
    let has_standard = standard_dirs.iter().any(|dir| {
        dir.join("vkBasalt.json").is_file() || dir.join("vkBasalt.x86_64.json").is_file()
    });
    let extra = if has_standard {
        None
    } else {
        xdg_data
            .map(|data| data.join("mako-render/vulkan/vkbasalt.d"))
            .filter(|dir| dir.join("vkBasalt.json").is_file())
    };
    set_cached_vkbasalt_extra_implicit_layer_dir(extra.clone());
    extra
}

/// Update the cached extra Vulkan implicit layer directory for `vkBasalt`.
pub fn set_cached_vkbasalt_extra_implicit_layer_dir(dir: Option<PathBuf>) {
    *VKBASALT_EXTRA_LAYER_CACHE.lock() = Some(dir);
}

/// Read the cached extra Vulkan implicit layer directory for `vkBasalt` without
/// performing any filesystem I/O (safe on UI render paths).
pub fn cached_vkbasalt_extra_implicit_layer_dir() -> Option<PathBuf> {
    VKBASALT_EXTRA_LAYER_CACHE.lock().clone().flatten()
}

/// Append `dir` to a colon-separated `VK_ADD_IMPLICIT_LAYER_PATH` value without
/// duplicating an existing entry.
pub fn merge_implicit_layer_path(existing: Option<&str>, dir: &Path) -> String {
    let entry = dir.to_string_lossy();
    let mut parts: Vec<&str> = existing
        .unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !parts.iter().any(|p| *p == entry.as_ref()) {
        parts.push(entry.as_ref());
    }
    parts.join(":")
}

#[cfg(test)]
mod tests;
