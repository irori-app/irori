use super::*;
use irori_settings_schema::{HudColorPalette, HudPreset};

fn sample() -> RtssTelemetrySample {
    RtssTelemetrySample {
        fps: 118.4,
        frametime_ms: 8.44,
        fps_avg: Some(116.0),
        fps_1_low: Some(98.0),
        fps_0_1_low: Some(84.0),
        graphics_api: "D3D12".into(),
        resolution_w: 2560,
        resolution_h: 1440,
        refresh_rate_hz: Some(144),
        hdr_active: true,
        gpu_label: "RTX 4070".into(),
        gpu_vendor: HardwareVendor::Nvidia,
        gpu_load_pct: Some(94.0),
        gpu_temp_c: Some(64.0),
        gpu_hotspot_c: Some(74.0),
        vram_used_mb: Some(7577.6),
        vram_total_mb: Some(12288.0),
        gpu_core_clock_mhz: Some(2745),
        gpu_power_w: Some(186.0),
        gpu_fan_pct: Some(52),
        cpu_label: "7800X3D".into(),
        cpu_vendor: HardwareVendor::Amd,
        cpu_load_pct: Some(38.0),
        cpu_temp_c: None,
        cpu_power_w: None,
        cpu_clock_mhz: Some(4850),
        ram_used_gb: Some(14.2),
        ram_total_gb: Some(32.0),
        frametime_history_ms: vec![8.3, 8.4, 8.5, 9.1, 8.4],
        ..Default::default()
    }
}

#[test]
fn computes_frametime_percentiles() {
    let mut frames = vec![10.0_f32; 99];
    frames.push(50.0); // worst 1% frame -> 20 FPS
    let stats = compute_frametime_stats(&frames).unwrap();
    assert!((stats.avg_fps - 96.15).abs() < 0.5);
    assert!((stats.low_1_fps - 20.0).abs() < 0.1);
    assert!((stats.low_0_1_fps - 20.0).abs() < 0.1);
    assert!(compute_frametime_stats(&[]).is_none());
}

#[test]
fn renders_no_display_minimal_horizontal_and_balanced_profiles() {
    let s = sample();

    let hidden = MangoHudProfile {
        no_display: true,
        ..Default::default()
    };
    let res = format_rtss_osd(&hidden, &s, None);
    assert!(res.text.is_empty());
    assert!(res.graph.is_none());

    let min = MangoHudProfile::from_preset(HudPreset::MinimalFps);
    let res = format_rtss_osd(&min, &s, None);
    assert!(!res.text.contains('\n'));
    assert!(!res.text.contains('\t'));
    assert!(!res.text.contains("D3D12"));
    assert!(res.text.contains("118<S1>FPS<S>"));
    assert!(res.text.contains("8.4<S1>ms<S>"));
    assert!(!res.text.contains("VRAM"));

    let horiz = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    let res = format_rtss_osd(&horiz, &s, None);
    assert!(!res.text.contains('\n'));
    assert!(res.text.contains("74°C<S1>Jnc<S>"));
    assert!(res.text.contains("118<S1>FPS<S><C0>"));
    assert!(!res.text.contains(" | "));

    let mut bal = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    bal.palette = HudColorPalette::SyncIroriTheme;
    bal.cpu_temp = true; // unavailable -> must be omitted cleanly without dash
    let res = format_rtss_osd(&bal, &s, Some(&ThemeHudColors::default()));
    assert!(res.text.contains("<A0=-6><A1=5><S1=60>"));
    assert!(res.text.contains(" <C1>RTX 4070<C0>\t"));
    assert!(res.text.contains(" <C2>7800X3D<C0>\t"));
    assert!(res.text.contains(" <C6>D3D12<C0>\t"));
    assert!(res.text.contains("<A0>94<A><A1>%<A>"));
    assert!(res.text.contains("<A0>74<A><A1>°C<S1>Jnc<S><A>"));
    assert!(res.text.contains(" <C6>1%<C0>\t"));
    assert!(res.text.contains("<A0>98<A><A1><S1>FPS<S><A>"));
    assert!(res.text.contains("<S1>GiB<S>"));
    assert!(!res.text.contains("<S1>GB<S>"));
    assert!(res.text.contains(" <C0>Frametime"));
    assert!(res.text.contains("min 8.3  max 9.1<C> "));
    assert!(res.text.contains(" <C5><OBJ=00000000><C> "));
    assert!(!res.text.contains("<A0=12>"));
    assert!(!res.text.contains("<G="));
    assert!(!res.text.contains('—'));
    let g = res.graph.expect("frametime graph expected");
    assert!(!g.filled);
    assert_eq!((g.min_ms, g.max_ms), (0.0, 50.0));
    assert_eq!((g.width, g.height), (272, 28));
    assert!(res.text.contains("<OBJ=00000000>"));
}

#[test]
fn falls_back_to_gpu_temp_when_hotspot_unavailable() {
    let mut s = sample();
    s.gpu_hotspot_c = None;
    s.gpu_temp_c = Some(64.0);

    let bal = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    let vert = format_rtss_osd(&bal, &s, None).text;
    assert!(vert.contains("<A0>64<A><A1>°C<A>"));
    assert!(!vert.contains("Jnc"));

    let bar = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    let horiz = format_rtss_osd(&bar, &s, None).text;
    assert!(horiz.contains("64°C"));
    assert!(!horiz.contains("Jnc"));
}

#[test]
fn hides_zero_vram_usage_for_shared_memory_igpus() {
    let mut s = sample();
    s.vram_used_mb = Some(0.0);
    s.gpu_mem_temp_c = None;
    s.gpu_mem_clock_mhz = None;
    let p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    let out = format_rtss_osd(&p, &s, None).text;
    assert!(!out.contains("VRAM"));
    assert!(!out.contains("0.0<A><A1><S1>GiB"));
}

#[test]
fn graph_prefers_thin_line_and_falls_back_to_filled_for_histogram_only() {
    let s = sample();

    let mut both = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    both.frame_timing = true;
    both.histogram = true;
    let g_both = format_rtss_osd(&both, &s, None).graph.expect("graph");
    assert!(!g_both.filled);

    let mut hist_only = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    hist_only.frame_timing = false;
    hist_only.histogram = true;
    let g_hist = format_rtss_osd(&hist_only, &s, None).graph.expect("graph");
    assert!(g_hist.filled);
    assert_eq!((g_hist.min_ms, g_hist.max_ms), (0.0, 50.0));
}

#[test]
fn respects_fps_color_thresholds() {
    let mut p = MangoHudProfile::from_preset(HudPreset::MinimalFps);
    p.fps_color_change = false;
    let mut s = sample();
    s.fps = 120.0;
    let plain = format_rtss_osd(&p, &s, None).text;
    assert!(plain.contains("<C0>120<S1>FPS<S>"));
    assert!(!plain.contains("D3D12"));

    p.fps_color_change = true;
    p.set_fps_color_thresholds(30, 60);

    s.fps = 25.0;
    assert!(
        format_rtss_osd(&p, &s, None)
            .text
            .contains("<C7>25<S1>FPS<S>")
    );
    s.fps = 45.0;
    assert!(
        format_rtss_osd(&p, &s, None)
            .text
            .contains("<C8>45<S1>FPS<S>")
    );
    s.fps = 120.0;
    assert!(
        format_rtss_osd(&p, &s, None)
            .text
            .contains("<C5>120<S1>FPS<S>")
    );
}

#[test]
fn horizontal_renders_all_metrics_in_preview_order_with_inline_graph() {
    let mut s = sample();
    s.gpu_mem_temp_c = Some(62.0);
    s.gpu_mem_clock_mhz = Some(1333);
    s.gamepad_battery_pct = Some(85);
    s.gpu_throttling = Some("THR: NO".into());

    let mut p = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    p.hud_compact = false;
    p.gpu_junction_temp = true;
    p.gpu_core_clock = true;
    p.gpu_mem_temp = true;
    p.gpu_mem_clock = true;
    p.gpu_fan = true;
    p.cpu_mhz = true;
    p.fps_avg = true;
    p.fps_1_low = true;
    p.fps_0_1_low = true;
    p.resolution = true;
    p.refresh_rate = true;
    p.hdr = true;
    p.throttling_status = true;
    p.gamepad_battery = true;
    p.frame_timing = true;
    p.fps_color_change = false;

    let res = format_rtss_osd(&p, &s, None);
    assert!(!res.text.contains('\n'));
    assert!(!res.text.contains(" | "));
    assert!(res.text.contains("74°C<S1>Jnc<S>"));
    assert!(res.text.contains("2745<S1>MHz<S>"));
    assert!(res.text.contains("52%"));
    assert!(res.text.contains("62°C"));
    assert!(res.text.contains("1333<S1>MHz<S>"));
    assert!(res.text.contains("4850<S1>MHz<S>"));
    assert!(res.text.contains("<C0>8.4<S1>ms<S><C0>"));
    assert!(res.text.contains("<C6>AVG <C0>116<S1>FPS<S>"));
    assert!(res.text.contains("<C6>1% <C0>98<S1>FPS<S>"));
    assert!(res.text.contains("<C6>0.1% <C0>84<S1>FPS<S>"));
    assert!(res.text.contains("2560x1440"));
    assert!(res.text.contains("144Hz"));
    assert!(res.text.contains("<C6>HDR"));
    assert!(res.text.contains("<C7>THR: NO"));
    assert!(res.text.contains("<C8>PAD 85%"));

    // Hardware precedes FPS block (matches Preview order).
    let gpu_ix = res.text.find("RTX 4070").expect("gpu");
    let fps_ix = res.text.find("<C6>D3D12").expect("api");
    let graph_ix = res.text.find("<OBJ=00000000>").expect("graph");
    assert!(gpu_ix < fps_ix && fps_ix < graph_ix);

    let g = res.graph.expect("inline graph expected");
    assert!(!g.filled);
    assert_eq!((g.min_ms, g.max_ms), (0.0, 50.0));
    assert_eq!((g.width, g.height), (64, 14));

    // Zero VRAM on iGPU is hidden in horizontal mode too.
    s.vram_used_mb = Some(0.0);
    s.gpu_mem_temp_c = None;
    s.gpu_mem_clock_mhz = None;
    assert!(!format_rtss_osd(&p, &s, None).text.contains("VRAM"));
}
