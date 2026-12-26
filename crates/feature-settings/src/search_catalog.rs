//! Resolve the palette's registered entries against live settings.
use gpui_kit::{App, SharedString, Window};
use irori_ui::i18n::t;
use irori_ui::{backend, models};
use serde_json::Value;

use crate::registry::{CustomKind, FieldKind, TextKind, find};
use crate::value::{bool_at, get_path, value_to_text, with_path};
use crate::view::SettingsSection;
pub use irori_settings_registry::catalog::*;

/// Short read-only preview of a setting's current value for the palette preview
/// pane. Secrets are never revealed.
pub fn current_value_preview(path: &str, cx: &App) -> Option<SharedString> {
    if let Some(on) = synthetic_toggle_state(path, cx) {
        return Some(if on {
            t("settings.preview.on")
        } else {
            t("settings.preview.off")
        });
    }
    let spec = find(path)?;
    let app = models(cx).settings.read(cx).app.clone();
    let snapshot = serde_json::to_value(&app).ok()?;
    match spec.kind {
        FieldKind::Toggle => Some(if bool_at(&snapshot, spec.path) ^ spec.inverted {
            t("settings.preview.on")
        } else {
            t("settings.preview.off")
        }),
        FieldKind::Choice(options) => {
            let val = get_path(&snapshot, spec.path).unwrap_or(&Value::Null);
            options
                .iter()
                .find(|o| o.value.matches(val))
                .map(|o| o.label.text())
        }
        FieldKind::Text(TextKind::Secret) => None,
        FieldKind::Text(_) => {
            let text = value_to_text(get_path(&snapshot, spec.path));
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string().into())
        }
        FieldKind::Custom(kind) => {
            let val = get_path(&snapshot, spec.path);
            match kind {
                CustomKind::FontSize => {
                    let v = val.and_then(Value::as_f64)?;
                    Some(format!("{:.0}%", v / 16.0 * 100.0).into())
                }
                CustomKind::Percent => {
                    let v = val.and_then(Value::as_f64)?;
                    Some(format!("{v:.0}%").into())
                }
                CustomKind::ThemeName | CustomKind::FontFamily => {
                    let s = val.and_then(Value::as_str).unwrap_or_default().trim();
                    if s.is_empty() {
                        Some(t("settings.preview.default"))
                    } else {
                        Some(s.to_string().into())
                    }
                }
                CustomKind::AccentColor | CustomKind::GpuCard | CustomKind::HiddenGpu => {
                    let s = val.and_then(Value::as_str).unwrap_or_default().trim();
                    (!s.is_empty()).then(|| s.to_string().into())
                }
                CustomKind::WineVersion => {
                    let name = val
                        .and_then(|v| v.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim();
                    (!name.is_empty()).then(|| name.to_string().into())
                }
                CustomKind::TrayIcon => {
                    let mode = irori_core::TrayIconMode::from_flags(
                        bool_at(&snapshot, "noTrayIcon"),
                        bool_at(&snapshot, "darkTrayIcon"),
                        bool_at(&snapshot, "iroriGenericTrayIcon"),
                        irori_core::HostPlatform::current(),
                    );
                    Some(match mode {
                        irori_core::TrayIconMode::Off => t("settings.option.tray_icon.off"),
                        irori_core::TrayIconMode::Show => t("settings.option.tray_icon.show"),
                        irori_core::TrayIconMode::Generic => t("settings.option.tray_icon.generic"),
                        irori_core::TrayIconMode::Silhouette => {
                            t("settings.option.tray_icon.silhouette")
                        }
                    })
                }
                CustomKind::ControllerProfile => {
                    let s = val.and_then(Value::as_str).unwrap_or_default().trim();
                    if s.is_empty() {
                        Some(t("settings.field.controller_profile.follow_global"))
                    } else if s == irori_core::controller_prefs::GAME_PROFILE_OFF {
                        Some(t("settings.field.controller_profile.off"))
                    } else if s == irori_core::controller_prefs::DEFAULT_GAME_PROFILE_ID {
                        Some(t("settings.controller_map.games.profile_default"))
                    } else {
                        Some(s.to_string().into())
                    }
                }
                CustomKind::ScControllerProfile => {
                    let s = val.and_then(Value::as_str).unwrap_or_default().trim();
                    if s.is_empty() {
                        Some(t("settings.field.sc_controller_profile.none"))
                    } else {
                        Some(s.to_string().into())
                    }
                }
                CustomKind::VirtualXboxPad => Some(match val.and_then(Value::as_bool) {
                    None => t("settings.field.controller_profile.follow_global"),
                    Some(true) => t("settings.preview.on"),
                    Some(false) => t("settings.preview.off"),
                }),
                _ => None,
            }
        }
        FieldKind::Action(_) | FieldKind::Panel(_) => None,
    }
}

fn synthetic_toggle_state(path: &str, cx: &App) -> Option<bool> {
    let app = &models(cx).settings.read(cx).app;
    match path {
        HIGHLIGHT_CHANGED_PATH => Some(app.ui.highlight_changed_settings),
        APP_UPDATES_PATH => Some(app.check_for_app_updates),
        SHARE_PROTON_STEAM_PATH if cfg!(target_os = "linux") => Some(app.download_proton_to_steam),
        SYSTEM_ACCENT_PATH => Some(app.ui.system_accent),
        HUD_ENABLED_PATH if SettingsSection::PerformanceHud.supported_on_host() => {
            let legacy = match irori_core::HudBackend::current() {
                irori_core::HudBackend::MangoHud => app.game.show_mangohud,
                irori_core::HudBackend::MetalHud => app.game.show_fps,
                irori_core::HudBackend::Rtss | irori_core::HudBackend::Unsupported => false,
            };
            Some(app.hud.mode != irori_core::GlobalHudMode::Off || legacy)
        }
        _ => None,
    }
}

/// Current boolean state of an editable app toggle setting, or `None` when
/// `path` is not a host-supported toggle field.
pub fn toggle_state(path: &str, cx: &App) -> Option<bool> {
    if let Some(state) = synthetic_toggle_state(path, cx) {
        return Some(state);
    }
    let spec = find(path)?;
    if !available_in_app(spec) || !matches!(spec.kind, FieldKind::Toggle) {
        return None;
    }
    let app = models(cx).settings.read(cx).app.clone();
    let snapshot = serde_json::to_value(&app).ok()?;
    Some(bool_at(&snapshot, spec.path) ^ spec.inverted)
}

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
                    s.hud.mode = irori_core::GlobalHudMode::IroriProfile;
                } else {
                    s.hud.mode = irori_core::GlobalHudMode::Off;
                    s.game.show_mangohud = false;
                    if irori_core::HudBackend::current() == irori_core::HudBackend::MetalHud {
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
