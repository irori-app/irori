//! Pure RTSS hypertext OSD formatter (`<C0=RRGGBB>`, `<A0=-6><A1=5><S1=60>`,
//! `<OBJ=00000000>`) and sliding-window frametime percentile math (1% low,
//! 0.1% low, average).
//!
//! Matches the official `RTSSSharedMemorySampleDlg.cpp` hypertext grammar and
//! compiles unconditionally on every target OS with `#![forbid(unsafe_code)]`.

use irori_settings_schema::hud::{sanitize_hex6, sanitize_hud_label, truncate_hud_label};
use irori_settings_schema::{HardwareVendor, HudOrientation, MangoHudProfile, ThemeHudColors};

use super::mangohud_conf::{ConfRenderContext, resolve_effective_colors};

mod horizontal;
use self::horizontal::format_horizontal;

/// Default OSD slot owner registered by Irori inside `RTSSSharedMemoryV2`.
pub const IRORI_RTSS_SLOT_OWNER: &str = "IroriHUD";

/// Maximum number of frametime samples retained for rolling statistics.
pub const MAX_GRAPH_SAMPLES: usize = 128;

/// Platform-neutral telemetry snapshot rendered into RTSS hypertext.
#[derive(Debug, Clone, Default)]
pub struct RtssTelemetrySample {
    pub fps: f32,
    pub frametime_ms: f32,
    pub fps_avg: Option<f32>,
    pub fps_1_low: Option<f32>,
    pub fps_0_1_low: Option<f32>,
    pub graphics_api: String,
    pub resolution_w: u32,
    pub resolution_h: u32,
    pub refresh_rate_hz: Option<u32>,
    pub hdr_active: bool,

    pub gpu_label: String,
    pub gpu_vendor: HardwareVendor,
    pub gpu_load_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub gpu_mem_temp_c: Option<f32>,
    pub vram_used_mb: Option<f32>,
    pub vram_total_mb: Option<f32>,
    pub gpu_core_clock_mhz: Option<u32>,
    pub gpu_mem_clock_mhz: Option<u32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_fan_pct: Option<u32>,
    pub gpu_throttling: Option<String>,

    pub cpu_label: String,
    pub cpu_vendor: HardwareVendor,
    pub cpu_load_pct: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_clock_mhz: Option<u32>,
    pub core_loads_pct: Vec<u8>,

    pub ram_used_gb: Option<f32>,
    pub ram_total_gb: Option<f32>,

    pub battery_pct: Option<u8>,
    pub battery_watt: Option<f32>,
    pub battery_charging: bool,
    pub gamepad_battery_pct: Option<u8>,

    pub logging_active: bool,
    pub frametime_history_ms: Vec<f32>,
}

/// Embedded frametime graph metadata paired with the formatted hypertext.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphEmbedSpec {
    pub samples_ms: Vec<f32>,
    pub min_ms: f32,
    pub max_ms: f32,
    /// When `true`, renders an area-filled graph (`RTSS_EMBEDDED_OBJECT_GRAPH_FLAG_FILLED`);
    /// when `false`, renders a thin ECG-style line graph.
    pub filled: bool,
    /// Graph width in pixels (positive) or symbol cells (negative), per `RTSSSharedMemory.h`.
    pub width: i32,
    /// Graph height in pixels (positive) or symbol rows (negative), per `RTSSSharedMemory.h`.
    pub height: i32,
}

/// Output of [`format_rtss_osd`]: hypertext payload ready for `szOSDEx` plus
/// optional native RTSS embedded graph descriptor for `<OBJ=00000000>`.
#[derive(Debug, Clone, PartialEq)]
pub struct FormattedOsd {
    pub text: String,
    pub graph: Option<GraphEmbedSpec>,
}

/// Computed FPS statistics derived from a sliding window of frametimes (ms).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrametimeStats {
    pub avg_fps: f32,
    pub low_1_fps: f32,
    pub low_0_1_fps: f32,
}

/// Compute average FPS, 1% low FPS, and 0.1% low FPS from a slice of frame
/// durations in milliseconds. Ignores non-positive / NaN samples.
pub fn compute_frametime_stats(frametimes_ms: &[f32]) -> Option<FrametimeStats> {
    let mut valid: Vec<f32> = frametimes_ms
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.05 && *v < 5000.0)
        .collect();
    if valid.is_empty() {
        return None;
    }
    let sum: f32 = valid.iter().sum();
    let avg_ms = sum / valid.len() as f32;
    let avg_fps = 1000.0 / avg_ms;

    // Sort descending (worst / slowest frames first) to compute 1% and 0.1% lows.
    valid.sort_by(|a, b| b.total_cmp(a));
    let n = valid.len();
    let low_1_count = ((n as f32) * 0.01).ceil().max(1.0) as usize;
    let low_01_count = ((n as f32) * 0.001).ceil().max(1.0) as usize;

    let mean_1 = valid[..low_1_count.min(n)].iter().sum::<f32>() / low_1_count.min(n) as f32;
    let mean_01 = valid[..low_01_count.min(n)].iter().sum::<f32>() / low_01_count.min(n) as f32;

    Some(FrametimeStats {
        avg_fps,
        low_1_fps: 1000.0 / mean_1,
        low_0_1_fps: 1000.0 / mean_01,
    })
}

fn palette_for_rtss(
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    theme_colors: Option<&ThemeHudColors>,
) -> ThemeHudColors {
    let ctx = ConfRenderContext {
        detected_gpu_label: sample.gpu_label.clone(),
        detected_cpu_label: sample.cpu_label.clone(),
        gpu_vendor: sample.gpu_vendor,
        cpu_vendor: sample.cpu_vendor,
        pci_dev: None,
        theme_colors: theme_colors.cloned(),
    };
    resolve_effective_colors(profile, &ctx).unwrap_or_default()
}

fn resolve_label(override_raw: &str, detected: &str, fallback: &str) -> String {
    let sanitized_override = sanitize_hud_label(override_raw);
    let chosen = if !sanitized_override.is_empty() {
        sanitized_override
    } else {
        let det = sanitize_hud_label(detected);
        if !det.is_empty() {
            det
        } else {
            fallback.to_string()
        }
    };
    truncate_hud_label(&chosen)
}

fn fps_color_slot(profile: &MangoHudProfile, fps: f32) -> &'static str {
    if !profile.fps_color_change {
        return "<C0>";
    }
    let (low, high) = profile.effective_fps_color_thresholds();
    if fps <= low as f32 {
        "<C7>"
    } else if fps <= high as f32 {
        "<C8>"
    } else {
        "<C5>"
    }
}

/// Format a right-aligned value + superscript unit pair using RTSS's defined
/// `<A0>`, `<A1>`, and `<S1>` tags.
fn metric_cell(value: impl std::fmt::Display, unit: &str) -> String {
    if unit.is_empty() {
        format!("<A0>{value}<A><A1><A>")
    } else {
        format!("<A0>{value}<A><A1><S1>{unit}<S><A>")
    }
}

/// Format a right-aligned value + normal-size unit pair so all numeric values
/// remain strictly locked to the `<A0>` right-aligned baseline.
fn metric_cell_plain_unit(value: impl std::fmt::Display, unit: &str) -> String {
    format!("<A0>{value}<A><A1>{unit}<A>")
}

fn colored_metric_cell(color_tag: &str, value: impl std::fmt::Display, unit: &str) -> String {
    if unit.is_empty() {
        format!("{color_tag}<A0>{value}<A><A1><A><C0>")
    } else {
        format!("{color_tag}<A0>{value}<A><A1><S1>{unit}<S><A><C0>")
    }
}

/// Push a MangoHud-style 2-column grid block onto `lines`, wrapping extra
/// metric cells cleanly onto continuation rows aligned under column 1.
fn push_wrapped_rows(lines: &mut Vec<String>, label_color: &str, label: &str, cells: Vec<String>) {
    if cells.is_empty() {
        return;
    }
    for (idx, chunk) in cells.chunks(2).enumerate() {
        let prefix = if idx == 0 {
            format!(" {label_color}{label}<C0>\t")
        } else {
            " <C0>\t".to_string()
        };
        if chunk.len() == 2 {
            lines.push(format!("{prefix}{} {}", chunk[0], chunk[1]));
        } else {
            lines.push(format!("{prefix}{}", chunk[0]));
        }
    }
}

/// Format an Irori [`MangoHudProfile`] + live [`RtssTelemetrySample`] into an
/// RTSS hypertext OSD string (`<C0=RRGGBB>` palette header + `<A0>/<A1>/<S1>`
/// tabular layout + optional `<OBJ=00000000>` native frametime graph).
///
/// Color slot table:
/// - `C0`: Text
/// - `C1`: GPU
/// - `C2`: CPU
/// - `C3`: VRAM
/// - `C4`: RAM
/// - `C5`: FPS / Frametime (healthy)
/// - `C6`: API / Engine
/// - `C7`: FPS low / REC indicator (red)
/// - `C8`: FPS medium / Battery (amber)
pub fn format_rtss_osd(
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    theme_colors: Option<&ThemeHudColors>,
) -> FormattedOsd {
    if profile.no_display {
        return FormattedOsd {
            text: String::new(),
            graph: None,
        };
    }

    let colors = palette_for_rtss(profile, sample, theme_colors);
    let c0 = sanitize_hex6(&colors.text_color, "FFFFFF");
    let c1 = sanitize_hex6(&colors.gpu_color, "2E9762");
    let c2 = sanitize_hex6(&colors.cpu_color, "2E97CB");
    let c3 = sanitize_hex6(&colors.vram_color, "AD64C1");
    let c4 = sanitize_hex6(&colors.ram_color, "C26693");
    let c5 = sanitize_hex6(&colors.frametime_color, "4FD18B");
    let c6 = sanitize_hex6(&colors.engine_color, "EB5B5B");
    let c7 = "F2555A";
    let c8 = sanitize_hex6(&colors.battery_color, "F5C451");

    let mut out = String::with_capacity(768);
    out.push_str(&format!(
        "<C0={c0}><C1={c1}><C2={c2}><C3={c3}><C4={c4}><C5={c5}><C6={c6}><C7={c7}><C8={c8}>\
         <A0=-6><A1=5><S1=60>"
    ));

    if profile.is_minimal_fps_only() {
        let col = fps_color_slot(profile, sample.fps);
        if profile.fps_use_label {
            out.push_str(&format!("{col}{:.0}<S1> FPS<S><C>", sample.fps.max(0.0)));
        } else {
            out.push_str(&format!("{col}{:.0}<C>", sample.fps.max(0.0)));
        }
        return FormattedOsd {
            text: out,
            graph: None,
        };
    }

    if profile.is_minimal_fps_frametime() {
        let col = fps_color_slot(profile, sample.fps);
        let ms_col = if profile.fps_color_change {
            "<C5>"
        } else {
            "<C0>"
        };
        out.push_str(&format!(
            "{col}{:.0}<S1>FPS<S><C0>  {ms_col}{:.1}<S1>ms<S><C>",
            sample.fps.max(0.0),
            sample.frametime_ms.max(0.0)
        ));
        return FormattedOsd {
            text: out,
            graph: None,
        };
    }

    let gpu_name = resolve_label(&profile.gpu_label_override, &sample.gpu_label, "GPU");
    let cpu_name = resolve_label(&profile.cpu_label_override, &sample.cpu_label, "CPU");

    if profile.orientation == HudOrientation::Horizontal {
        let graph = format_horizontal(&mut out, profile, sample, &gpu_name, &cpu_name);
        return FormattedOsd { text: out, graph };
    }

    let graph = format_vertical(&mut out, profile, sample, &gpu_name, &cpu_name);
    FormattedOsd { text: out, graph }
}

fn push_vertical_hardware(
    lines: &mut Vec<String>,
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    gpu_name: &str,
    cpu_name: &str,
) {
    // 1. GPU block (2 metric columns per row, mirroring Irori Preview / MangoHud)
    if profile.effective_gpu_stats() {
        let mut cells = Vec::new();
        if let Some(load) = sample.gpu_load_pct {
            cells.push(metric_cell_plain_unit(format!("{load:.0}"), "%"));
        }
        if profile.gpu_temp
            && let Some(t) = sample.gpu_temp_c
        {
            cells.push(metric_cell_plain_unit(format!("{t:.0}"), "°C"));
        }
        if profile.gpu_junction_temp {
            if let Some(t) = sample.gpu_hotspot_c {
                cells.push(metric_cell_plain_unit(format!("{t:.0}"), "°C<S1>Jnc<S>"));
            } else if !profile.gpu_temp
                && let Some(t) = sample.gpu_temp_c
            {
                cells.push(metric_cell_plain_unit(format!("{t:.0}"), "°C"));
            }
        }
        if profile.gpu_core_clock
            && let Some(mhz) = sample.gpu_core_clock_mhz
        {
            cells.push(metric_cell(mhz, "MHz"));
        }
        if profile.gpu_power
            && let Some(w) = sample.gpu_power_w
        {
            cells.push(metric_cell(format!("{w:.0}"), "W"));
        }
        if profile.gpu_fan
            && let Some(fan) = sample.gpu_fan_pct
        {
            cells.push(metric_cell_plain_unit(fan, "%"));
        }
        push_wrapped_rows(lines, "<C1>", gpu_name, cells);
    }

    // 2. VRAM block (skip negligible 0.0 GiB readings common on shared-memory iGPUs)
    if profile.vram {
        let mut cells = Vec::new();
        if let Some(used_mb) = sample.vram_used_mb
            && used_mb >= 50.0
        {
            cells.push(metric_cell(format!("{:.1}", used_mb / 1024.0), "GiB"));
        }
        if profile.gpu_mem_temp
            && let Some(t) = sample.gpu_mem_temp_c
        {
            cells.push(metric_cell_plain_unit(format!("{t:.0}"), "°C"));
        }
        if profile.gpu_mem_clock
            && let Some(mhz) = sample.gpu_mem_clock_mhz
        {
            cells.push(metric_cell(mhz, "MHz"));
        }
        push_wrapped_rows(lines, "<C3>", "VRAM", cells);
    }

    // 3. CPU block (unavailable external sensors cleanly omitted)
    if profile.effective_cpu_stats() {
        let mut cells = Vec::new();
        if let Some(load) = sample.cpu_load_pct {
            cells.push(metric_cell_plain_unit(format!("{load:.0}"), "%"));
        }
        if profile.cpu_temp
            && let Some(t) = sample.cpu_temp_c
        {
            cells.push(metric_cell_plain_unit(format!("{t:.0}"), "°C"));
        }
        if profile.cpu_mhz
            && let Some(mhz) = sample.cpu_clock_mhz
        {
            cells.push(metric_cell(mhz, "MHz"));
        }
        if profile.cpu_power
            && let Some(w) = sample.cpu_power_w
        {
            cells.push(metric_cell(format!("{w:.0}"), "W"));
        }
        push_wrapped_rows(lines, "<C2>", cpu_name, cells);
    }

    // Per-core load row
    if profile.core_load && !sample.core_loads_pct.is_empty() {
        let shown: Vec<String> = sample
            .core_loads_pct
            .iter()
            .take(8)
            .map(|p| format!("{p:2}%"))
            .collect();
        lines.push(format!(" <C2>CORES<C0>\t{}", shown.join(" ")));
    }

    // 4. RAM block
    if profile.ram
        && let Some(used) = sample.ram_used_gb
    {
        push_wrapped_rows(
            lines,
            "<C4>",
            "RAM",
            vec![metric_cell(format!("{used:.1}"), "GiB")],
        );
    }
}

fn format_vertical(
    out: &mut String,
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    gpu_name: &str,
    cpu_name: &str,
) -> Option<GraphEmbedSpec> {
    let mut lines: Vec<String> = Vec::new();
    push_vertical_hardware(&mut lines, profile, sample, gpu_name, cpu_name);

    // 5. Graphics API + FPS & Frametime block
    if profile.fps || profile.frametime {
        let mut cells = Vec::new();
        if profile.fps {
            let col = fps_color_slot(profile, sample.fps);
            cells.push(colored_metric_cell(
                col,
                format!("{:.0}", sample.fps.max(0.0)),
                "FPS",
            ));
        }
        if profile.frametime {
            cells.push(metric_cell(
                format!("{:.1}", sample.frametime_ms.max(0.0)),
                "ms",
            ));
        }
        let api_label = if profile.fps_use_label || sample.graphics_api.is_empty() {
            "FPS"
        } else {
            &sample.graphics_api
        };
        push_wrapped_rows(&mut lines, "<C6>", api_label, cells);
    }

    // 6. Avg / 1% / 0.1% lows
    if profile.fps_avg
        && let Some(avg) = sample.fps_avg
    {
        push_wrapped_rows(
            &mut lines,
            "<C6>",
            "AVG",
            vec![metric_cell(format!("{avg:.0}"), "FPS")],
        );
    }
    if profile.fps_1_low
        && let Some(v) = sample.fps_1_low
    {
        push_wrapped_rows(
            &mut lines,
            "<C6>",
            "1%",
            vec![metric_cell(format!("{v:.0}"), "FPS")],
        );
    }
    if profile.fps_0_1_low
        && let Some(v) = sample.fps_0_1_low
    {
        push_wrapped_rows(
            &mut lines,
            "<C6>",
            "0.1%",
            vec![metric_cell(format!("{v:.0}"), "FPS")],
        );
    }

    // 7. Compact runtime footer (Resolution / Refresh / HDR / Throttling / Battery / REC)
    let mut extras = Vec::new();
    if profile.resolution && sample.resolution_w > 0 && sample.resolution_h > 0 {
        extras.push(format!(
            "<C0>{}x{}",
            sample.resolution_w, sample.resolution_h
        ));
    }
    if profile.refresh_rate
        && let Some(hz) = sample.refresh_rate_hz
    {
        extras.push(format!("<C0>{hz}Hz"));
    }
    if profile.hdr && sample.hdr_active {
        extras.push("<C6>HDR".to_string());
    }
    if profile.throttling_status
        && let Some(ref th) = sample.gpu_throttling
        && !th.is_empty()
    {
        extras.push(format!("<C7>{th}"));
    }
    if profile.device_battery
        && let Some(pct) = sample.battery_pct
    {
        let suffix = if sample.battery_charging { "+" } else { "" };
        if let Some(w) = sample.battery_watt {
            extras.push(format!("<C8>BAT {pct}%{suffix} {w:.0}W"));
        } else {
            extras.push(format!("<C8>BAT {pct}%{suffix}"));
        }
    }
    if profile.gamepad_battery
        && let Some(pct) = sample.gamepad_battery_pct
    {
        extras.push(format!("<C8>PAD {pct}%"));
    }
    if sample.logging_active {
        extras.push("<C7>REC".to_string());
    }
    if !extras.is_empty() {
        lines.push(format!(" {}", extras.join("  ")));
    }

    // 8. Native RTSS embedded frametime graph (`<OBJ=00000000>`)
    let mut graph = None;
    if profile.frame_timing || profile.histogram {
        let start = sample
            .frametime_history_ms
            .len()
            .saturating_sub(MAX_GRAPH_SAMPLES);
        let samples_ms = sample.frametime_history_ms[start..].to_vec();
        let (actual_min, actual_max) = samples_ms
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v > 0.05 && *v < 5000.0)
            .fold((f32::INFINITY, 0.0_f32), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
        let (disp_min, disp_max) = if actual_min.is_finite() && actual_max > 0.0 {
            (actual_min, actual_max)
        } else {
            let cur = sample.frametime_ms.max(0.0);
            (cur, cur)
        };
        let scale = profile.font_scale.clamp(0.5, 2.0);
        let width_cols: usize = if profile.hud_compact { 26 } else { 34 };
        // Positive values specify exact pixel dimensions in RTSS (`RTSSSharedMemory.h`).
        // 8 px/col matches Consolas at `Height = -14` (`1.0x`), aligning the graph edge-to-edge
        // with the `Frametime   min/max` caption above it.
        let width = (width_cols as f32 * 8.0 * scale).round() as i32;
        let height = (28.0 * scale).round() as i32;
        let filled = !profile.frame_timing && profile.histogram;
        let header_label = if profile.hud_compact {
            "FT"
        } else {
            "Frametime"
        };
        let stats_txt = format!("min {disp_min:.1}  max {disp_max:.1}");
        let gap = width_cols
            .saturating_sub(header_label.len() + stats_txt.len())
            .max(2);
        lines.push(format!(" <C0>{header_label}{:gap$}{stats_txt}<C> ", ""));
        lines.push(" <C5><OBJ=00000000><C> ".to_string());
        graph = Some(GraphEmbedSpec {
            samples_ms,
            min_ms: 0.0,
            max_ms: 50.0,
            filled,
            width,
            height,
        });
    }

    out.push_str(&lines.join("\n"));
    out.push_str("<C>");
    graph
}

#[cfg(test)]
mod tests;
