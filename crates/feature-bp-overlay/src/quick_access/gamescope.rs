//! Gamescope and Anatase Quick Access summary helpers isolated to minimize
//! overlap with `quick_access/actions.rs` and `quick_access/rows/system.rs`.

use gpui_kit::SharedString;
use irori_settings_schema::{AfmfSettings, GamescopeSettings, LsfgSettings};
use irori_ui_bigpicture::types::{FrameGenMethod, active_frame_gen_method};

/// Summary label for the Quick Access Upscaling card (`Gamescope FSR/NIS/SGSR`,
/// refresh rate when configured, or `OptiScaler` when Gamescope is off).
pub(super) fn quick_upscaling_summary(gs: &GamescopeSettings) -> SharedString {
    if !gs.is_enabled() {
        return "OptiScaler".into();
    }
    let mut parts = Vec::new();
    if gs.enable_upscaling && !gs.upscale_method.is_empty() {
        parts.push(format!("Gamescope {}", gs.upscale_method.to_uppercase()));
    } else {
        parts.push("Gamescope".to_string());
    }
    if let Some(hz) = gs.parsed_refresh_rate() {
        parts.push(format!("{hz} Hz"));
    }
    parts.join(" · ").into()
}

/// Summary label and active flag for the Quick Access Frame Generation card,
/// surfacing Anatase Gamescope 2x FG when active without external FG.
pub(super) fn quick_frame_gen_summary(
    gs: &GamescopeSettings,
    lsfg: &LsfgSettings,
    afmf: &AfmfSettings,
    off: SharedString,
) -> (SharedString, bool) {
    let method = active_frame_gen_method(lsfg, afmf);
    match method {
        FrameGenMethod::Off if gs.is_enabled() && gs.enable_frame_gen => {
            ("Anatase 2x".into(), true)
        }
        FrameGenMethod::Off => (off, false),
        FrameGenMethod::LsfgVk => (format!("LSFG-VK {}x", lsfg.multiplier.max(2)).into(), true),
        FrameGenMethod::Mako if lsfg.adaptive_mode => {
            (format!("MAKO {} FPS", lsfg.target_fps.max(60)).into(), true)
        }
        FrameGenMethod::Mako => (format!("MAKO {}x", lsfg.multiplier.max(2)).into(), true),
        FrameGenMethod::Afmf => ("AFMF".into(), true),
        FrameGenMethod::SmoothMotion => ("Smooth Motion".into(), true),
    }
}
