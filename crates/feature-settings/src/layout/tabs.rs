//! Declarative sidebar groups and horizontal sub-tab catalogs for Settings
//! and Game Settings.

use gpui_kit::assets::IconName;

use crate::registry::FieldSection;
use crate::view::SettingsSection;

use super::subtab_of;

/// One labeled group of sections in the settings sidebar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SidebarGroup {
    pub label_key: &'static str,
    pub sections: &'static [SettingsSection],
}

/// Sidebar sections grouped for quick scanning without changing route IDs.
pub(crate) const SIDEBAR_GROUPS: &[SidebarGroup] = &[
    SidebarGroup {
        label_key: "settings.sidebar.setup",
        sections: &[SettingsSection::WineManager, SettingsSection::Emulators],
    },
    SidebarGroup {
        label_key: "settings.sidebar.preferences",
        sections: &[
            SettingsSection::General,
            SettingsSection::Controller,
            SettingsSection::GameDefaults,
            SettingsSection::PerformanceHud,
            SettingsSection::Appearance,
            SettingsSection::Addons,
        ],
    },
    SidebarGroup {
        label_key: "settings.sidebar.data",
        sections: &[SettingsSection::Storage, SettingsSection::Backup],
    },
    SidebarGroup {
        label_key: "settings.sidebar.system",
        sections: &[
            SettingsSection::Advanced,
            SettingsSection::Logs,
            SettingsSection::About,
        ],
    },
];

/// One horizontal sub-tab inside a settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SubTab {
    pub id: &'static str,
    pub label_key: &'static str,
    pub icon: IconName,
}

const fn tab(id: &'static str, label_key: &'static str, icon: IconName) -> SubTab {
    SubTab {
        id,
        label_key,
        icon,
    }
}

/// Sub-tabs of Settings -> General.
pub(crate) const GENERAL_TABS: &[SubTab] = &[
    tab("app", "settings.subtab.general.app", IconName::AppWindow),
    tab(
        "library",
        "settings.subtab.general.library",
        IconName::LibraryBig,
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
pub(crate) const CONTROLLER_TABS: &[SubTab] = &[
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
    tab(
        "overlay",
        "settings.subtab.controller.overlay",
        IconName::Keyboard,
    ),
];

/// Sub-tabs of Settings -> Game defaults (mirrors revamped Game Settings).
pub(crate) const DEFAULTS_TABS: &[SubTab] = &[
    tab("wine", "settings.subtab.defaults.wine", IconName::Wine),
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
    tab(
        "launch",
        "settings.subtab.defaults.launch",
        IconName::Rocket,
    ),
    tab("replay", "settings.game.section.clips", IconName::Video),
];

/// Horizontal sub-tabs inside Game Settings -> Compatibility.
pub(crate) const GAME_WINE_TABS: &[SubTab] = &[
    tab(
        "compatibility",
        "settings.game.section.wine",
        IconName::Wine,
    ),
    tab("tools", "settings.game.section.tools", IconName::Hammer),
];

/// Horizontal sub-tabs inside Game Settings -> Display & Performance.
pub(crate) const GAME_DISPLAY_PERF_TABS: &[SubTab] = &[
    tab(
        "display-gpu",
        "settings.game.section.display_perf",
        IconName::Gauge,
    ),
    tab(
        "gamescope",
        "settings.game.section.gamescope",
        IconName::Monitor,
    ),
];

/// Sub-tabs for legacy test coverage of Performance section partitioning.
#[cfg(test)]
pub(crate) const GAME_PERFORMANCE_TABS: &[SubTab] = &[
    tab("hud", "settings.page.performance_hud", IconName::Activity),
    tab(
        "performance",
        "settings.subtab.defaults.performance",
        IconName::Gauge,
    ),
    tab("optiscaler", "settings.group.optiscaler", IconName::Scaling),
    tab("replay", "settings.subtab.defaults.replay", IconName::Video),
];

/// Sub-tabs of Settings -> Saves & backup.
pub(crate) const BACKUP_TABS: &[SubTab] = &[
    tab("saves", "settings.subtab.backup.saves", IconName::Save),
    tab(
        "library",
        "settings.subtab.backup.library",
        IconName::ArchiveRestore,
    ),
    tab("sync", "settings.subtab.backup.sync", IconName::RefreshCw),
];

/// Sub-tabs of Settings -> Advanced.
pub(crate) const ADVANCED_TABS: &[SubTab] = &[
    tab(
        "artwork",
        "settings.subtab.advanced.artwork",
        IconName::Image,
    ),
    tab("system", "settings.sidebar.system", IconName::Wrench),
];

/// Sub-tabs of Settings -> Advanced adjusted for the current host.
pub(crate) fn supported_advanced_tabs() -> Vec<SubTab> {
    ADVANCED_TABS.to_vec()
}

/// Map a Game defaults sub-tab ID to its [`FieldSection`] list.
pub(crate) fn defaults_sections_for_tab(tab: &str) -> &'static [FieldSection] {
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
pub(crate) fn supported_defaults_tabs() -> Vec<SubTab> {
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
            crate::registry::FIELDS.iter().any(|f| {
                sections.contains(&f.section)
                    && f.scope == crate::registry::Scope::Shared
                    && f.supported_on_host()
                    && subtab_of(f) == Some(tab.id)
            })
        })
        .collect()
}

/// Horizontal sub-tabs of a game's Performance section supported on the
/// current host (`Replay` is Linux-only).
#[cfg(test)]
pub(crate) fn supported_game_performance_tabs() -> Vec<SubTab> {
    game_performance_tabs_for(false, true)
}

/// Horizontal sub-tabs of a game's Performance section supported on the
/// current host and applicable to a specific game.
#[cfg(test)]
pub(crate) fn game_performance_tabs_for(is_steam: bool, supports_optiscaler: bool) -> Vec<SubTab> {
    GAME_PERFORMANCE_TABS
        .iter()
        .copied()
        .filter(|tab| {
            if tab.id == "optiscaler" && !supports_optiscaler {
                return false;
            }
            crate::registry::FIELDS.iter().any(|f| {
                f.section == FieldSection::Performance
                    && f.supported_on_host()
                    && (!is_steam || f.applies_to_steam())
                    && subtab_of(f) == Some(tab.id)
            })
        })
        .collect()
}
