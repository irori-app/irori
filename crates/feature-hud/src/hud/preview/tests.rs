use super::*;

#[test]
fn preview_cache_reflects_fps_limit_superscript_units_and_metrics() {
    let mut profile = MangoHudProfile {
        fps: true,
        frametime: true,
        fps_limit: Some(0),
        ..Default::default()
    };
    let theme = irori_settings_schema::ThemeHudColors::default();
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &theme,
    );
    let fps_row = cache
        .grid_rows
        .iter()
        .find(|r| r.label.as_ref() == "VULKAN")
        .expect("VULKAN row");
    assert_eq!(fps_row.col2.as_ref().unwrap().value.as_ref(), "120");
    assert_eq!(fps_row.col2.as_ref().unwrap().unit.as_deref(), Some("FPS"));
    assert_eq!(fps_row.col3.as_ref().unwrap().value.as_ref(), "8.3");
    assert_eq!(fps_row.col3.as_ref().unwrap().unit.as_deref(), Some("ms"));

    profile.fps_limit = Some(30);
    profile.fps_avg = true;
    profile.fps_1_low = true;
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &theme,
    );
    let fps_row = cache
        .grid_rows
        .iter()
        .find(|r| r.label.as_ref() == "VULKAN")
        .expect("VULKAN row");
    assert_eq!(fps_row.col2.as_ref().unwrap().value.as_ref(), "30");
    assert_eq!(fps_row.col3.as_ref().unwrap().value.as_ref(), "33.3");
    let avg_row = cache
        .grid_rows
        .iter()
        .find(|r| r.label.as_ref() == "AVG")
        .expect("AVG row");
    assert_eq!(avg_row.col2.as_ref().unwrap().unit.as_deref(), Some("FPS"));
    let low_row = cache
        .grid_rows
        .iter()
        .find(|r| r.label.as_ref() == "1%")
        .expect("1% row");
    assert_eq!(low_row.col2.as_ref().unwrap().unit.as_deref(), Some("FPS"));
}

#[test]
fn preview_reports_empty_when_every_metric_is_off() {
    let mut profile =
        MangoHudProfile::from_preset(irori_settings_schema::HudPreset::BalancedGaming);
    let base = profile.custom_snapshot();
    let snapshot = irori_settings_schema::CustomPresetSnapshot {
        orientation: base.orientation,
        hud_compact: base.hud_compact,
        ..Default::default()
    };
    profile.restore_custom_snapshot(&snapshot);
    profile.fps_use_label = true;
    let theme = irori_settings_schema::ThemeHudColors::default();
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &theme,
    );
    assert!(cache.is_empty);

    profile.fps = true;
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &theme,
    );
    assert!(!cache.is_empty);
}

#[test]
fn preview_places_vram_temp_and_mem_clock_on_vram_block() {
    let mut profile =
        MangoHudProfile::from_preset(irori_settings_schema::HudPreset::BalancedGaming);
    profile.vram = true;
    profile.gpu_mem_temp = true;
    profile.gpu_mem_clock = true;
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &irori_settings_schema::ThemeHudColors::default(),
    );
    let idx = cache
        .grid_rows
        .iter()
        .position(|r| r.label.as_ref() == "VRAM")
        .expect("VRAM row");
    let vram_row = &cache.grid_rows[idx];
    assert_eq!(vram_row.col2.as_ref().unwrap().value.as_ref(), "4.9");
    assert_eq!(vram_row.col2.as_ref().unwrap().unit.as_deref(), Some("GiB"));
    assert_eq!(vram_row.col3.as_ref().unwrap().value.as_ref(), "60°C");

    let clk_row = &cache.grid_rows[idx + 1];
    assert_eq!(clk_row.label.as_ref(), "");
    assert_eq!(clk_row.col2.as_ref().unwrap().value.as_ref(), "1324");
    assert_eq!(clk_row.col2.as_ref().unwrap().unit.as_deref(), Some("MHz"));
}

#[test]
fn preview_clamps_font_scale_for_live_display() {
    let mut profile = MangoHudProfile {
        font_scale: 0.5,
        ..Default::default()
    };
    let small = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &irori_settings_schema::ThemeHudColors::default(),
    );
    assert!((small.font_scale - 0.68).abs() < 1e-4);

    profile.font_scale = 1.4;
    let medium = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &irori_settings_schema::ThemeHudColors::default(),
    );
    assert!((medium.font_scale - 1.4).abs() < 1e-4);

    profile.font_scale = 2.0;
    let large = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &irori_settings_schema::ThemeHudColors::default(),
    );
    assert!((large.font_scale - 1.55).abs() < 1e-4);
}

#[test]
fn preview_truncates_long_gpu_and_cpu_labels_identically_in_vertical_and_horizontal() {
    let mut profile = MangoHudProfile::from_preset(HudPreset::BalancedGaming);
    let env = LinuxHudEnv {
        cpu_label: "R7 7800X3D".into(),
        gpus: vec![irori_runtime::hud::hardware_linux::DetectedGpu {
            slot: "0000:03:00.0".into(),
            vendor_id: "1002".into(),
            device_id: "73ff".into(),
            subvendor_id: None,
            subdevice_id: None,
            vram_bytes: Some(8 * 1024 * 1024 * 1024),
            display_name: "Radeon RX 6600/6600 XT/6600M".into(),
            short_label: "RX 6600/6600 XT/6600M".into(),
            is_dedicated: true,
        }],
        ..Default::default()
    };
    let theme = ThemeHudColors::default();
    let cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &env,
        &theme,
    );
    assert_eq!(cache.grid_rows[0].label.as_ref(), "RX 6600...");
    assert_eq!(cache.horizontal_segments[0].label.as_ref(), "RX 6600...");
    assert!(
        cache
            .grid_rows
            .iter()
            .any(|r| r.label.as_ref() == "R7 7800X3D")
    );
    assert!(
        cache
            .horizontal_segments
            .iter()
            .any(|s| s.label.as_ref() == "R7 7800X3D")
    );

    profile.gpu_label_override = "RX 6600 - TEST TEST TEST".into();
    profile.cpu_label_override = "Ryzen 7 7800X3D".into();
    let override_cache = build_cache(
        HudBackend::MangoHud,
        &profile,
        &MetalHudSettings::default(),
        &env,
        &theme,
    );
    assert_eq!(override_cache.grid_rows[0].label.as_ref(), "RX 6600...");
    assert_eq!(
        override_cache.horizontal_segments[0].label.as_ref(),
        "RX 6600..."
    );
    assert!(
        override_cache
            .grid_rows
            .iter()
            .any(|r| r.label.as_ref() == "Ryzen 7...")
    );
    assert!(
        override_cache
            .horizontal_segments
            .iter()
            .any(|s| s.label.as_ref() == "Ryzen 7...")
    );
}

#[test]
fn preview_hides_linux_only_items_and_uses_d3d12_on_rtss() {
    let profile = MangoHudProfile::from_preset(HudPreset::FullDiagnostics);
    let cache = build_cache(
        HudBackend::Rtss,
        &profile,
        &MetalHudSettings::default(),
        &LinuxHudEnv::default(),
        &ThemeHudColors::default(),
    );
    assert!(cache.grid_rows.iter().any(|r| r.label.as_ref() == "D3D12"));
    assert!(!cache.grid_rows.iter().any(|r| r.label.as_ref() == "VULKAN"));
    assert!(!cache.grid_rows.iter().any(|r| {
        r.col2
            .as_ref()
            .is_some_and(|c| c.value.as_ref() == "Mailbox")
            || r.col3
                .as_ref()
                .is_some_and(|c| c.value.as_ref() == "Mailbox")
    }));
    for forbidden in ["Proton 9.0", "NTSYNC", "FSR ON", "GAMEMODE ON"] {
        assert!(
            !cache.extras.iter().any(|e| e.value.as_ref() == forbidden),
            "Windows RTSS preview must not show Linux item {forbidden}"
        );
    }
    assert!(cache.extras.iter().any(|e| e.value.as_ref() == "HDR ON"));
}

#[test]
fn preview_minimal_preset_uses_compact_fps_and_frametime_without_api() {
    let profile = MangoHudProfile::from_preset(HudPreset::MinimalFps);
    for backend in [HudBackend::Rtss, HudBackend::MangoHud] {
        let cache = build_cache(
            backend,
            &profile,
            &MetalHudSettings::default(),
            &LinuxHudEnv::default(),
            &ThemeHudColors::default(),
        );
        assert!(cache.minimal_fps_frametime);
        assert!(!cache.minimal_fps_only);
        assert!(!cache.is_empty);
        assert_eq!(cache.fps_only_value.as_ref(), "120");
        assert_eq!(cache.frametime_value.as_ref(), "8.3");
    }
}
