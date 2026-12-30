//! Pure, cross-platform `MangoHud.conf` and `presets.conf` serializer.

use std::fmt::Write as _;

use irori_settings_schema::hud::{
    DEFAULT_TOGGLE_HUD, DEFAULT_TOGGLE_LOGGING, DEFAULT_TOGGLE_PRESET, sanitize_hex6,
    sanitize_hud_label, truncate_hud_label,
};
use irori_settings_schema::{
    HardwareVendor, HudColorPalette, HudOrientation, HudPreset, MangoHudProfile, ThemeHudColors,
};

/// Runtime context supplied when rendering a `MangoHud.conf` file.
#[derive(Debug, Clone, Default)]
pub struct ConfRenderContext {
    pub detected_gpu_label: String,
    pub detected_cpu_label: String,
    pub gpu_vendor: HardwareVendor,
    pub cpu_vendor: HardwareVendor,
    pub pci_dev: Option<String>,
    pub theme_colors: Option<ThemeHudColors>,
}

/// Resolve the active 6-digit hex color palette for `profile`, returning `None`
/// when `HudColorPalette::MangoHudDefault` is selected without hardware vendor
/// tinting.
pub fn resolve_palette_colors(
    profile: &MangoHudProfile,
    theme_colors: Option<&ThemeHudColors>,
) -> Option<ThemeHudColors> {
    match profile.palette {
        HudColorPalette::MangoHudDefault => None,
        HudColorPalette::Monochrome => Some(ThemeHudColors::monochrome()),
        HudColorPalette::SyncIroriTheme => Some(theme_colors.cloned().unwrap_or_default()),
        HudColorPalette::Custom => Some(profile.custom_colors.clone()),
    }
}

/// Resolve effective colors for `profile` and `ctx`, automatically applying
/// hardware-vendor colors (AMD red, NVIDIA green, Intel blue) when
/// [`HudColorPalette::MangoHudDefault`] is active and a silicon vendor was
/// identified.
pub fn resolve_effective_colors(
    profile: &MangoHudProfile,
    ctx: &ConfRenderContext,
) -> Option<ThemeHudColors> {
    match profile.palette {
        HudColorPalette::MangoHudDefault => {
            if ctx.gpu_vendor.is_known() || ctx.cpu_vendor.is_known() {
                Some(ThemeHudColors::for_hardware(ctx.gpu_vendor, ctx.cpu_vendor))
            } else {
                None
            }
        }
        _ => resolve_palette_colors(profile, ctx.theme_colors.as_ref()),
    }
}

fn sanitize_shortcut(raw: &str, fallback: &'static str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '#' | '=' | ',' | ';'))
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

/// Serialize shared `MangoHud.conf` settings for `MANGOHUD_CONFIGFILE`.
///
/// Metric toggles and per-preset layout flags (`fps_only`, `horizontal`,
/// `hud_compact`, `hud_no_margin`) live exclusively in
/// [`render_mangohud_presets`] (`MANGOHUD_PRESETSFILE`). MangoHud parses
/// `MANGOHUD_CONFIGFILE` after `[preset N]`, so keeping display elements out of
/// this file prevents duplicated metrics and clipped layouts when cycling
/// presets in-game.
pub fn render_mangohud_conf(profile: &MangoHudProfile, ctx: &ConfRenderContext) -> String {
    let mut out = String::with_capacity(512);

    // (a) Shared layout, preset cycle order, scaling, shortcuts, GPU selector and frame limiter
    out.push_str("legacy_layout=false\n");
    out.push_str("preset=");
    for (ix, preset) in profile.preset_cycle().into_iter().enumerate() {
        if ix > 0 {
            out.push(',');
        }
        let _ = write!(out, "{}", preset.mangohud_preset_id());
    }
    out.push('\n');

    let _ = writeln!(out, "position={}", profile.position.as_mangohud_value());
    let _ = writeln!(out, "round_corners={}", profile.round_corners);
    let font_scale = profile.font_scale.clamp(0.5, 3.0);
    let bg_alpha = profile.background_alpha.clamp(0.0, 1.0);
    let alpha = profile.alpha.clamp(0.0, 1.0);
    let _ = writeln!(out, "font_scale={font_scale:.2}");
    let _ = writeln!(out, "background_alpha={bg_alpha:.2}");
    let _ = writeln!(out, "alpha={alpha:.2}");

    let toggle_hud = sanitize_shortcut(&profile.toggle_hud, DEFAULT_TOGGLE_HUD);
    let toggle_preset = sanitize_shortcut(&profile.toggle_preset, DEFAULT_TOGGLE_PRESET);
    let _ = writeln!(out, "toggle_hud={toggle_hud}");
    let _ = writeln!(out, "toggle_preset={toggle_preset}");

    if profile.no_display {
        out.push_str("no_display\n");
    }
    if let Some(pci) = ctx
        .pci_dev
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = writeln!(out, "pci_dev={pci}");
    }
    if let Some(limit) = profile.fps_limit.filter(|&v| v > 0) {
        let _ = writeln!(out, "fps_limit={limit}");
    }
    let _ = writeln!(
        out,
        "fps_limit_method={}",
        profile.fps_limit_method.as_mangohud_value()
    );
    if let Some((vk_vsync, gl_vsync)) = profile.vsync.as_mangohud_values() {
        let _ = writeln!(out, "vsync={vk_vsync}");
        let _ = writeln!(out, "gl_vsync={gl_vsync}");
    }
    if profile.benchmark_logging {
        let toggle_log = sanitize_shortcut(&profile.toggle_logging, DEFAULT_TOGGLE_LOGGING);
        let _ = writeln!(out, "toggle_logging={toggle_log}");
        let folder: String = profile
            .log_output_folder
            .chars()
            .filter(|&c| !matches!(c, '\r' | '\n'))
            .collect::<String>()
            .trim()
            .to_string();
        if !folder.is_empty() {
            let _ = writeln!(out, "output_folder={folder}");
        }
    }

    // (b) Palette colors + optional FPS color change
    if let Some(colors) = resolve_effective_colors(profile, ctx) {
        let defaults = ThemeHudColors::default();
        let _ = writeln!(
            out,
            "background_color={}",
            sanitize_hex6(&colors.background_color, &defaults.background_color)
        );
        let _ = writeln!(
            out,
            "text_color={}",
            sanitize_hex6(&colors.text_color, &defaults.text_color)
        );
        let _ = writeln!(
            out,
            "gpu_color={}",
            sanitize_hex6(&colors.gpu_color, &defaults.gpu_color)
        );
        let _ = writeln!(
            out,
            "cpu_color={}",
            sanitize_hex6(&colors.cpu_color, &defaults.cpu_color)
        );
        let _ = writeln!(
            out,
            "vram_color={}",
            sanitize_hex6(&colors.vram_color, &defaults.vram_color)
        );
        let _ = writeln!(
            out,
            "ram_color={}",
            sanitize_hex6(&colors.ram_color, &defaults.ram_color)
        );
        let _ = writeln!(
            out,
            "engine_color={}",
            sanitize_hex6(&colors.engine_color, &defaults.engine_color)
        );
        let _ = writeln!(
            out,
            "frametime_color={}",
            sanitize_hex6(&colors.frametime_color, &defaults.frametime_color)
        );
        let _ = writeln!(
            out,
            "battery_color={}",
            sanitize_hex6(&colors.battery_color, &defaults.battery_color)
        );
        let _ = writeln!(
            out,
            "wine_color={}",
            sanitize_hex6(&colors.accent_color, &defaults.accent_color)
        );
    }
    if profile.fps_color_change {
        let (low, high) = profile.effective_fps_color_thresholds();
        out.push_str("fps_color_change\n");
        let _ = writeln!(out, "fps_value={low},{high}");
        out.push_str("fps_color=B22222,FDFD09,39F900\n");
    }

    // (c) Labels (parameter values only; never add display elements on their own)
    let raw_gpu = if profile.gpu_label_override.trim().is_empty() {
        &ctx.detected_gpu_label
    } else {
        &profile.gpu_label_override
    };
    let gpu_label = truncate_hud_label(&sanitize_hud_label(raw_gpu));
    if !gpu_label.is_empty() {
        let _ = writeln!(out, "gpu_text={gpu_label}");
    }
    let raw_cpu = if profile.cpu_label_override.trim().is_empty() {
        &ctx.detected_cpu_label
    } else {
        &profile.cpu_label_override
    };
    let cpu_label = truncate_hud_label(&sanitize_hud_label(raw_cpu));
    if !cpu_label.is_empty() {
        let _ = writeln!(out, "cpu_text={cpu_label}");
    }
    if profile.fps_use_label {
        out.push_str("fps_text=FPS\n");
    }

    out
}

/// Serialize Irori's MangoHud preset definitions for `MANGOHUD_PRESETSFILE`.
///
/// Always emits `[preset 1]` through `[preset 4]` (Minimal, Horizontal Compact,
/// Balanced Gaming, Full Diagnostics), appends `[preset 5]` whenever the
/// profile has a vertical custom selection (`Custom` active or `saved_custom`
/// present), and appends `[preset 6]` whenever it has a horizontal custom
/// selection (`CustomHorizontal` active or `saved_custom_horizontal` present).
pub fn render_mangohud_presets(profile: &MangoHudProfile) -> String {
    let mut out = String::with_capacity(1280);
    for (ix, preset) in HudPreset::BUILTIN.into_iter().enumerate() {
        if ix > 0 {
            out.push('\n');
        }
        let mut effective = profile.clone();
        effective.apply_preset(preset);
        let _ = writeln!(out, "[preset {}]", preset.mangohud_preset_id());
        render_preset_body(&mut out, &effective);
    }
    if profile.has_custom_preset() {
        out.push('\n');
        let mut custom = profile.clone();
        if custom.preset != HudPreset::Custom
            && let Some(snapshot) = custom.saved_custom.clone()
        {
            custom.preset = HudPreset::Custom;
            custom.restore_custom_snapshot(&snapshot);
        }
        custom.orientation = HudOrientation::Vertical;
        let _ = writeln!(out, "[preset {}]", HudPreset::Custom.mangohud_preset_id());
        render_preset_body(&mut out, &custom);
    }
    if profile.has_custom_horizontal_preset() {
        out.push('\n');
        let mut custom_h = profile.clone();
        if custom_h.preset != HudPreset::CustomHorizontal
            && let Some(snapshot) = custom_h.saved_custom_horizontal.clone()
        {
            custom_h.preset = HudPreset::CustomHorizontal;
            custom_h.restore_custom_snapshot(&snapshot);
        }
        custom_h.orientation = HudOrientation::Horizontal;
        let _ = writeln!(
            out,
            "[preset {}]",
            HudPreset::CustomHorizontal.mangohud_preset_id()
        );
        render_preset_body(&mut out, &custom_h);
    }
    out
}

fn render_preset_body(out: &mut String, profile: &MangoHudProfile) {
    if profile.is_minimal_fps_only() {
        out.push_str("fps_only=1\n");
        out.push_str("frametime=0\n");
        return;
    }
    if profile.is_minimal_fps_frametime() {
        out.push_str("hud_compact\n");
        out.push_str("fps\n");
        out.push_str("frametime\n");
        out.push_str("fps_text=\n");
        return;
    }

    // Per-preset layout flags
    if profile.orientation == HudOrientation::Horizontal {
        out.push_str("horizontal\n");
        out.push_str("horizontal_stretch=0\n");
    }
    if profile.hud_compact {
        out.push_str("hud_compact\n");
    }
    if profile.hud_no_margin {
        out.push_str("hud_no_margin\n");
    }

    for group in profile.ordered_readings() {
        match group {
            0 => gpu_block(out, profile),
            1 => cpu_block(out, profile),
            2 => fps_block(out, profile),
            4 => {
                if profile.vram {
                    out.push_str("vram\n");
                }
            }
            5 => {
                if profile.ram {
                    out.push_str("ram\n");
                }
            }
            _ => runtime_block(out, profile),
        }
    }
}
fn gpu_block(out: &mut String, profile: &MangoHudProfile) {
    if profile.effective_gpu_stats() {
        out.push_str("gpu_stats\n");
        if profile.gpu_temp {
            out.push_str("gpu_temp\n");
        }
        if profile.gpu_junction_temp {
            out.push_str("gpu_junction_temp\n");
        }
        if profile.gpu_mem_temp {
            out.push_str("gpu_mem_temp\n");
        }
        if profile.gpu_core_clock {
            out.push_str("gpu_core_clock\n");
        }
        if profile.gpu_mem_clock {
            out.push_str("gpu_mem_clock\n");
        }
        if profile.gpu_power {
            out.push_str("gpu_power\n");
        }
        if profile.gpu_fan {
            out.push_str("gpu_fan\n");
        }
    }
}
fn cpu_block(out: &mut String, profile: &MangoHudProfile) {
    if profile.effective_cpu_stats() {
        out.push_str("cpu_stats\n");
        if profile.core_load {
            out.push_str("core_load\n");
        }
        if profile.cpu_temp {
            out.push_str("cpu_temp\n");
        }
        if profile.cpu_mhz {
            out.push_str("cpu_mhz\n");
        }
        if profile.cpu_power {
            out.push_str("cpu_power\n");
        }
    }
}
fn fps_block(out: &mut String, profile: &MangoHudProfile) {
    if profile.fps {
        out.push_str("fps\n");
    }
    let mut metrics: Vec<&str> = Vec::with_capacity(3);
    if profile.fps_avg {
        metrics.push("avg");
    }
    if profile.fps_1_low {
        metrics.push("0.01");
    }
    if profile.fps_0_1_low {
        metrics.push("0.001");
    }
    if !metrics.is_empty() {
        let _ = writeln!(out, "fps_metrics={}", metrics.join(","));
    }
    // MangoHud defaults `frametime=true`; emit `frametime=0` explicitly when off.
    if profile.frametime {
        out.push_str("frametime\n");
    } else {
        out.push_str("frametime=0\n");
    }
    if profile.frame_timing {
        out.push_str("frame_timing\n");
    }
    if profile.histogram {
        out.push_str("histogram\n");
    }
    if profile.present_mode {
        out.push_str("present_mode\n");
    }
}
fn runtime_block(out: &mut String, profile: &MangoHudProfile) {
    if profile.resolution {
        out.push_str("resolution\n");
    }
    if profile.refresh_rate {
        out.push_str("refresh_rate\n");
    }
    if profile.wine {
        out.push_str("wine\n");
    }
    if profile.winesync {
        out.push_str("winesync\n");
    }
    if profile.fsr {
        out.push_str("fsr\n");
    }
    if profile.hdr {
        out.push_str("hdr\n");
    }
    if profile.gamemode {
        out.push_str("gamemode\n");
    }
    if profile.throttling_status {
        out.push_str("throttling_status\n");
    }
    if profile.device_battery {
        out.push_str("battery\n");
        out.push_str("battery_watt\n");
        out.push_str("battery_time\n");
    }
    if profile.gamepad_battery {
        out.push_str("device_battery=gamepad\n");
    }
}

#[cfg(test)]
mod tests;

#[test]
fn custom_metric_order_is_stable_and_forward_compatible() {
    let p = MangoHudProfile {
        gpu_stats: true,
        cpu_stats: true,
        fps: true,
        resolution: true,
        metric_order: vec![2, 9, 2, 3],
        ..Default::default()
    };
    let mut text = String::new();
    render_preset_body(&mut text, &p);
    let offsets = ["fps\n", "resolution\n", "gpu_stats\n", "cpu_stats\n"]
        .map(|needle| text.find(needle).unwrap());
    assert!(offsets.is_sorted());
}
