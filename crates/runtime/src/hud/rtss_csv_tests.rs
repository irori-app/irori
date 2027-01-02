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
        csv.contains("Windows 11,Ryzen 7 7800X3D,NVIDIA RTX 4070,33554432,Windows,RTSS,D3D12\n")
    );
    assert!(csv.contains("100.00,10.00,35.0,95.0,62.0,65.0,7.50,14.20,0\n"));
    assert!(csv.contains("# summary: game=Cyberpunk 2077, samples=2,"));
}
