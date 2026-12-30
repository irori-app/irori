use super::*;

#[test]
fn emits_fixed_adaptive_and_spatial_scaling_vars() {
    let mut lsfg = LsfgSettings {
        enabled: true,
        layer: irori_settings_schema::LAYER_MAKO.into(),
        multiplier: 3,
        flow_scale: 75,
        gpu_headroom_percent: 10,
        dynamic_cadence_recovery: true, // suppressed when headroom > 0
        base_fps_cap: 60,
        refresh_threshold: 120,
        fg_model: "lossless-scaling".into(),
        ultra_performance: true,
        fp16_acceleration: false,
        live_fg_switch: false,
        preserve_swapchain_image_count: true,
        mailbox_presentation_compat: true,
        scaling_method: "ls1".into(),
        scaling_factor: 150,
        scaling_sharpness: 80,
        scaling_supersampling: true,
        overlay_style: "bar".into(),
        hdr_quality: "quality".into(),
        ..Default::default()
    };
    let mut env = EnvMap::new();
    apply_mako_env(&lsfg, &mut env);
    assert_eq!(env["MAKO_ENV"], "1");
    assert_eq!(env["MAKO_FRAME_GENERATION_MODEL"], "lossless-scaling");
    assert_eq!(env["MAKO_MULTIPLIER"], "3");
    assert_eq!(env["MAKO_FLOW_SCALE"], "0.75");
    assert_eq!(env["MAKO_GPU_HEADROOM_PERCENT"], "10");
    assert!(!env.contains_key("MAKO_DYNAMIC_CADENCE_RECOVERY"));
    assert_eq!(env["MAKO_BASE_FPS_CAP"], "60");
    assert_eq!(env["MAKO_FRAME_GENERATION_REFRESH_THRESHOLD"], "120");
    assert_eq!(env["MAKO_ULTRA_PERFORMANCE"], "1");
    assert_eq!(env["MAKO_NO_FP16"], "1");
    assert_eq!(env["MAKO_FRAME_GENERATION_PROVISIONED"], "0");
    assert_eq!(env["MAKO_SWAPCHAIN_IMAGE_COUNT_COMPATIBILITY"], "1");
    assert_eq!(env["MAKO_MAILBOX_PRESENTATION_COMPATIBILITY"], "1");
    assert_eq!(env["MAKO_SCALING_ENABLED"], "1");
    assert_eq!(env["MAKO_SCALING_METHOD"], "ls1");
    assert_eq!(env["MAKO_SCALING_FACTOR"], "1.50");
    assert_eq!(env["MAKO_SCALING_SHARPNESS"], "0.80");
    assert_eq!(env["MAKO_SCALING_SUPERSAMPLING"], "1");
    assert_eq!(env["MAKO_OVERLAY"], "1");
    assert_eq!(env["MAKO_OVERLAY_STYLE"], "bar");
    assert_eq!(env["MAKO_HDR_QUALITY"], "quality");

    lsfg.adaptive_mode = true;
    lsfg.target_fps = 144;
    lsfg.adaptive_max_multiplier = 4;
    lsfg.adaptive_target_refresh_rate = true;
    lsfg.adaptive_auto_base_fps_cap = false;
    lsfg.gpu_headroom_percent = 0;
    let mut adaptive = EnvMap::new();
    apply_mako_env(&lsfg, &mut adaptive);
    assert_eq!(adaptive["MAKO_ADAPTIVE"], "1");
    assert_eq!(adaptive["MAKO_TARGET_FPS"], "144");
    assert_eq!(adaptive["MAKO_ADAPTIVE_MAX_MULTIPLIER"], "4");
    assert_eq!(adaptive["MAKO_ADAPTIVE_TARGET_REFRESH_RATE"], "1");
    assert_eq!(adaptive["MAKO_ADAPTIVE_AUTO_BASE_FPS_CAP"], "0");
    assert_eq!(adaptive["MAKO_DYNAMIC_CADENCE_RECOVERY"], "1");
    assert!(!adaptive.contains_key("MAKO_MULTIPLIER"));

    lsfg.scaling_method = "native".into();
    let mut native_env = EnvMap::new();
    apply_mako_env(&lsfg, &mut native_env);
    assert_eq!(native_env["MAKO_SCALING_ENABLED"], "1");
    assert_eq!(native_env["MAKO_SCALING_METHOD"], "native");
    assert_eq!(native_env["MAKO_SCALING_SHARPNESS"], "0.80");
    assert!(!native_env.contains_key("MAKO_SCALING_FACTOR"));
    assert!(!native_env.contains_key("MAKO_SCALING_SUPERSAMPLING"));
}

#[test]
fn emits_lsfg_vk_v2_advanced_flags() {
    let lsfg = LsfgSettings {
        enabled: true,
        multiplier: 3,
        flow_scale: 85,
        performance_mode: true,
        fp16_acceleration: false,
        override_present_mode: false,
        preserve_swapchain_image_count: true,
        ..Default::default()
    };
    let mut env = EnvMap::new();
    apply_lsfg_vk_env(&lsfg, &mut env);
    assert_eq!(env["LSFGVK_ENV"], "1");
    assert_eq!(env["LSFGVK_MULTIPLIER"], "3");
    assert_eq!(env["LSFGVK_FLOW_SCALE"], "0.85");
    assert_eq!(env["LSFGVK_PERFORMANCE_MODE"], "1");
    assert_eq!(env["LSFGVK_NO_FP16"], "1");
    assert_eq!(env["LSFGVK_OVERRIDE_PRESENT_MODE"], "0");
    assert_eq!(env["LSFGVK_PRESERVE_SWAPCHAIN_IMAGE_COUNT"], "1");
    assert!(!env.contains_key("LSFGVK_MODEL"));
    assert!(!env.contains_key("LSFGVK_COLOR_SPACE"));
    assert!(!env.contains_key("LSFGVK_TRANSFER_FUNCTION"));
}

#[test]
fn emits_lsfg_vk_2_1_model_and_hdr_vars() {
    let lsfg_hdr = LsfgSettings {
        enabled: true,
        lsfg_model: irori_settings_schema::LSFG_MODEL_4_0.into(),
        performance_mode: true, // ignored for explicit LSFG 4.0
        color_space: irori_settings_schema::LSFG_COLOR_SPACE_SCRGB.into(),
        transfer_function: irori_settings_schema::LSFG_TRANSFER_LINEAR.into(),
        ..Default::default()
    };
    let mut env = EnvMap::new();
    apply_lsfg_vk_env(&lsfg_hdr, &mut env);
    assert_eq!(env["LSFGVK_MODEL"], "lsfg-4.0");
    assert_eq!(env["LSFGVK_COLOR_SPACE"], "scrgb");
    assert_eq!(env["LSFGVK_TRANSFER_FUNCTION"], "linear");
    assert!(!env.contains_key("LSFGVK_PERFORMANCE_MODE"));

    let lsfg_31 = LsfgSettings {
        enabled: true,
        lsfg_model: irori_settings_schema::LSFG_MODEL_3_1.into(),
        performance_mode: true,
        color_space: irori_settings_schema::LSFG_COLOR_SPACE_HDR10.into(),
        transfer_function: irori_settings_schema::LSFG_TRANSFER_PQ.into(),
        ..Default::default()
    };
    let mut env31 = EnvMap::new();
    apply_lsfg_vk_env(&lsfg_31, &mut env31);
    assert_eq!(env31["LSFGVK_MODEL"], "lsfg-3.1");
    assert_eq!(env31["LSFGVK_PERFORMANCE_MODE"], "1");
    assert_eq!(env31["LSFGVK_COLOR_SPACE"], "hdr10");
    assert_eq!(env31["LSFGVK_TRANSFER_FUNCTION"], "pq");
}

#[test]
fn merges_implicit_layer_path_without_duplicates() {
    let dir = Path::new("/home/u/.local/share/mako-render/vulkan/vkbasalt.d");
    assert_eq!(
        merge_implicit_layer_path(None, dir),
        "/home/u/.local/share/mako-render/vulkan/vkbasalt.d"
    );
    assert_eq!(
        merge_implicit_layer_path(Some("/usr/share/vulkan/implicit_layer.d"), dir),
        "/usr/share/vulkan/implicit_layer.d:/home/u/.local/share/mako-render/vulkan/vkbasalt.d"
    );
    assert_eq!(
        merge_implicit_layer_path(
            Some("/a:/home/u/.local/share/mako-render/vulkan/vkbasalt.d:/b"),
            dir
        ),
        "/a:/home/u/.local/share/mako-render/vulkan/vkbasalt.d:/b"
    );
}
