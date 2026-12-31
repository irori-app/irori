use super::*;

#[test]
fn perf_tab_wraps_in_both_directions() {
    assert_eq!(PerfTab::Hud.step_in(&PerfTab::ALL, 1), PerfTab::FrameGen);
    assert_eq!(PerfTab::Hud.step_in(&PerfTab::ALL, -1), PerfTab::System);
    assert_eq!(PerfTab::System.step_in(&PerfTab::ALL, 1), PerfTab::Hud);
    assert_eq!(PerfTab::visible(true), &[PerfTab::Hud, PerfTab::System]);
    assert_eq!(
        PerfTab::Hud.step_in(PerfTab::visible(true), 1),
        PerfTab::System
    );
    assert_eq!(
        PerfTab::System.step_in(PerfTab::visible(true), 1),
        PerfTab::Hud
    );
}

#[test]
fn stepping_helpers_clamp_and_wrap() {
    assert_eq!(step_studio_fps_limit(None, 1), Some(30));
    assert_eq!(step_studio_fps_limit(Some(240), 1), None);
    assert_eq!(step_studio_fps_limit(None, -1), Some(240));

    assert!((step_font_scale(1.0, 1) - 1.15).abs() < 0.001);
    assert!((step_font_scale(1.50, 1) - 1.50).abs() < 0.001);
    assert!((step_font_scale(0.75, -1) - 0.75).abs() < 0.001);

    assert!((step_bg_alpha(0.5, 1) - 0.6).abs() < 0.001);
    assert!((step_bg_alpha(0.0, -1) - 0.0).abs() < 0.001);
    assert!((step_bg_alpha(1.0, 1) - 1.0).abs() < 0.001);

    assert_eq!(step_flow_scale(100, -1), 95);
    assert_eq!(step_flow_scale(25, -1), 25);
    assert_eq!(step_flow_scale(100, 1), 100);
    assert_eq!(step_percent_clamped(0, 5, -1), 0);
    assert_eq!(step_percent_clamped(95, 10, 1), 100);
    assert_eq!(step_opti_latency_flex(false, 0, 1), (true, 0));
    assert_eq!(step_opti_latency_flex(true, 0, 1), (true, 1));
    assert_eq!(step_opti_latency_flex(true, 1, 1), (false, 0));
    assert_eq!(step_str_slice(&OPTI_DX12_UPSCALERS, "auto", 1), "xess");
    assert_eq!(step_str_slice(&OPTI_DX12_UPSCALERS, "dlss", 1), "auto");
    assert_eq!(step_str_slice(&OPTI_DX11_UPSCALERS, "fsr22", 1), "dlss");
    assert_eq!(active_opti_fsr4(false, false, false, 0), OptiFsr4Mode::Off);
    assert_eq!(active_opti_fsr4(true, false, false, 0), OptiFsr4Mode::Rdna4);
    assert_eq!(
        active_opti_fsr4(false, false, true, 0),
        OptiFsr4Mode::Rdna23
    );
    assert_eq!(
        active_opti_fsr4(false, true, true, 4),
        OptiFsr4Mode::Int8Lite
    );
    assert_eq!(
        apply_opti_fsr4(OptiFsr4Mode::Rdna23),
        (false, true, true, 2)
    );
    assert_eq!(
        apply_opti_fsr4(OptiFsr4Mode::Int8Lite),
        (false, true, true, 4)
    );
    assert_eq!(OptiFsr4Mode::Rdna23.step(1), OptiFsr4Mode::Int8Lite);
    assert_eq!(OptiFsr4Mode::Int8Lite.step(1), OptiFsr4Mode::Off);
    assert_eq!(step_gamescope_resolution("", "", 1), ("1280", "720"));
    assert_eq!(step_gamescope_resolution("1280", "720", 1), ("1280", "800"));
    assert_eq!(step_gamescope_resolution("1280", "800", 1), ("1600", "900"));
    assert_eq!(step_gamescope_resolution("2560", "1440", 1), ("", ""));
    assert_eq!(step_gamescope_resolution("", "", -1), ("2560", "1440"));
}

#[test]
fn gamescope_scaler_options_ignores_stale_sgsr_when_upscaling_is_disabled() {
    // Mainline Gamescope with upscaling disabled must NOT expose SGSR even if stale upscale_method == "sgsr".
    let disabled_stale = gamescope_scaler_options(false, false, "sgsr");
    assert_eq!(disabled_stale, &GAMESCOPE_SCALERS);
    assert_eq!(disabled_stale.get(3).copied(), Some("integer"));
    assert_eq!(disabled_stale.get(4).copied(), Some("stretch"));

    // Active SGSR on mainline stays selectable so user sees current value.
    assert_eq!(
        gamescope_scaler_options(false, true, "sgsr"),
        &GAMESCOPE_SCALERS_WITH_SGSR
    );
    // Anatase host always offers SGSR.
    assert_eq!(
        gamescope_scaler_options(true, false, "fsr"),
        &GAMESCOPE_SCALERS_WITH_SGSR
    );
}

#[test]
fn frame_gen_method_switching_and_row_filtering() {
    let mut lsfg = LsfgSettings::default();
    let mut afmf = AfmfSettings::default();
    let missing = FrameGenToolStatus::default();
    let installed = FrameGenToolStatus {
        lsfg_vk_installed: true,
        afmf_installed: true,
        ..Default::default()
    };

    assert_eq!(active_frame_gen_method(&lsfg, &afmf), FrameGenMethod::Off);
    assert_eq!(
        frame_gen_rows(&lsfg, &afmf, &missing),
        vec![PerfRow::FgMethod]
    );

    apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::LsfgVk);
    assert_eq!(
        active_frame_gen_method(&lsfg, &afmf),
        FrameGenMethod::LsfgVk
    );
    assert!(
        frame_gen_rows(&lsfg, &afmf, &missing)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::LsfgVk))
    );
    assert!(
        !frame_gen_rows(&lsfg, &afmf, &installed)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::LsfgVk))
    );
    let lsfg_rows = frame_gen_rows(&lsfg, &afmf, &installed);
    assert!(lsfg_rows.contains(&PerfRow::LsfgModel));
    assert!(lsfg_rows.contains(&PerfRow::LsfgHdr));
    assert!(lsfg_rows.contains(&PerfRow::LsfgPerfMode));

    lsfg.lsfg_model = irori_settings_schema::LSFG_MODEL_4_0.into();
    assert!(!frame_gen_rows(&lsfg, &afmf, &installed).contains(&PerfRow::LsfgPerfMode));
    let mut with_update = installed.clone();
    with_update.lsfg_vk_update_available = Some("2.1.0".into());
    assert!(
        frame_gen_rows(&lsfg, &afmf, &with_update)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::LsfgVk))
    );
    lsfg.lsfg_model.clear();

    apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::Mako);
    lsfg.adaptive_mode = true;
    lsfg.scaling_method = "fsr".into();
    let mako_rows = frame_gen_rows(&lsfg, &afmf, &installed);
    assert!(mako_rows.contains(&PerfRow::MakoTargetFps));
    assert!(!mako_rows.contains(&PerfRow::LsfgMultiplier));
    assert!(mako_rows.contains(&PerfRow::MakoScalingSharpness));

    apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::Afmf);
    assert!(!lsfg.enabled && afmf.enabled);
    assert!(
        frame_gen_rows(&lsfg, &afmf, &missing)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::Afmf))
    );
    assert!(
        !frame_gen_rows(&lsfg, &afmf, &installed)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::Afmf))
    );
    let mut afmf_update = installed.clone();
    afmf_update.afmf_update_available = Some("1.4.0".into());
    assert!(
        frame_gen_rows(&lsfg, &afmf, &afmf_update)
            .contains(&PerfRow::FgInstall(FrameGenInstallKind::Afmf))
    );
}

#[test]
fn rtss_status_card_copy_covers_all_five_states_without_install_action() {
    use irori_services_media_tuning::rtss::shared_memory::RtssAccessState;
    use irori_services_media_tuning::rtss::{RtssState, RtssStatusSnapshot};
    use std::path::PathBuf;

    let ext = Some(PathBuf::from(
        r"C:\Program Files (x86)\RivaTuner Statistics Server",
    ));

    let cases = [
        (
            RtssStatusSnapshot::from_probes(
                None,
                String::new(),
                RtssAccessState::NotRunning,
                None,
                false,
                false,
                false,
            ),
            RtssState::NotInstalled,
            false,
        ),
        (
            RtssStatusSnapshot::from_probes(
                ext.clone(),
                String::new(),
                RtssAccessState::NotRunning,
                None,
                false,
                false,
                false,
            ),
            RtssState::InstalledNotRunning,
            false,
        ),
        (
            RtssStatusSnapshot::from_probes(
                ext.clone(),
                String::new(),
                RtssAccessState::Connected,
                Some(false),
                false,
                false,
                false,
            ),
            RtssState::RunningStandard,
            true,
        ),
        (
            RtssStatusSnapshot::from_probes(
                ext.clone(),
                String::new(),
                RtssAccessState::ElevationBlocked,
                Some(true),
                false,
                false,
                false,
            ),
            RtssState::RunningElevated,
            false,
        ),
        (
            RtssStatusSnapshot::from_probes(
                ext.clone(),
                String::new(),
                RtssAccessState::Connected,
                Some(true),
                true,
                false,
                false,
            ),
            RtssState::RunningElevated,
            true,
        ),
        (
            RtssStatusSnapshot::from_probes(
                ext,
                String::new(),
                RtssAccessState::Connected,
                Some(false),
                true,
                false,
                false,
            ),
            RtssState::ElevationMismatchForGame,
            false,
        ),
    ];

    for (snap, expected_state, expected_healthy) in cases {
        assert_eq!(snap.state, expected_state);
        let (title, desc, action, healthy) = rows::rtss_status_card_copy(&snap);
        assert!(!title.is_empty());
        assert!(!desc.is_empty());
        assert!(!action.is_empty());
        assert_eq!(healthy, expected_healthy);
    }
}
