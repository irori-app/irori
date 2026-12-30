//! Horizontal single-line RTSS hypertext OSD formatter mirroring Irori's
//! `HudPreview` metric coverage and order.

use irori_settings_schema::MangoHudProfile;

use super::{GraphEmbedSpec, MAX_GRAPH_SAMPLES, RtssTelemetrySample, fps_color_slot};

fn push_horizontal_gpu_cpu(
    segments: &mut Vec<String>,
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    gpu_name: &str,
    cpu_name: &str,
) {
    // 1. GPU
    if profile.effective_gpu_stats() {
        let mut parts = Vec::new();
        if let Some(load) = sample.gpu_load_pct {
            parts.push(format!("{load:.0}%"));
        }
        if profile.gpu_temp
            && let Some(t) = sample.gpu_temp_c
        {
            parts.push(format!("{t:.0}°C"));
        }
        if profile.gpu_junction_temp {
            if let Some(t) = sample.gpu_hotspot_c {
                parts.push(format!("{t:.0}°C<S1>Jnc<S>"));
            } else if !profile.gpu_temp
                && let Some(t) = sample.gpu_temp_c
            {
                parts.push(format!("{t:.0}°C"));
            }
        }
        if profile.gpu_core_clock
            && let Some(mhz) = sample.gpu_core_clock_mhz
        {
            parts.push(format!("{mhz}<S1>MHz<S>"));
        }
        if profile.gpu_power
            && let Some(w) = sample.gpu_power_w
        {
            parts.push(format!("{w:.0}<S1>W<S>"));
        }
        if profile.gpu_fan
            && let Some(fan) = sample.gpu_fan_pct
        {
            parts.push(format!("{fan}%"));
        }
        if !parts.is_empty() {
            segments.push(format!("<C1>{gpu_name} <C0>{}", parts.join(" ")));
        }
    }

    // 2. VRAM (skip negligible 0.0 GiB readings common on shared-memory iGPUs)
    if profile.vram {
        let mut parts = Vec::new();
        if let Some(used_mb) = sample.vram_used_mb
            && used_mb >= 50.0
        {
            parts.push(format!("{:.1}<S1>GiB<S>", used_mb / 1024.0));
        }
        if profile.gpu_mem_temp
            && let Some(t) = sample.gpu_mem_temp_c
        {
            parts.push(format!("{t:.0}°C"));
        }
        if profile.gpu_mem_clock
            && let Some(mhz) = sample.gpu_mem_clock_mhz
        {
            parts.push(format!("{mhz}<S1>MHz<S>"));
        }
        if !parts.is_empty() {
            segments.push(format!("<C3>VRAM <C0>{}", parts.join(" ")));
        }
    }

    // 3. CPU
    if profile.effective_cpu_stats() {
        let mut parts = Vec::new();
        if let Some(load) = sample.cpu_load_pct {
            parts.push(format!("{load:.0}%"));
        }
        if profile.cpu_temp
            && let Some(t) = sample.cpu_temp_c
        {
            parts.push(format!("{t:.0}°C"));
        }
        if profile.cpu_mhz
            && let Some(mhz) = sample.cpu_clock_mhz
        {
            parts.push(format!("{mhz}<S1>MHz<S>"));
        }
        if profile.cpu_power
            && let Some(w) = sample.cpu_power_w
        {
            parts.push(format!("{w:.0}<S1>W<S>"));
        }
        if !parts.is_empty() {
            segments.push(format!("<C2>{cpu_name} <C0>{}", parts.join(" ")));
        }
    }

    // 4. RAM
    if profile.ram
        && let Some(used) = sample.ram_used_gb
    {
        segments.push(format!("<C4>RAM <C0>{used:.1}<S1>GiB<S>"));
    }
}

/// Format all enabled metrics for [`HudOrientation::Horizontal`](irori_settings_schema::HudOrientation::Horizontal)
/// on a single compact line, matching the Preview order:
/// GPU · VRAM · CPU · RAM · API/FPS/ms/AVG/1%/0.1% · Extras · optional inline ECG graph.
pub(super) fn format_horizontal(
    out: &mut String,
    profile: &MangoHudProfile,
    sample: &RtssTelemetrySample,
    gpu_name: &str,
    cpu_name: &str,
) -> Option<GraphEmbedSpec> {
    let mut segments: Vec<String> = Vec::new();
    let sep = if profile.hud_compact { " " } else { "  " };
    push_horizontal_gpu_cpu(&mut segments, profile, sample, gpu_name, cpu_name);

    // 5. Graphics API + FPS / frametime / average / lows
    let mut perf_parts = Vec::new();
    if !profile.is_minimal_fps_frametime()
        && !sample.graphics_api.is_empty()
        && (profile.resolution || profile.fps || profile.frametime)
    {
        perf_parts.push(format!("<C6>{}", sample.graphics_api));
    }
    if profile.fps {
        let col = fps_color_slot(profile, sample.fps);
        perf_parts.push(format!("{col}{:.0}<S1>FPS<S><C0>", sample.fps.max(0.0)));
    }
    if profile.frametime {
        let ms_col = if profile.fps_color_change {
            "<C5>"
        } else {
            "<C0>"
        };
        perf_parts.push(format!(
            "{ms_col}{:.1}<S1>ms<S><C0>",
            sample.frametime_ms.max(0.0)
        ));
    }
    if profile.fps_avg
        && let Some(avg) = sample.fps_avg
    {
        perf_parts.push(format!("<C6>AVG <C0>{avg:.0}<S1>FPS<S>"));
    }
    if profile.fps_1_low
        && let Some(v) = sample.fps_1_low
    {
        perf_parts.push(format!("<C6>1% <C0>{v:.0}<S1>FPS<S>"));
    }
    if profile.fps_0_1_low
        && let Some(v) = sample.fps_0_1_low
    {
        perf_parts.push(format!("<C6>0.1% <C0>{v:.0}<S1>FPS<S>"));
    }
    if !perf_parts.is_empty() {
        segments.push(perf_parts.join(" "));
    }

    // 6. Extras (resolution, refresh rate, HDR, throttling, batteries, REC)
    if profile.resolution && sample.resolution_w > 0 && sample.resolution_h > 0 {
        segments.push(format!(
            "<C0>{}x{}",
            sample.resolution_w, sample.resolution_h
        ));
    }
    if profile.refresh_rate
        && let Some(hz) = sample.refresh_rate_hz
    {
        segments.push(format!("<C0>{hz}Hz"));
    }
    if profile.hdr && sample.hdr_active {
        segments.push("<C6>HDR".to_string());
    }
    if profile.throttling_status
        && let Some(ref th) = sample.gpu_throttling
        && !th.is_empty()
    {
        segments.push(format!("<C7>{th}"));
    }
    if profile.device_battery
        && let Some(pct) = sample.battery_pct
    {
        let suffix = if sample.battery_charging { "+" } else { "" };
        if let Some(w) = sample.battery_watt {
            segments.push(format!("<C8>BAT {pct}%{suffix} {w:.0}W"));
        } else {
            segments.push(format!("<C8>BAT {pct}%{suffix}"));
        }
    }
    if profile.gamepad_battery
        && let Some(pct) = sample.gamepad_battery_pct
    {
        segments.push(format!("<C8>PAD {pct}%"));
    }
    if sample.logging_active {
        segments.push("<C7>REC".to_string());
    }

    // 7. Inline mini frametime graph (64x14px at 1.0x, matching single line height)
    let mut graph = None;
    if profile.frame_timing || profile.histogram {
        let start = sample
            .frametime_history_ms
            .len()
            .saturating_sub(MAX_GRAPH_SAMPLES);
        let samples_ms = sample.frametime_history_ms[start..].to_vec();
        let scale = profile.font_scale.clamp(0.5, 2.0);
        segments.push("<C5><OBJ=00000000><C>".to_string());
        graph = Some(GraphEmbedSpec {
            samples_ms,
            min_ms: 0.0,
            max_ms: 50.0,
            filled: !profile.frame_timing && profile.histogram,
            width: (64.0 * scale).round() as i32,
            height: (14.0 * scale).round() as i32,
        });
    }

    if !segments.is_empty() {
        out.push(' ');
        out.push_str(&segments.join(&format!("<C0>{sep}")));
        out.push(' ');
    }
    out.push_str("<C>");
    graph
}
