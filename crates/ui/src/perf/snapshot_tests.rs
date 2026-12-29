use super::*;
use irori_core::LAYER_MAKO;

fn base_snapshot() -> PerfSnapshot {
    PerfSnapshot {
        hud_enabled: false,
        hud_profile: MangoHudProfile::default(),
        rtss_frame_pacing: irori_core::RtssFramePacing::default(),
        rtss_max_precision: false,
        lsfg: LsfgSettings::default(),
        afmf: AfmfSettings::default(),
        smooth_motion: false,
        vkbasalt: VkBasaltSettings::default(),
        gamescope: GamescopeSettings::default(),
        optiscaler: OptiscalerDefaults::default(),
        fsr4_upgrade: false,
        fsr4_rdna3_upgrade: false,
        xess_upgrade: false,
        amd_anti_lag: false,
        mesa_glthread: false,
        game_mode: false,
        bg_mute: false,
        bg_fps_cap: 0,
        bg_pause_playtime: false,
    }
}

#[test]
fn detect_conflicts_flags_gamescope_uncapped_and_missing_mako() {
    let mut snap = base_snapshot();
    snap.lsfg.enabled = true;
    snap.lsfg.layer = LAYER_MAKO.into();
    snap.gamescope.enabled = Some(true);
    let status = FrameGenToolStatus::default();

    let conflicts = detect_conflicts(&snap, &status);
    assert!(conflicts.contains(&PerfConflict::GamescopeAndFrameGen));
    assert!(conflicts.contains(&PerfConflict::FrameGenUncapped));
    assert!(conflicts.contains(&PerfConflict::MakoNotInstalled));
    assert!(!conflicts.contains(&PerfConflict::LsfgMissingDll));
}
