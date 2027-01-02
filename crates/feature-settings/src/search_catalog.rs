//! Expose registry previews and apply explicit commands from the palette.
use crate::registry::find;
use crate::value::with_path;
use gpui_kit::{App, Window};
pub use irori_settings_registry::catalog::*;
use irori_settings_registry::preview::synthetic_toggle_state;
pub use irori_settings_registry::preview::{current_value_preview, toggle_state};
use irori_settings_schema::{GlobalHudMode, HudBackend};
use irori_ui::backend;
use serde_json::Value;

/// Flip an editable app toggle setting in place (used by the command palette
/// preview pane) and return the new effective state.
pub fn toggle_app_setting(path: &str, window: &mut Window, cx: &mut App) -> Option<bool> {
    if let Some(current) = synthetic_toggle_state(path, cx) {
        let next = !current;
        let b = backend(cx);
        b.settings.update_app(|s| match path {
            HIGHLIGHT_CHANGED_PATH => s.ui.highlight_changed_settings = next,
            APP_UPDATES_PATH => s.check_for_app_updates = next,
            SHARE_PROTON_STEAM_PATH => s.download_proton_to_steam = next,
            SYSTEM_ACCENT_PATH => s.ui.system_accent = next,
            HUD_ENABLED_PATH => {
                if next {
                    s.hud.mode = GlobalHudMode::IroriProfile;
                } else {
                    s.hud.mode = GlobalHudMode::Off;
                    s.game.show_mangohud = false;
                    if HudBackend::current() == HudBackend::MetalHud {
                        s.game.show_fps = false;
                    }
                }
            }
            _ => {}
        });
        if path == SYSTEM_ACCENT_PATH {
            irori_ui::theme::apply(&b.settings.app().ui, Some(window), cx);
        }
        return Some(next);
    }
    let spec = find(path)?;
    let current = toggle_state(path, cx)?;
    let next_effective = !current;
    let raw_next = next_effective ^ spec.inverted;
    let b = backend(cx);
    let clearing_motion = path == "iroriUi.reduceMotion" && !next_effective;
    let clearing_start_maximized = path == "iroriUi.startMaximized" && !next_effective;
    let mut ok = false;
    b.settings.update_app(|s| {
        if let Ok(mut updated) = with_path(s, path, Value::Bool(raw_next)) {
            if clearing_motion {
                updated.disable_animations = false;
            }
            if clearing_start_maximized {
                updated.ui.window_maximized = false;
            }
            *s = updated;
            ok = true;
        }
    });
    if ok && path.starts_with("iroriUi.") {
        irori_ui::theme::apply(&b.settings.app().ui, Some(window), cx);
    }
    ok.then_some(next_effective)
}
