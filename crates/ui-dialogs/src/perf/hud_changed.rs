//! Pure helpers detecting whether global or per-game HUD settings differ from
//! defaults (for "Highlight changed settings" mode).

use irori_core::Runner;
use irori_settings_schema::{AppSettings, GameSettingsOverrides, GlobalHudMode, HudBackend};

/// Whether the global HUD settings differ from Irori's default for the active
/// platform backend.
pub fn hud_changed(app: &AppSettings) -> bool {
    match HudBackend::current() {
        HudBackend::Unsupported => false,
        HudBackend::MangoHud => {
            app.hud.mode != GlobalHudMode::Off || app.game.show_mangohud || app.game.show_fps
        }
        HudBackend::MetalHud => app.hud.mode == GlobalHudMode::IroriProfile || app.game.show_fps,
        HudBackend::Rtss => app.hud.mode == GlobalHudMode::IroriProfile,
    }
}

/// Whether `overrides` effectively override `iroriGameHud` relative to `app`'s
/// defaults for `runner`.
pub fn game_hud_overridden(
    app: &AppSettings,
    runner: Runner,
    overrides: &GameSettingsOverrides,
) -> bool {
    let mut defaults = app.game.clone();
    defaults.sandbox = app.store_sandbox_for(&runner);
    let Ok(serde_json::Value::Object(d)) = serde_json::to_value(&defaults) else {
        return false;
    };
    let effective = serde_json::to_value(overrides.apply(&defaults)).unwrap_or_default();
    overrides.0.contains_key("iroriGameHud")
        && d.get("iroriGameHud") != effective.get("iroriGameHud")
}
