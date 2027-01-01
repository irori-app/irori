//! Declarative sidebar groups and horizontal sub-tab catalogs for Settings
//! and Game Settings.

use gpui_kit::assets::IconName;

use crate::FieldSection;
use crate::sections::SettingsSection;

use super::subtab_of;

/// A stable section or a promoted page of the general preferences.
/// Logs and media are reached through System and Library respectively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarItem {
    Page(SettingsSection),
    Preference(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub struct SidebarGroup {
    pub label_key: &'static str,
    pub items: &'static [SidebarItem],
}

use SidebarItem::{Page, Preference};

/// Top-level controls only. Platform support is checked by the renderer.
pub const SIDEBAR_GROUPS: &[SidebarGroup] = &[
    SidebarGroup {
        label_key: "settings.sidebar.preferences",
        items: &[
            Preference("app"),
            Page(SettingsSection::Appearance),
            Preference("library"),
            Page(SettingsSection::Controller),
            Preference("big-picture"),
            Preference("integrations"),
            Page(SettingsSection::GameDefaults),
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.data",
        items: &[
            Preference("downloads"),
            Page(SettingsSection::Storage),
            Page(SettingsSection::Backup),
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.setup",
        items: &[
            Page(SettingsSection::WineManager),
            Page(SettingsSection::Emulators),
            Page(SettingsSection::Addons),
            Page(SettingsSection::About),
        ],
    },
];

/// One horizontal sub-tab inside a settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubTab {
    pub id: &'static str,
    pub label_key: &'static str,
    pub icon: IconName,
}

pub const fn tab(id: &'static str, label_key: &'static str, icon: IconName) -> SubTab {
    SubTab {
        id,
        label_key,
        icon,
    }
}

/// Sub-tabs of Settings -> General.
pub const GENERAL_TABS: &[SubTab] = &[
    tab("app", "settings.page.general", IconName::AppWindow),
    tab(
        "library",
        "settings.subtab.general.library",
        IconName::LibraryBig,
    ),
    tab(
        "big-picture",
        "settings.group.big_picture",
        IconName::Monitor,
    ),
    tab(
        "downloads",
        "settings.subtab.general.downloads",
        IconName::Download,
    ),
    tab(
        "integrations",
        "settings.subtab.general.integrations",
        IconName::Puzzle,
    ),
];

/// Sub-tabs of Settings -> Controller.
pub const CONTROLLER_TABS: &[SubTab] = &[
    tab(
        "overview",
        "settings.subtab.controller.overview",
        IconName::Gamepad2,
    ),
    tab(
        "in-game-remaps",
        "settings.subtab.controller.in_game_remaps",
        IconName::SlidersHorizontal,
    ),
    tab("test", "settings.subtab.controller.test", IconName::Gauge),
];

/// Sub-tabs of Settings -> Game defaults (mirrors revamped Game Settings).
pub const DEFAULTS_TABS: &[SubTab] = &[
    tab("wine", "settings.subtab.defaults.wine", IconName::Wine),
    tab(
        "launch",
        "settings.subtab.defaults.launch",
        IconName::Rocket,
    ),
    tab(
        "performance",
        "settings.subtab.defaults.performance",
        IconName::Gauge,
    ),
    tab(
        "gamescope",
        "settings.game.section.gamescope",
        IconName::Monitor,
    ),
    tab("replay", "settings.game.section.clips", IconName::Video),
];

/// Horizontal sub-tabs inside Game Settings -> Compatibility.
pub const GAME_WINE_TABS: &[SubTab] = &[
    tab(
        "compatibility",
        "settings.compat.environment",
        IconName::Layers,
    ),
    tab("tools", "settings.compat.components", IconName::Package),
    tab(
        "prefix-backups",
        "settings.compat.backups",
        IconName::RotateCcw,
    ),
];

/// Horizontal sub-tabs inside Game Settings -> Display & Performance.
pub const GAME_DISPLAY_PERF_TABS: &[SubTab] = &[
    tab(
        "display-gpu",
        "settings.game.section.display_gpu",
        IconName::Gauge,
    ),
    tab(
        "gamescope",
        "settings.game.section.gamescope",
        IconName::Monitor,
    ),
];

/// Sub-tabs of Settings -> Saves & backup.
pub const BACKUP_TABS: &[SubTab] = &[
    tab("saves", "settings.subtab.backup.saves", IconName::Save),
    tab(
        "library",
        "settings.subtab.backup.library",
        IconName::ArchiveRestore,
    ),
    tab("sync", "settings.subtab.backup.sync", IconName::RefreshCw),
];

/// Map a Game defaults sub-tab ID to its [`FieldSection`] list.
pub fn defaults_sections_for_tab(tab: &str) -> &'static [FieldSection] {
    match tab {
        "wine" => &[FieldSection::Wine],
        "performance" => &[FieldSection::Gpu, FieldSection::Performance],
        "gamescope" | "replay" => &[FieldSection::Performance],
        "launch" => &[FieldSection::Launch],
        _ => &[FieldSection::Wine],
    }
}

/// Sub-tabs of `Settings -> Game defaults` that have at least one supported
/// shared field on the current host.
pub fn supported_defaults_tabs() -> Vec<SubTab> {
    DEFAULTS_TABS
        .iter()
        .copied()
        .filter(|tab| {
            // On Windows, RTSS frame limiting lives inside `FPS overlay` and
            // Windows GPU preference lives inside `Launch`.
            if cfg!(windows) && tab.id == "performance" {
                return false;
            }
            let sections = defaults_sections_for_tab(tab.id);
            crate::FIELDS.iter().any(|f| {
                sections.contains(&f.section)
                    && f.scope == crate::Scope::Shared
                    && f.supported_on_host()
                    && subtab_of(f) == Some(tab.id)
            })
        })
        .collect()
}
