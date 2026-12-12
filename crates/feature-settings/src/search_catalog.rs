//! Metadata exported from the settings registry and layout so the shell's
//! global search can index every host-supported setting and sub-tab without
//! duplicating field tables.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString, Window};
use irori_ui::backend;
use irori_ui::i18n::t;
use irori_ui::models;
use serde_json::Value;

use crate::i18n::english;
use crate::layout::{ADVANCED_TABS, BACKUP_TABS, CONTROLLER_TABS, GENERAL_TABS, SubTab, subtab_of};
use crate::registry::{CustomKind, FIELDS, FieldKind, FieldSpec, Scope, TextKind, find};
use crate::value::{bool_at, get_path, value_to_text, with_path};
use crate::view::SettingsSection;

/// One editable App or Game-defaults setting exposed to global search.
#[derive(Debug, Clone)]
pub struct SettingSearchEntry {
    pub path: &'static str,
    pub label: SharedString,
    pub english_label: &'static str,
    pub section: SettingsSection,
    pub breadcrumb: SharedString,
    pub group: SharedString,
    pub english_group: &'static str,
    pub help: SharedString,
    pub english_help: &'static str,
    pub keywords: &'static [&'static str],
    pub icon: IconName,
}

/// One settings sub-tab exposed to global search (e.g. `Backup & sync › Export`).
#[derive(Debug, Clone)]
pub struct SubtabSearchEntry {
    pub route_id: &'static str,
    pub label: SharedString,
    pub english_label: &'static str,
    pub section: SettingsSection,
    pub breadcrumb: SharedString,
    pub keywords: &'static str,
    pub icon: IconName,
}

fn subtab_label_key(section: SettingsSection, tab_id: &str) -> Option<&'static str> {
    let tabs: &[SubTab] = match section {
        SettingsSection::General => GENERAL_TABS,
        SettingsSection::Controller => CONTROLLER_TABS,
        SettingsSection::Backup => BACKUP_TABS,
        SettingsSection::GameDefaults => crate::layout::DEFAULTS_TABS,
        SettingsSection::Advanced => ADVANCED_TABS,
        _ => return None,
    };
    tabs.iter().find(|t| t.id == tab_id).map(|t| {
        if section == SettingsSection::Advanced && t.id == "compat" && cfg!(windows) {
            "settings.subtab.advanced.compat_windows"
        } else {
            t.label_key
        }
    })
}

fn breadcrumb_for(section: SettingsSection, tab_id: Option<&str>) -> SharedString {
    let base = section.label();
    match tab_id.and_then(|id| subtab_label_key(section, id)) {
        Some(key) => format!("{base} › {}", t(key)).into(),
        None => base,
    }
}

/// Whether `spec` is currently relevant in application settings on this machine.
fn available_in_app(spec: &FieldSpec) -> bool {
    spec.supported_on_host() && spec.scope != Scope::GameOnly
}

/// Synthetic setting path for the Settings sidebar "Highlight changed
/// settings" toggle (`UiPrefs::highlight_changed_settings`), exposed in global
/// search and the command palette without adding a redundant form row.
pub const HIGHLIGHT_CHANGED_PATH: &str = "iroriUi.highlightChangedSettings";

/// Every App and Shared setting available on the current host and environment.
pub fn searchable_settings(_cx: &App) -> Vec<SettingSearchEntry> {
    let mut entries: Vec<SettingSearchEntry> = FIELDS
        .iter()
        .filter(|spec| available_in_app(spec))
        .map(|spec| {
            let section = SettingsSection::from_field_section(spec.section);
            let tab = subtab_of(spec);
            SettingSearchEntry {
                path: spec.path,
                label: spec.label_text(),
                english_label: english(spec.label),
                section,
                breadcrumb: breadcrumb_for(section, tab),
                group: spec.group_text(),
                english_group: english(spec.group),
                help: spec.help_text(),
                english_help: if spec.help.is_empty() {
                    ""
                } else {
                    english(spec.help)
                },
                keywords: spec.keywords,
                icon: section.icon(),
            }
        })
        .collect();
    entries.push(SettingSearchEntry {
        path: HIGHLIGHT_CHANGED_PATH,
        label: t("settings.nav.highlight_changed"),
        english_label: english("settings.nav.highlight_changed"),
        section: SettingsSection::General,
        breadcrumb: SettingsSection::General.label(),
        group: SharedString::default(),
        english_group: "",
        help: t("settings.nav.highlight_changed_tip"),
        english_help: english("settings.nav.highlight_changed_tip"),
        keywords: &[
            "highlight",
            "changed",
            "modified",
            "non-default",
            "default",
            "defaults",
            "diff",
            "reset",
            "kde",
        ],
        icon: IconName::Settings,
    });
    entries
}

/// Notable settings sub-tabs indexed as direct navigation destinations.
pub fn searchable_subtabs() -> Vec<SubtabSearchEntry> {
    let mut out = Vec::new();
    let mut push = |route_id: &'static str,
                    section: SettingsSection,
                    label_key: &'static str,
                    keywords: &'static str| {
        if !section.supported_on_host() {
            return;
        }
        let label = t(label_key);
        let breadcrumb = format!("{} › {}", section.label(), label).into();
        out.push(SubtabSearchEntry {
            route_id,
            label,
            english_label: english(label_key),
            section,
            breadcrumb,
            keywords,
            icon: section.icon(),
        });
    };

    push(
        "general/basics",
        SettingsSection::General,
        "settings.subtab.general.basics",
        "language folder install shortcuts desktop steam start menu",
    );
    push(
        "general/library",
        SettingsSection::General,
        "settings.subtab.general.library",
        "library copies age ratings trailer details recent games achievements news deals recomp rescan launchers",
    );
    push(
        "general/window",
        SettingsSection::General,
        "settings.subtab.general.window",
        "window tray minimize autostart startup quick launch",
    );
    push(
        "general/downloads",
        SettingsSection::General,
        "settings.subtab.general.downloads",
        "downloads speed bandwidth workers updates schedule network offline",
    );
    push(
        "general/integrations",
        SettingsSection::General,
        "settings.subtab.general.integrations",
        "integrations discord sunshine moonlight gog comet playtime presence",
    );
    push(
        "controller/overview",
        SettingsSection::Controller,
        "settings.subtab.controller.overview",
        "controller gamepad overview buttons shortcuts guide overlay glyphs confirm",
    );
    push(
        "controller/in-game-remaps",
        SettingsSection::Controller,
        "settings.subtab.controller.in_game_remaps",
        "controller gamepad in-game remap profiles sdl steam launch options",
    );
    push(
        "controller/test",
        SettingsSection::Controller,
        "settings.subtab.controller.test",
        "controller gamepad test calibrate deadzone drift circularity polling vibration rumble triggers",
    );
    push(
        "controller/big-picture",
        SettingsSection::Controller,
        "settings.subtab.controller.big_picture",
        "big picture console tv couch fullscreen scale sounds idle screensaver",
    );
    push(
        "controller/overlay",
        SettingsSection::Controller,
        "settings.subtab.controller.overlay",
        "overlay in-game guide chord screenshot volume moment",
    );
    push(
        "backup/saves",
        SettingsSection::Backup,
        "settings.subtab.backup.saves",
        "game saves ludusavi cloud snapshots backup interval",
    );
    push(
        "backup/library",
        SettingsSection::Backup,
        "settings.subtab.backup.library",
        "library backup restore export csv json game list spreadsheet schedule reset defaults factory",
    );
    push(
        "backup/sync",
        SettingsSection::Backup,
        "settings.subtab.backup.sync",
        "sync synchronize computers devices deck cloud folder webdav rclone",
    );

    let supported_defaults = crate::layout::supported_defaults_tabs();
    let has_default_tab = |id: &str| supported_defaults.iter().any(|t| t.id == id);
    if has_default_tab("wine") {
        push(
            "game-defaults/wine",
            SettingsSection::GameDefaults,
            "settings.subtab.defaults.wine",
            "wine proton prefix umu esync fsync ntsync dxvk vkd3d anti-cheat eac battleye",
        );
    }
    if has_default_tab("performance") {
        push(
            "game-defaults/performance",
            SettingsSection::GameDefaults,
            "settings.subtab.defaults.performance",
            "performance gamemode gamescope fps limit limiter",
        );
    }
    if has_default_tab("gpu") {
        push(
            "game-defaults/gpu",
            SettingsSection::GameDefaults,
            "settings.subtab.defaults.gpu",
            "graphics gpu card dlss fsr xess reflex frame generation smooth motion shader cache",
        );
    }
    if has_default_tab("launch") {
        push(
            "game-defaults/launch",
            SettingsSection::GameDefaults,
            "settings.subtab.defaults.launch",
            "launch presets arguments wrappers environment variables scripts sandbox",
        );
    }
    if has_default_tab("replay") {
        push(
            "game-defaults/replay",
            SettingsSection::GameDefaults,
            "settings.subtab.defaults.replay",
            "replay buffer clip record video capture screenshot gpu-screen-recorder",
        );
    }
    for tab in crate::layout::supported_advanced_tabs() {
        let (route_id, keywords) = match tab.id {
            "artwork" => (
                "advanced/artwork",
                "artwork metadata steamgriddb igdb vndb launchbox steam tags art cache",
            ),
            "compat" => (
                "advanced/compat",
                "wine prefix folder proton cpu steam folder windows files anti-cheat",
            ),
            _ => continue,
        };
        push(route_id, SettingsSection::Advanced, tab.label_key, keywords);
    }
    out
}

/// Short read-only preview of a setting's current value for the palette preview
/// pane. Secrets are never revealed.
pub fn current_value_preview(path: &str, cx: &App) -> Option<SharedString> {
    if path == HIGHLIGHT_CHANGED_PATH {
        let on = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .highlight_changed_settings;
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
        FieldKind::Toggle => Some(if bool_at(&snapshot, spec.path) {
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
                _ => None,
            }
        }
        FieldKind::Action(_) | FieldKind::Panel(_) => None,
    }
}

/// Current boolean state of an editable app toggle setting, or `None` when
/// `path` is not a host-supported toggle field.
pub fn toggle_state(path: &str, cx: &App) -> Option<bool> {
    if path == HIGHLIGHT_CHANGED_PATH {
        return Some(
            models(cx)
                .settings
                .read(cx)
                .app
                .ui
                .highlight_changed_settings,
        );
    }
    let spec = find(path)?;
    if !available_in_app(spec) || !matches!(spec.kind, FieldKind::Toggle) {
        return None;
    }
    let app = models(cx).settings.read(cx).app.clone();
    let snapshot = serde_json::to_value(&app).ok()?;
    Some(bool_at(&snapshot, spec.path))
}

/// Flip an editable app toggle setting in place (used by the command palette
/// preview pane) and return the new state.
pub fn toggle_app_setting(path: &str, window: &mut Window, cx: &mut App) -> Option<bool> {
    if path == HIGHLIGHT_CHANGED_PATH {
        let next = !toggle_state(path, cx)?;
        backend(cx)
            .settings
            .update_app(|s| s.ui.highlight_changed_settings = next);
        return Some(next);
    }
    let current = toggle_state(path, cx)?;
    let next = !current;
    let b = backend(cx);
    let clearing_motion = path == "iroriUi.reduceMotion" && !next;
    let clearing_start_maximized = path == "iroriUi.startMaximized" && !next;
    let mut ok = false;
    b.settings.update_app(|s| {
        if let Ok(mut updated) = with_path(s, path, Value::Bool(next)) {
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
    ok.then_some(next)
}
