//! Static index for the command palette and the settings navigation.
use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_ui::i18n::t;

use crate::layout::{BACKUP_TABS, CONTROLLER_TABS, GENERAL_TABS, SubTab};
use crate::sections::SettingsSection;
use crate::{FIELDS, FieldSpec, Scope, english};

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
        (SettingsSection::Storage, "folders") => return Some("settings.group.folders"),
        (SettingsSection::Storage, "cleanup") => return Some("settings.storage.tab.cleanup"),
        (SettingsSection::PerformanceHud, "metrics") => return Some("settings.hud.tab.metrics"),
        (SettingsSection::PerformanceHud, "layout") => return Some("settings.hud.tab.layout"),
        (SettingsSection::PerformanceHud, "appearance") => {
            return Some("settings.hud.tab.appearance");
        }
        _ => {}
    }
    let tabs: &[SubTab] = match section {
        SettingsSection::General => GENERAL_TABS,
        SettingsSection::Controller => CONTROLLER_TABS,
        SettingsSection::Backup => BACKUP_TABS,
        SettingsSection::GameDefaults => crate::layout::DEFAULTS_TABS,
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

pub fn breadcrumb_for(section: SettingsSection, tab_id: Option<&str>) -> SharedString {
    use SettingsSection::*;
    let system = || t("settings.sidebar.system");
    match (section, tab_id) {
        (General, Some("recovery")) => {
            return format!("{} › {}", system(), t("settings.nav.recovery")).into();
        }
        (General, Some(id)) => {
            return subtab_label_key(section, id)
                .map(t)
                .unwrap_or_else(|| section.label());
        }
        (Media, _) => {
            return format!(
                "{} › {}",
                t("settings.group.library"),
                if tab_id == Some("display") {
                    t("settings.media.playback")
                } else {
                    t("settings.nav.metadata")
                }
            )
            .into();
        }
        (Logs, _) => return format!("{} › {}", system(), t("settings.game.section.log")).into(),
        (About, _) => return format!("{} › {}", system(), section.label()).into(),
        (PerformanceHud, _) => {
            return format!("{} › {}", GameDefaults.label(), section.label()).into();
        }
        _ => {}
    }
    let base = section.label();
    match tab_id.and_then(|id| subtab_label_key(section, id)) {
        Some(key) => format!("{base} › {}", t(key)).into(),
        None => base,
    }
}

/// Whether `spec` is currently relevant in application settings on this machine.
pub fn available_in_app(spec: &FieldSpec) -> bool {
    spec.supported_on_host()
        && spec.scope != Scope::GameOnly
        && crate::layout::legacy_graphics_parent(spec).is_none()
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
            breadcrumb: breadcrumb_for(SettingsSection::PerformanceHud, None),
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
                "contador de fps",
                "limite de fps",
                "fps limit",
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
        let breadcrumb = match (section, route_id) {
            (SettingsSection::General, _) => label.clone(),
            (SettingsSection::Media, _) => {
                format!("{} › {}", t("settings.group.library"), label).into()
            }
            (SettingsSection::About, "system/recovery") => {
                format!("{} › {}", t("settings.sidebar.system"), label).into()
            }
            _ => format!("{} › {}", section.label(), label).into(),
        };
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
        "app basics language window tray minimize autostart startup quick launch notifications achievements notificações conquistas",
    );
    push(
        "general/big-picture",
        SettingsSection::General,
        "settings.group.big_picture",
        "big screen big picture console tv couch fullscreen scale sounds idle screensaver",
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
    push(
        "storage/folders",
        SettingsSection::Storage,
        "settings.group.folders",
        "install directory destination pasta instalação jogos disco",
    );
    push(
        "system/recovery",
        SettingsSection::About,
        "settings.nav.recovery",
        "reset factory restore redefinir restaurar configurações",
    );
    push(
        "media/library",
        SettingsSection::Media,
        "settings.nav.metadata",
        "covers artwork library capas metadados",
    );
    push(
        "media/display",
        SettingsSection::Media,
        "settings.media.playback",
        "music previews trailers som música prévias",
    );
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
        "field:panel.overlay",
        SettingsSection::General,
        "settings.big_screen.during",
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
                "performance graphics gpu card gamemode fps limit limiter vsync dlss fsr xess reflex upscaling shader cache",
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
    out
}
