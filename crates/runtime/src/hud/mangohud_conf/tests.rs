use irori_settings_schema::{FpsLimitMethod, HudPosition, HudPreset};

use super::*;

fn lines(s: &str) -> Vec<&str> {
    s.lines().collect()
}

fn preset_section(presets_text: &str, id: u8) -> Vec<&str> {
    let header = format!("[preset {id}]");
    let mut inside = false;
    let mut section = Vec::new();
    for line in presets_text.lines() {
        let trimmed = line.trim();
        if trimmed == header {
            inside = true;
            continue;
        }
        if inside {
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                break;
            }
            if !trimmed.is_empty() {
                section.push(trimmed);
            }
        }
    }
    section
}

#[test]
fn shared_conf_omits_per_preset_metrics_and_emits_cycle_and_shortcuts() {
    let mut p = MangoHudProfile::from_preset(HudPreset::MinimalFps);
    p.fps_color_change = true;
    p.palette = HudColorPalette::Monochrome;
    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l = lines(&conf);
    assert_eq!(l[0], "legacy_layout=false");
    assert_eq!(l[1], "preset=1,2,3,4");
    assert!(l.contains(&"toggle_hud=Shift_R+F12"));
    assert!(l.contains(&"toggle_preset=Shift_R+F10"));
    assert!(l.contains(&"fps_color_change"));
    assert!(l.contains(&"fps_value=30,60"));
    assert!(l.contains(&"fps_color=B22222,FDFD09,39F900"));
    assert!(l.contains(&"background_color=0B0B0C"));
    // Display elements and preset-specific layout toggles must not appear in
    // MANGOHUD_CONFIGFILE, otherwise MangoHud duplicates them on preset cycle.
    for forbidden in [
        "fps_only=1",
        "fps",
        "gpu_stats",
        "cpu_stats",
        "vram",
        "ram",
        "horizontal",
        "hud_compact",
        "frame_timing",
    ] {
        assert!(
            !l.contains(&forbidden),
            "shared conf must not contain {forbidden}"
        );
    }
    assert!(!conf.contains("table_columns"));
    assert!(!l.iter().any(|line| line.starts_with("fps_limit=")));
    assert!(l.contains(&"fps_limit_method=late"));

    let presets = render_mangohud_presets(&p);
    let p1 = preset_section(&presets, 1);
    assert_eq!(p1, vec!["hud_compact", "fps", "frametime", "fps_text="]);
    assert!(preset_section(&presets, 5).is_empty());
    assert!(preset_section(&presets, 6).is_empty());
}

#[test]
fn vertical_and_horizontal_custom_presets_coexist_as_preset_5_and_6() {
    let mut p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    p.gpu_fan = true;
    p.mark_custom();

    p.apply_preset(HudPreset::HorizontalCompact);
    p.cpu_power = true;
    p.mark_custom();

    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    assert!(lines(&conf).contains(&"preset=6,1,2,3,4,5"));

    let presets = render_mangohud_presets(&p);
    let p5 = preset_section(&presets, 5);
    assert!(p5.contains(&"gpu_fan"));
    assert!(!p5.contains(&"horizontal"));
    assert!(!p5.contains(&"cpu_power"));

    let p6 = preset_section(&presets, 6);
    assert!(p6.contains(&"horizontal"));
    assert!(p6.contains(&"horizontal_stretch=0"));
    assert!(p6.contains(&"cpu_power"));
    assert!(!p6.contains(&"gpu_fan"));
}

#[test]
fn custom_preset_and_gpu_cpu_master_locks_and_labels() {
    let mut p = MangoHudProfile::from_preset(HudPreset::Custom);
    p.gpu_stats = false;
    p.gpu_junction_temp = true;
    p.gpu_mem_temp = true;
    p.vram = false;
    p.cpu_stats = false;
    p.cpu_temp = true;
    p.ram = false;
    p.fps = true;
    p.frametime = false;
    p.toggle_preset = "Shift_L+F9\n=bad".into();

    let ctx = ConfRenderContext {
        detected_gpu_label: "RX #6=6,0;+0\n".into(),
        detected_cpu_label: "R7=7800X3D".into(),
        ..Default::default()
    };
    let conf = render_mangohud_conf(&p, &ctx);
    let l = lines(&conf);
    assert!(l.contains(&"preset=5,1,2,3,4"));
    assert!(l.contains(&"toggle_preset=Shift_L+F9bad"));
    assert!(l.contains(&"gpu_text=RX 6600"));
    assert!(l.contains(&"cpu_text=R77800X3D"));

    let presets = render_mangohud_presets(&p);
    let p5 = preset_section(&presets, 5);
    assert!(!p5.contains(&"fps_only=1"));
    assert!(p5.contains(&"gpu_stats"));
    assert!(p5.contains(&"gpu_junction_temp"));
    assert!(p5.contains(&"gpu_mem_temp"));
    assert!(p5.contains(&"cpu_stats"));
    assert!(p5.contains(&"cpu_temp"));
    assert!(p5.contains(&"fps"));
    assert!(p5.contains(&"frametime=0"));

    // Switching to a built-in preset preserves saved_custom in [preset 5].
    p.mark_custom();
    p.apply_preset(HudPreset::BalancedGaming);
    let conf_after = render_mangohud_conf(&p, &ctx);
    assert!(lines(&conf_after).contains(&"preset=3,4,5,1,2"));
    let presets_after = render_mangohud_presets(&p);
    let p5_after = preset_section(&presets_after, 5);
    assert!(p5_after.contains(&"gpu_junction_temp"));
    assert!(p5_after.contains(&"frametime=0"));

    // VRAM and RAM work independently even when gpu_stats and cpu_stats are off.
    let mut p2 = MangoHudProfile::from_preset(HudPreset::Custom);
    p2.gpu_stats = false;
    p2.cpu_stats = false;
    p2.vram = true;
    p2.ram = true;
    p2.fps = true;
    let presets2 = render_mangohud_presets(&p2);
    let l2 = preset_section(&presets2, 5);
    assert!(!l2.contains(&"gpu_stats"));
    assert!(!l2.contains(&"cpu_stats"));
    assert!(l2.contains(&"vram"));
    assert!(l2.contains(&"ram"));
}

#[test]
fn horizontal_mode_fps_limit_omission_and_device_battery_key() {
    let mut p = MangoHudProfile::from_preset(HudPreset::HorizontalCompact);
    p.fps_limit = Some(0);
    p.position = HudPosition::BottomRight;
    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l = lines(&conf);
    assert_eq!(l[0], "legacy_layout=false");
    assert_eq!(l[1], "preset=2,3,4,1");
    assert!(l.contains(&"position=bottom-right"));
    assert!(!l.iter().any(|line| line.starts_with("fps_limit=")));
    assert!(l.contains(&"fps_limit_method=late"));

    p.fps_limit = None;
    p.fps_limit_method = FpsLimitMethod::Early;
    let conf_uncapped_early = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l_uncapped_early = lines(&conf_uncapped_early);
    assert!(
        !l_uncapped_early
            .iter()
            .any(|line| line.starts_with("fps_limit="))
    );
    assert!(l_uncapped_early.contains(&"fps_limit_method=early"));

    let presets = render_mangohud_presets(&p);
    let p2 = preset_section(&presets, 2);
    assert!(p2.contains(&"horizontal"));
    assert!(p2.contains(&"horizontal_stretch=0"));
    assert!(p2.contains(&"hud_compact"));
    let p4 = preset_section(&presets, 4);
    assert!(p4.contains(&"device_battery=gamepad"));
    assert!(!presets.contains("gamepad_battery"));

    p.fps_limit = Some(120);
    p.fps_limit_method = FpsLimitMethod::Early;
    let conf_lim = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l_lim = lines(&conf_lim);
    assert!(l_lim.contains(&"fps_limit=120"));
    assert!(l_lim.contains(&"fps_limit_method=early"));
}

#[test]
fn palette_strips_hash_and_alpha_and_preserves_block_order() {
    let mut p = MangoHudProfile::from_preset(HudPreset::FullDiagnostics);
    p.palette = HudColorPalette::Custom;
    p.custom_colors.background_color = "#112233aa".into();
    p.custom_colors.gpu_color = "#2e9762ff".into();
    p.background_alpha = 0.65;
    p.alpha = 0.9;
    let ctx = ConfRenderContext {
        detected_gpu_label: "RX 9070 XT".into(),
        detected_cpu_label: "i5-14600K".into(),
        pci_dev: Some("0000:03:00.0".into()),
        theme_colors: None,
        ..Default::default()
    };
    let conf = render_mangohud_conf(&p, &ctx);
    let cl = lines(&conf);
    assert!(cl.contains(&"preset=4,1,2,3"));
    assert!(cl.contains(&"background_color=112233"));
    assert!(cl.contains(&"gpu_color=2E9762"));
    assert!(cl.contains(&"wine_color=EB5B5B"));
    assert!(!cl.iter().any(|line| line.starts_with("io_color=")));
    assert!(cl.contains(&"background_alpha=0.65"));
    assert!(cl.contains(&"alpha=0.90"));
    assert!(cl.contains(&"pci_dev=0000:03:00.0"));

    let cpos = |k: &str| cl.iter().position(|&x| x == k).unwrap();
    assert!(cpos("legacy_layout=false") < cpos("background_color=112233"));
    assert!(cpos("background_color=112233") < cpos("gpu_text=RX 9070 XT"));

    let presets = render_mangohud_presets(&p);
    let p4 = preset_section(&presets, 4);
    let pos = |k: &str| p4.iter().position(|&x| x == k).unwrap();
    assert!(pos("gpu_stats") < pos("vram"));
    assert!(pos("vram") < pos("cpu_stats"));
    assert!(pos("cpu_stats") < pos("ram"));
    assert!(pos("ram") < pos("fps"));
    assert!(pos("fps") < pos("wine"));
    assert!(pos("wine") < pos("device_battery=gamepad"));
}

#[test]
fn emits_fps_label_and_fps_metrics_combinations() {
    let mut p = MangoHudProfile::from_preset(HudPreset::Custom);
    p.fps_use_label = true;
    p.fps_avg = true;
    p.fps_1_low = true;
    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    assert!(lines(&conf).contains(&"fps_text=FPS"));
    let presets = render_mangohud_presets(&p);
    assert!(preset_section(&presets, 5).contains(&"fps_metrics=avg,0.01"));
    assert!(
        crate::hud::launch_env::format_mangohud_inline_config(&presets)
            .contains("fps_metrics=avg+0.01")
    );

    p.fps_1_low = false;
    let presets_avg = render_mangohud_presets(&p);
    assert!(preset_section(&presets_avg, 5).contains(&"fps_metrics=avg"));

    p.fps_avg = false;
    p.fps_1_low = true;
    p.fps_use_label = false;
    let conf_low = render_mangohud_conf(&p, &ConfRenderContext::default());
    assert!(!lines(&conf_low).contains(&"fps_text=FPS"));
    let presets_low = render_mangohud_presets(&p);
    assert!(preset_section(&presets_low, 5).contains(&"fps_metrics=0.01"));
}

#[test]
fn default_palette_applies_hardware_vendor_colors_and_emits_gpu_mem_clock() {
    let mut p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    p.gpu_mem_clock = true;
    p.mark_custom();
    let ctx = ConfRenderContext {
        detected_gpu_label: "RX 9070 XT".into(),
        detected_cpu_label: "i5-14600K".into(),
        gpu_vendor: HardwareVendor::Amd,
        cpu_vendor: HardwareVendor::Intel,
        ..Default::default()
    };
    let conf = render_mangohud_conf(&p, &ctx);
    let l = lines(&conf);
    assert!(l.contains(&"gpu_color=ED1C24"));
    assert!(l.contains(&"vram_color=ED1C24"));
    assert!(l.contains(&"cpu_color=0095FF"));
    assert!(l.contains(&"ram_color=00C23D"));
    assert!(l.contains(&"engine_color=FFFFFF"));
    let presets = render_mangohud_presets(&p);
    assert!(preset_section(&presets, 5).contains(&"gpu_mem_clock"));

    let ctx_nv = ConfRenderContext {
        gpu_vendor: HardwareVendor::Nvidia,
        cpu_vendor: HardwareVendor::Amd,
        ..Default::default()
    };
    let conf_nv = render_mangohud_conf(&p, &ctx_nv);
    let l_nv = lines(&conf_nv);
    assert!(l_nv.contains(&"gpu_color=76B900"));
    assert!(l_nv.contains(&"vram_color=76B900"));
    assert!(l_nv.contains(&"cpu_color=ED1C24"));
}

#[test]
fn long_gpu_and_cpu_labels_truncate_with_ascii_ellipsis() {
    let mut p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    let ctx = ConfRenderContext {
        detected_gpu_label: "RX 6600/6600 XT/6600M".into(),
        detected_cpu_label: "R7 7800X3D".into(),
        ..Default::default()
    };
    let conf = render_mangohud_conf(&p, &ctx);
    let l = lines(&conf);
    assert!(l.contains(&"gpu_text=RX 6600..."));
    assert!(l.contains(&"cpu_text=R7 7800X3D"));

    p.gpu_label_override = "RX 6600 - TEST TEST TEST".into();
    p.cpu_label_override = "Ryzen 7 7800X3D".into();
    let conf_override = render_mangohud_conf(&p, &ctx);
    let lo = lines(&conf_override);
    assert!(lo.contains(&"gpu_text=RX 6600..."));
    assert!(lo.contains(&"cpu_text=Ryzen 7..."));
}

#[test]
fn custom_fps_color_thresholds_emit_clamped_fps_value() {
    let mut p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    p.fps_color_change = true;
    p.set_fps_color_thresholds(60, 120);
    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l = lines(&conf);
    assert!(l.contains(&"fps_color_change"));
    assert!(l.contains(&"fps_value=60,120"));

    p.fps_color_low = 144;
    p.fps_color_high = 60;
    let clamped = render_mangohud_conf(&p, &ConfRenderContext::default());
    assert!(lines(&clamped).contains(&"fps_value=144,145"));
}

#[test]
fn renders_vsync_benchmark_logging_and_extended_metrics() {
    let mut p = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    p.vsync = irori_settings_schema::HudVsync::Mailbox;
    p.core_load = true;
    p.fps_avg = true;
    p.fps_1_low = true;
    p.fps_0_1_low = true;
    p.histogram = true;
    p.resolution = true;
    p.refresh_rate = true;
    p.device_battery = true;
    p.benchmark_logging = true;
    p.toggle_logging = "Shift_L+F4".into();
    p.log_output_folder = "/tmp/mh-logs".into();
    p.mark_custom();

    let conf = render_mangohud_conf(&p, &ConfRenderContext::default());
    let l = lines(&conf);
    assert!(l.contains(&"vsync=2"));
    assert!(l.contains(&"gl_vsync=0"));
    assert!(l.contains(&"toggle_logging=Shift_L+F4"));
    assert!(l.contains(&"output_folder=/tmp/mh-logs"));

    let presets = render_mangohud_presets(&p);
    let s = preset_section(&presets, 5);
    assert!(s.contains(&"core_load"));
    assert!(s.contains(&"fps_metrics=avg,0.01,0.001"));
    assert!(s.contains(&"histogram"));
    assert!(s.contains(&"resolution"));
    assert!(s.contains(&"refresh_rate"));
    assert!(s.contains(&"battery"));
    assert!(s.contains(&"battery_watt"));
    assert!(s.contains(&"battery_time"));

    // Default VSync should omit vsync directives entirely.
    p.vsync = irori_settings_schema::HudVsync::Default;
    let conf_default = render_mangohud_conf(&p, &ConfRenderContext::default());
    assert!(!conf_default.contains("vsync="));
    assert!(!conf_default.contains("gl_vsync="));
}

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
