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
use crate::layout::{ADVANCED_TABS, BACKUP_TABS, CONTROLLER_TABS, GENERAL_TABS, SubTab};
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
    match (section, tab_id) {
        (SettingsSection::WineManager, "prefixes") => {
            return Some("settings.subtab.wine_manager.prefixes");
        }
        (SettingsSection::WineManager, "settings") => {
            return Some("settings.subtab.wine_manager.settings");
        }
        (SettingsSection::Storage, "cleanup") => return Some("settings.storage.tab.cleanup"),
        (SettingsSection::PerformanceHud, "metrics") => return Some("settings.hud.tab.metrics"),
        (SettingsSection::PerformanceHud, "layout") => return Some("settings.hud.tab.layout"),
        (SettingsSection::PerformanceHud, "appearance") => {
            return Some("settings.hud.tab.appearance");
        }
        (SettingsSection::PerformanceHud, "rtss") => {
            return Some("settings.hud.tab.rtss");
        }
        _ => {}
    }
    let tabs: &[SubTab] = match section {
        SettingsSection::General => GENERAL_TABS,
        SettingsSection::Controller => CONTROLLER_TABS,
        SettingsSection::Backup => BACKUP_TABS,
        SettingsSection::GameDefaults => crate::layout::DEFAULTS_TABS,
        SettingsSection::Advanced => ADVANCED_TABS,
        _ => return None,
    };
    tabs.iter().find(|t| t.id == tab_id).map(|t| {
        if section == SettingsSection::GameDefaults && t.id == "performance" && cfg!(windows) {
            "settings.game.section.display_gpu"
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
/// Synthetic setting path for automatic Irori app update checks (`About & System`).
pub const APP_UPDATES_PATH: &str = "iroriCheckForAppUpdates";
/// Synthetic setting path for sharing downloaded Proton builds with Steam (`Wine & Proton`).
pub const SHARE_PROTON_STEAM_PATH: &str = "downloadProtonToSteam";
/// Synthetic setting path for following the desktop system accent color (`Appearance`).
pub const SYSTEM_ACCENT_PATH: &str = "iroriUi.systemAccent";
/// Synthetic setting path for the global FPS overlay (`MangoHud` / `Metal HUD`) toggle.
pub const HUD_ENABLED_PATH: &str = "iroriHud.mode";

/// Every App and Shared setting available on the current host and environment.
pub fn searchable_settings(_cx: &App) -> Vec<SettingSearchEntry> {
    let mut entries: Vec<SettingSearchEntry> = FIELDS
        .iter()
        .filter(|spec| available_in_app(spec))
        .map(|spec| {
            let (section, tab) = SettingsSection::home_for_spec(spec);
            SettingSearchEntry {
                path: spec.path,
                label: spec.label_text(),
                english_label: english(spec.label),
                section,
                breadcrumb: breadcrumb_for(section, tab),
                group: spec.group_text(),
                english_group: english(spec.group),
                help: {
                    let help = spec.help_text();
                    if help.is_empty() {
                        spec.tooltip_text()
                    } else {
                        help
                    }
                },
                english_help: if !spec.help.is_empty() {
                    english(spec.help)
                } else if !spec.tooltip.is_empty() {
                    english(spec.tooltip)
                } else {
                    ""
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
    entries.push(SettingSearchEntry {
        path: APP_UPDATES_PATH,
        label: t("settings.field.check_for_app_updates.label"),
        english_label: english("settings.field.check_for_app_updates.label"),
        section: SettingsSection::About,
        breadcrumb: SettingsSection::About.label(),
        group: SharedString::default(),
        english_group: "",
        help: t("settings.field.check_for_app_updates.help"),
        english_help: english("settings.field.check_for_app_updates.help"),
        keywords: &[
            "update",
            "updates",
            "version",
            "automatic",
            "check",
            "release",
            "irori",
        ],
        icon: SettingsSection::About.icon(),
    });
    if cfg!(target_os = "linux") {
        entries.push(SettingSearchEntry {
            path: SHARE_PROTON_STEAM_PATH,
            label: t("settings.field.download_proton_to_steam.label"),
            english_label: english("settings.field.download_proton_to_steam.label"),
            section: SettingsSection::WineManager,
            breadcrumb: breadcrumb_for(SettingsSection::WineManager, Some("settings")),
            group: SharedString::default(),
            english_group: "",
            help: t("settings.field.download_proton_to_steam.tip"),
            english_help: english("settings.field.download_proton_to_steam.tip"),
            keywords: &[
                "proton",
                "steam",
                "compatibilitytools",
                "ge-proton",
                "share",
                "wine",
            ],
            icon: SettingsSection::WineManager.icon(),
        });
    }
    if SettingsSection::PerformanceHud.supported_on_host() {
        entries.push(SettingSearchEntry {
            path: HUD_ENABLED_PATH,
            label: t("settings.page.performance_hud"),
            english_label: english("settings.page.performance_hud"),
            section: SettingsSection::PerformanceHud,
            breadcrumb: SettingsSection::PerformanceHud.label(),
            group: SharedString::default(),
            english_group: "",
            help: t("settings.hud.mode.global_help"),
            english_help: english("settings.hud.mode.global_help"),
            keywords: &[
                "fps",
                "hud",
                "overlay",
                "mangohud",
                "rtss",
                "rivatuner",
                "metal",
                "frametime",
                "performance",
                "stats",
                "counter",
            ],
            icon: SettingsSection::PerformanceHud.icon(),
        });
    }
    entries.push(SettingSearchEntry {
        path: SYSTEM_ACCENT_PATH,
        label: t("settings.field.ui_system_accent.label"),
        english_label: english("settings.field.ui_system_accent.label"),
        section: SettingsSection::Appearance,
        breadcrumb: SettingsSection::Appearance.label(),
        group: SharedString::default(),
        english_group: "",
        help: t("settings.field.ui_accent_color.tip"),
        english_help: english("settings.field.ui_accent_color.tip"),
        keywords: &["accent", "color", "system", "desktop", "theme"],
        icon: SettingsSection::Appearance.icon(),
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
        "wine-manager/prefixes",
        SettingsSection::WineManager,
        "settings.subtab.wine_manager.prefixes",
        "wine proton prefix prefixes bottles unused cleanup trash",
    );
    push(
        "wine-manager/settings",
        SettingsSection::WineManager,
        "settings.subtab.wine_manager.settings",
        "wine proton folder path compatibilitytools default prefix cpu level valve steam share",
    );
    push(
        "general/app",
        SettingsSection::General,
        "settings.subtab.general.app",
        "app basics language window tray minimize autostart startup quick launch big screen big picture console tv couch fullscreen scale sounds idle screensaver",
    );
    push(
        "general/library",
        SettingsSection::General,
        "settings.subtab.general.library",
        "library folder install shortcuts desktop steam start menu copies age ratings trailer details recent games news deals recomp rescan launchers playtime",
    );
    push(
        "general/downloads",
        SettingsSection::General,
        "settings.subtab.general.downloads",
        "downloads speed bandwidth updates schedule network offline bittorrent",
    );
    push(
        "general/integrations",
        SettingsSection::General,
        "settings.subtab.general.integrations",
        "integrations notifications achievements discord sunshine moonlight presence",
    );
    push(
        "hud/metrics",
        SettingsSection::PerformanceHud,
        "settings.hud.tab.metrics",
        "fps overlay mangohud metal metrics gpu cpu vram ram frametime temperature battery",
    );
    push(
        "hud/layout",
        SettingsSection::PerformanceHud,
        "settings.hud.tab.layout",
        "fps overlay mangohud layout position corner start hidden no_display shortcut hotkey toggle",
    );
    push(
        "hud/appearance",
        SettingsSection::PerformanceHud,
        "settings.hud.tab.appearance",
        "fps overlay mangohud rtss appearance colors palette opacity alpha font size corners hardware",
    );
    if irori_core::HudBackend::current() == irori_core::HudBackend::Rtss {
        push(
            "hud/rtss",
            SettingsSection::PerformanceHud,
            "settings.hud.tab.rtss",
            "rtss rivatuner overlay fps cap limiter stealth detection install update windows",
        );
    }
    push(
        "storage/cleanup",
        SettingsSection::Storage,
        "settings.storage.tab.cleanup",
        "storage free up space cleanup caches art cache shader cache orphan prefixes unused wine builds download leftovers logs",
    );
    push(
        "controller/overview",
        SettingsSection::Controller,
        "settings.subtab.controller.overview",
        "controller gamepad overview buttons shortcuts guide glyphs confirm",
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
        "controller/overlay",
        SettingsSection::Controller,
        "settings.subtab.controller.overlay",
        "shortcuts in-game overlay big screen big picture open with hold start select guide chord switch screenshot volume indicator moment clip",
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
        "library backup restore export csv json game list spreadsheet schedule",
    );
    push(
        "backup/sync",
        SettingsSection::Backup,
        "settings.subtab.backup.sync",
        "sync synchronize computers devices deck cloud folder webdav rclone",
    );

    let supported_defaults = crate::layout::supported_defaults_tabs();
    for tab in supported_defaults {
        let (route_id, keywords) = match tab.id {
            "wine" => (
                "game-defaults/wine",
                "compatibility wine proton prefix umu esync fsync ntsync dxvk vkd3d anti-cheat eac battleye",
            ),
            "performance" => (
                "game-defaults/performance",
                "performance graphics gpu card gamemode fps limit limiter vsync dlss fsr xess reflex frame generation smooth motion shader cache",
            ),
            "gamescope" => (
                "game-defaults/gamescope",
                "gamescope resolution scaling fsr nis hdr vrr adaptive sync cursor",
            ),
            "launch" => (
                "game-defaults/launch",
                "launch presets arguments wrappers environment variables scripts sandbox",
            ),
            "replay" => (
                "game-defaults/replay",
                "clips replay buffer clip record video capture screenshot gpu-screen-recorder",
            ),
            _ => continue,
        };
        push(
            route_id,
            SettingsSection::GameDefaults,
            tab.label_key,
            keywords,
        );
    }
    for tab in crate::layout::supported_advanced_tabs() {
        let (route_id, keywords) = match tab.id {
            "artwork" => (
                "advanced/artwork",
                "artwork metadata steamgriddb igdb vndb launchbox steam tags",
            ),
            "system" => (
                "advanced/system",
                "system paths github token steam folder windows files anti-cheat reset defaults factory danger",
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
