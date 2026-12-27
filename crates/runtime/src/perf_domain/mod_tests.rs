use super::*;

#[test]
fn frame_gen_method_round_trips_and_filters_by_gpu() {
    let mut lsfg = LsfgSettings::default();
    let mut afmf = AfmfSettings::default();
    let mut sm = false;

    assert_eq!(
        active_frame_gen_method(&lsfg, &afmf, sm),
        FrameGenMethod::Off
    );

    apply_frame_gen_method(&mut lsfg, &mut afmf, Some(&mut sm), FrameGenMethod::Mako);
    assert_eq!(
        active_frame_gen_method(&lsfg, &afmf, sm),
        FrameGenMethod::Mako
    );
    assert_eq!(lsfg.multiplier, 2);
    assert_eq!(lsfg.target_fps, 120);

    apply_frame_gen_method(
        &mut lsfg,
        &mut afmf,
        Some(&mut sm),
        FrameGenMethod::SmoothMotion,
    );
    assert_eq!(
        active_frame_gen_method(&lsfg, &afmf, sm),
        FrameGenMethod::SmoothMotion
    );
    assert!(!lsfg.enabled && !afmf.enabled && sm);

    let amd_only = visible_frame_gen_methods(true, false, true, FrameGenMethod::Off);
    assert!(amd_only.contains(&FrameGenMethod::Afmf));
    assert!(!amd_only.contains(&FrameGenMethod::SmoothMotion));

    let keep_current = visible_frame_gen_methods(false, false, false, FrameGenMethod::Afmf);
    assert!(keep_current.contains(&FrameGenMethod::Afmf));
}

#[test]
fn fps_cap_options_preserves_custom_caps_sorted() {
    let caps = fps_cap_options(Some(171));
    let pos_165 = caps.iter().position(|c| *c == Some(165)).expect("165");
    let pos_171 = caps.iter().position(|c| *c == Some(171)).expect("171");
    let pos_180 = caps.iter().position(|c| *c == Some(180)).expect("180");
    assert!(pos_165 < pos_171 && pos_171 < pos_180);
}

#[test]
fn opti_fsr4_round_trips_all_modes() {
    for mode in OptiFsr4Mode::ALL {
        let (r4, r23, i8, gm) = apply_opti_fsr4(mode);
        assert_eq!(active_opti_fsr4(r4, r23, i8, gm), mode);
    }
}

#[test]
fn mirror_custom_presets_syncs_and_detects_no_op() {
    let mut global = GlobalHudSettings::default();
    let mut profile = MangoHudProfile::default();
    mark_custom_preset(&mut profile);
    assert!(mirror_custom_presets(&mut global, &mut profile));
    assert!(global.custom_preset.is_some());
    assert!(!mirror_custom_presets(&mut global, &mut profile));
}
