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
mod tests {
    use super::*;

    #[test]
    fn renders_mangohud_compatible_csv_with_summary() {
        let hdr = BenchmarkHeader {
            os: "Windows 11".into(),
            cpu: "Ryzen 7 7800X3D".into(),
            gpu: "NVIDIA RTX 4070".into(),
            ram_kb: 33_554_432,
            game_name: "Cyberpunk 2077".into(),
            api: "D3D12".into(),
        };
        let rows = vec![
            BenchmarkCsvRow {
                elapsed_ms: 0,
                fps: 100.0,
                frametime_ms: 10.0,
                cpu_load_pct: 35.0,
                gpu_load_pct: 95.0,
                cpu_temp_c: 62.0,
                gpu_temp_c: 65.0,
                vram_used_gb: 7.5,
                ram_used_gb: 14.2,
            },
            BenchmarkCsvRow {
                elapsed_ms: 100,
                fps: 50.0,
                frametime_ms: 20.0,
                cpu_load_pct: 40.0,
                gpu_load_pct: 98.0,
                cpu_temp_c: 63.0,
                gpu_temp_c: 66.0,
                vram_used_gb: 7.6,
                ram_used_gb: 14.3,
            },
        ];
        let csv = render_benchmark_csv(&hdr, &rows);
        assert!(csv.starts_with("os,cpu,gpu,ram,kernel,driver,cpuscheduler\n"));
        assert!(
            csv.contains(
                "Windows 11,Ryzen 7 7800X3D,NVIDIA RTX 4070,33554432,Windows,RTSS,D3D12\n"
            )
        );
        assert!(csv.contains("100.00,10.00,35.0,95.0,62.0,65.0,7.50,14.20,0\n"));
        assert!(csv.contains("# summary: game=Cyberpunk 2077, samples=2,"));
    }
}
