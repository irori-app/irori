//! Gamescope Quick Access summary helper isolated to minimize overlap with
//! `quick_access/actions.rs` and `quick_access/rows/system.rs`.

use gpui_kit::SharedString;
use irori_settings_schema::GamescopeSettings;

/// Summary label for the Quick Access Upscaling card (`Gamescope FSR/NIS`,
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
