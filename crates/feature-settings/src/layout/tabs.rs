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

/// Sub-tabs of Settings -> General.
pub(crate) const GENERAL_TABS: &[SubTab] = &[
    SubTab {
        id: "app",
        label_key: "settings.subtab.general.app",
        icon: IconName::AppWindow,
    },
    SubTab {
        id: "library",
        label_key: "settings.subtab.general.library",
        icon: IconName::LibraryBig,
    },
    SubTab {
        id: "downloads",
        label_key: "settings.subtab.general.downloads",
        icon: IconName::Download,
    },
    SubTab {
        id: "integrations",
        label_key: "settings.subtab.general.integrations",
        icon: IconName::Puzzle,
    },
];

/// Sub-tabs of Settings -> Controller.
pub(crate) const CONTROLLER_TABS: &[SubTab] = &[
    SubTab {
        id: "overview",
        label_key: "settings.subtab.controller.overview",
        icon: IconName::Gamepad2,
    },
    SubTab {
        id: "in-game-remaps",
        label_key: "settings.subtab.controller.in_game_remaps",
        icon: IconName::SlidersHorizontal,
    },
    SubTab {
        id: "test",
        label_key: "settings.subtab.controller.test",
        icon: IconName::Gauge,
    },
    SubTab {
        id: "overlay",
        label_key: "settings.subtab.controller.overlay",
        icon: IconName::Layers,
    },
];

/// Sub-tabs of Settings -> Game defaults (mirrors revamped Game Settings).
pub(crate) const DEFAULTS_TABS: &[SubTab] = &[
    SubTab {
        id: "wine",
        label_key: "settings.subtab.defaults.wine",
        icon: IconName::Wine,
    },
    SubTab {
        id: "performance",
        label_key: "settings.subtab.defaults.performance",
        icon: IconName::Gauge,
    },
    SubTab {
        id: "gamescope",
        label_key: "settings.game.section.gamescope",
        icon: IconName::Monitor,
    },
    SubTab {
        id: "launch",
        label_key: "settings.subtab.defaults.launch",
        icon: IconName::Rocket,
    },
    SubTab {
        id: "replay",
        label_key: "settings.game.section.clips",
        icon: IconName::Video,
    },
];

/// Horizontal sub-tabs inside Game Settings -> Compatibility.
pub(crate) const GAME_WINE_TABS: &[SubTab] = &[
    SubTab {
        id: "compatibility",
        label_key: "settings.game.section.wine",
        icon: IconName::Wine,
    },
    SubTab {
        id: "tools",
        label_key: "settings.game.section.tools",
        icon: IconName::Hammer,
    },
];

/// Horizontal sub-tabs inside Game Settings -> Display & Performance.
pub(crate) const GAME_DISPLAY_PERF_TABS: &[SubTab] = &[
    SubTab {
        id: "display-gpu",
        label_key: "settings.game.section.display_perf",
        icon: IconName::Gauge,
    },
    SubTab {
        id: "gamescope",
        label_key: "settings.game.section.gamescope",
        icon: IconName::Monitor,
    },
];

/// Horizontal sub-tabs inside Game Settings -> OptiScaler & Frame Gen.
pub(crate) const GAME_UPSCALING_FG_TABS: &[SubTab] = &[
    SubTab {
        id: "optiscaler",
        label_key: "settings.group.optiscaler",
        icon: IconName::Scaling,
    },
    SubTab {
        id: "frame-gen",
        label_key: "settings.upscaling.tab.frame_gen",
        icon: IconName::FastForward,
    },
];

/// Sub-tabs for legacy test coverage of Performance section partitioning.
#[cfg(test)]
pub(crate) const GAME_PERFORMANCE_TABS: &[SubTab] = &[
    SubTab {
        id: "hud",
        label_key: "settings.page.performance_hud",
        icon: IconName::Activity,
    },
    SubTab {
        id: "performance",
        label_key: "settings.subtab.defaults.performance",
        icon: IconName::Gauge,
    },
    SubTab {
        id: "optiscaler",
        label_key: "settings.group.optiscaler",
        icon: IconName::Scaling,
    },
    SubTab {
        id: "replay",
        label_key: "settings.subtab.defaults.replay",
        icon: IconName::Video,
    },
];

/// Sub-tabs of Settings -> Saves & backup.
pub(crate) const BACKUP_TABS: &[SubTab] = &[
    SubTab {
        id: "saves",
        label_key: "settings.subtab.backup.saves",
        icon: IconName::Save,
    },
    SubTab {
        id: "library",
        label_key: "settings.subtab.backup.library",
        icon: IconName::ArchiveRestore,
    },
    SubTab {
        id: "sync",
        label_key: "settings.subtab.backup.sync",
        icon: IconName::RefreshCw,
    },
];

/// Sub-tabs of Settings -> Advanced.
pub(crate) const ADVANCED_TABS: &[SubTab] = &[
    SubTab {
        id: "artwork",
        label_key: "settings.subtab.advanced.artwork",
        icon: IconName::Image,
    },
    SubTab {
        id: "system",
        label_key: "settings.sidebar.system",
        icon: IconName::Wrench,
    },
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
            let sections = defaults_sections_for_tab(tab.id);
            crate::registry::FIELDS.iter().any(|f| {
                sections.contains(&f.section)
                    && f.scope == crate::registry::Scope::Shared
                    && f.supported_on_host()
                    && subtab_of(f) == Some(tab.id)
            })
        })
        .map(|mut tab| {
            if tab.id == "performance" && cfg!(windows) {
                tab.label_key = "settings.game.section.display_gpu";
            }
            tab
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
