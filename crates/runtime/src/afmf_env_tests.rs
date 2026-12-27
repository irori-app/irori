use super::*;

#[test]
fn default_afmf_only_emits_enable_flag() {
    let afmf = AfmfSettings {
        enabled: true,
        ..Default::default()
    };
    let mut env = EnvMap::new();
    apply_afmf_env(&afmf, &mut env);
    assert_eq!(env.len(), 1);
    assert_eq!(env["AFMF_ENABLE"], "1");
}

#[test]
fn emits_all_non_default_afmf_variables() {
    let afmf = AfmfSettings {
        enabled: true,
        performance_mode: "performance".into(),
        search_mode: "high".into(),
        fast_motion_response: "repeat".into(),
        frame_pacing: false,
        gpu_governor: false,
        present_mode: "keep".into(),
        min_fps: 45,
        hud_detect: false,
        gamescope_compat: true,
        direct_ingest: false,
        direct_output: true,
        async_compute: false,
        extra_images: 4,
        static_block_sad: 0,
        log_level: "2".into(),
        profiling_timers: true,
    };
    let mut env = EnvMap::new();
    apply_afmf_env(&afmf, &mut env);
    assert_eq!(env["AFMF_ENABLE"], "1");
    assert_eq!(env["AFMF_PERFORMANCE_MODE"], "performance");
    assert_eq!(env["AFMF_SEARCH_MODE"], "high");
    assert_eq!(env["AFMF_FAST_MOTION_RESPONSE"], "repeat");
    assert_eq!(env["AFMF_PACING"], "0");
    assert_eq!(env["AFMF_GOVERNOR"], "0");
    assert_eq!(env["AFMF_PRESENT_MODE"], "keep");
    assert_eq!(env["AFMF_MIN_FPS"], "45");
    assert_eq!(env["AFMF_HUD_DETECT"], "0");
    assert_eq!(env["AFMF_GAMESCOPE"], "1");
    assert_eq!(env["AFMF_DIRECT_INGEST"], "0");
    assert_eq!(env["AFMF_DIRECT_OUTPUT"], "1");
    assert_eq!(env["AFMF_ASYNC"], "0");
    assert_eq!(env["AFMF_EXTRA_IMAGES"], "4");
    assert_eq!(env["AFMF_STATIC_BLOCK_SAD"], "0");
    assert_eq!(env["AFMF_LOG"], "2");
    assert_eq!(env["AFMF_PROFILE"], "1");
}

#[test]
fn legacy_log_level_names_map_to_numeric_upstream_values() {
    for (legacy, expected) in [("warn", "1"), ("info", "2"), ("debug", "3")] {
        let afmf = AfmfSettings {
            enabled: true,
            log_level: legacy.into(),
            ..Default::default()
        };
        let mut env = EnvMap::new();
        apply_afmf_env(&afmf, &mut env);
        assert_eq!(env["AFMF_LOG"], expected);
    }
}
