//! Proton display, upscaler upgrade, and Reflex environment variables shared
//! with Steam Launch Options composition on Linux.

use irori_core::GameSettings;

use crate::env::EnvMap;

/// Proton display, upscaler upgrade, and Reflex environment variables that
/// apply identically to Proton launches and Steam Launch Options on Linux.
///
/// Leaves out disabled-default keys (such as `WINE_FULLSCREEN_FSR=0`) so Steam
/// Launch Options stay clean when nothing is enabled.
pub fn proton_display_and_upscaler_env(gs: &GameSettings, gamescope_active: bool) -> EnvMap {
    let mut env = EnvMap::new();
    if gs.enable_fsr {
        env.insert("WINE_FULLSCREEN_FSR".into(), "1".into());
        let strength = gs
            .max_sharpness
            .map(|s| s.to_string())
            .unwrap_or_else(|| "2".into());
        env.insert("WINE_FULLSCREEN_FSR_STRENGTH".into(), strength);
    }
    if gs.enable_wine_wayland && !gamescope_active {
        env.insert("PROTON_ENABLE_WAYLAND".into(), "1".into());
        if gs.enable_hdr {
            env.insert("PROTON_ENABLE_HDR".into(), "1".into());
        }
    }
    for (on, key) in [
        (gs.dlss_upgrade, "PROTON_DLSS_UPGRADE"),
        (gs.dlss_indicator, "PROTON_DLSS_INDICATOR"),
        (gs.fsr4_rdna3_upgrade, "PROTON_FSR4_RDNA3_UPGRADE"),
        (
            gs.fsr4_upgrade && !gs.fsr4_rdna3_upgrade,
            "PROTON_FSR4_UPGRADE",
        ),
        (gs.xess_upgrade, "PROTON_XESS_UPGRADE"),
    ] {
        if on {
            env.insert(key.into(), "1".into());
        }
    }
    if gs.nvidia_reflex
        && gs.auto_install_dxvk_nvapi
        && !gs
            .environment_options
            .iter()
            .any(|v| v.key.trim() == "DXVK_NVAPI_VKREFLEX")
    {
        env.insert("DXVK_NVAPI_VKREFLEX".into(), "1".into());
    }
    env
}
