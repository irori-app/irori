//! Resolve the palette's registered entries against live settings.
use gpui_kit::{App, SharedString};
use irori_ui::i18n::t;
use irori_ui::models;
use serde_json::Value;

use crate::catalog::*;
use crate::sections::SettingsSection;
use crate::value::{bool_at, get_path, value_to_text};
use crate::{CustomKind, FieldKind, TextKind, find};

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
                CustomKind::Percent => match val.and_then(Value::as_f64) {
                    Some(v) => Some(format!("{v:.0}%").into()),
                    None if spec.path == "iroriBigPicture.backdropOpacity" => {
                        Some(t("settings.option.bp_backdrop_opacity.auto"))
                    }
                    None => None,
                },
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
                    let mode = irori_settings_schema::TrayIconMode::from_flags(
                        bool_at(&snapshot, "noTrayIcon"),
                        bool_at(&snapshot, "darkTrayIcon"),
                        bool_at(&snapshot, "iroriGenericTrayIcon"),
                        irori_core::HostPlatform::current(),
                    );
                    Some(match mode {
                        irori_settings_schema::TrayIconMode::Off => {
                            t("settings.option.tray_icon.off")
                        }
                        irori_settings_schema::TrayIconMode::Show => {
                            t("settings.option.tray_icon.show")
                        }
                        irori_settings_schema::TrayIconMode::Generic => {
                            t("settings.option.tray_icon.generic")
                        }
                        irori_settings_schema::TrayIconMode::Silhouette => {
                            t("settings.option.tray_icon.silhouette")
                        }
                    })
                }
                CustomKind::ControllerProfile => {
                    let s = val.and_then(Value::as_str).unwrap_or_default().trim();
                    if s.is_empty() {
                        Some(t("settings.field.controller_profile.follow_global"))
                    } else if s == irori_settings_schema::controller_prefs::GAME_PROFILE_OFF {
                        Some(t("settings.field.controller_profile.off"))
                    } else if s == irori_settings_schema::controller_prefs::DEFAULT_GAME_PROFILE_ID
                    {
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

pub fn synthetic_toggle_state(path: &str, cx: &App) -> Option<bool> {
    let app = &models(cx).settings.read(cx).app;
    match path {
        HIGHLIGHT_CHANGED_PATH => Some(app.ui.highlight_changed_settings),
        APP_UPDATES_PATH => Some(app.check_for_app_updates),
        SHARE_PROTON_STEAM_PATH if cfg!(target_os = "linux") => Some(app.download_proton_to_steam),
        SYSTEM_ACCENT_PATH => Some(app.ui.system_accent),
        HUD_ENABLED_PATH if SettingsSection::PerformanceHud.supported_on_host() => {
            let legacy = match irori_settings_schema::HudBackend::current() {
                irori_settings_schema::HudBackend::MangoHud => app.game.show_mangohud,
                irori_settings_schema::HudBackend::MetalHud => app.game.show_fps,
                irori_settings_schema::HudBackend::Rtss
                | irori_settings_schema::HudBackend::Unsupported => false,
            };
            Some(app.hud.mode != irori_settings_schema::GlobalHudMode::Off || legacy)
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
