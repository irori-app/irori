//! Pure MangoHud-compatible benchmark CSV serializer for Windows RTSS sessions.

use std::fmt::{Arguments, Write as _};

use super::rtss_osd::{RtssTelemetrySample, compute_frametime_stats};

fn push_line(out: &mut String, args: Arguments<'_>) {
    if out.write_fmt(args).is_ok() {
        out.push('\n');
    }
}

/// A single timestamped benchmark sample captured during a logging session.
#[derive(Debug, Clone, Copy, Default)]
pub struct BenchmarkCsvRow {
    pub elapsed_ms: u64,
    pub fps: f32,
    pub frametime_ms: f32,
    pub cpu_load_pct: f32,
    pub gpu_load_pct: f32,
    pub cpu_temp_c: f32,
    pub gpu_temp_c: f32,
    pub vram_used_gb: f32,
    pub ram_used_gb: f32,
}

impl BenchmarkCsvRow {
    /// Extract a CSV row from a live [`RtssTelemetrySample`].
    pub fn from_sample(elapsed_ms: u64, sample: &RtssTelemetrySample) -> Self {
        Self {
            elapsed_ms,
            fps: sample.fps.max(0.0),
            frametime_ms: sample.frametime_ms.max(0.0),
            cpu_load_pct: sample.cpu_load_pct.unwrap_or(0.0),
            gpu_load_pct: sample.gpu_load_pct.unwrap_or(0.0),
            cpu_temp_c: sample.cpu_temp_c.unwrap_or(0.0),
            gpu_temp_c: sample.gpu_temp_c.unwrap_or(0.0),
            vram_used_gb: sample.vram_used_mb.unwrap_or(0.0) / 1024.0,
            ram_used_gb: sample.ram_used_gb.unwrap_or(0.0),
        }
    }
}

/// Hardware metadata written into the CSV header (FlightlessMango/MangoHud style).
#[derive(Debug, Clone, Default)]
pub struct BenchmarkHeader {
    pub os: String,
    pub cpu: String,
    pub gpu: String,
    pub ram_kb: u64,
    pub game_name: String,
    pub api: String,
}

fn csv_clean(raw: &str) -> String {
    raw.replace([',', '\r', '\n'], " ").trim().to_string()
}

/// Render a complete MangoHud-compatible benchmark CSV file.
pub fn render_benchmark_csv(header: &BenchmarkHeader, rows: &[BenchmarkCsvRow]) -> String {
    let mut out = String::with_capacity(256 + rows.len() * 64);
    out.push_str("os,cpu,gpu,ram,kernel,driver,cpuscheduler\n");
    push_line(
        &mut out,
        format_args!(
            "{},{},{},{},Windows,RTSS,{}",
            csv_clean(&header.os),
            csv_clean(&header.cpu),
            csv_clean(&header.gpu),
            header.ram_kb,
            csv_clean(&header.api),
        ),
    );
    out.push_str("fps,frametime,cpu_load,gpu_load,cpu_temp,gpu_temp,vram,ram,elapsed\n");
    for row in rows {
        push_line(
            &mut out,
            format_args!(
                "{:.2},{:.2},{:.1},{:.1},{:.1},{:.1},{:.2},{:.2},{}",
                row.fps,
                row.frametime_ms,
                row.cpu_load_pct,
                row.gpu_load_pct,
                row.cpu_temp_c,
                row.gpu_temp_c,
                row.vram_used_gb,
                row.ram_used_gb,
                row.elapsed_ms,
            ),
        );
    }

    let frametimes: Vec<f32> = rows.iter().map(|r| r.frametime_ms).collect();
    if let Some(stats) = compute_frametime_stats(&frametimes) {
        push_line(
            &mut out,
            format_args!(
                "# summary: game={}, samples={}, avg_fps={:.2}, low_1_fps={:.2}, low_0_1_fps={:.2}",
                csv_clean(&header.game_name),
                rows.len(),
                stats.avg_fps,
                stats.low_1_fps,
                stats.low_0_1_fps,
            ),
        );
    }
    out
}

#[cfg(test)]
#[path = "rtss_csv_tests.rs"]
mod tests;
