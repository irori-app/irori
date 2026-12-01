//! Declarative layout of the application settings views: sidebar grouping,
//! horizontal sub-tabs for long pages, dependent-field hiding, group
//! descriptions, and side-by-side field pairs.
//!
//! Per-game settings (`FormTarget::Game`) and global settings search bypass
//! sub-tabs and parent hiding so every setting remains directly searchable and
//! per-game behavior stays unchanged.

use gpui_kit::assets::IconName;
use serde_json::Value;

use crate::registry::{FieldSection, FieldSpec};
use crate::value::{bool_at, get_path};
use crate::view::SettingsSection;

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
        id: "basics",
        label_key: "settings.subtab.general.basics",
        icon: IconName::SlidersHorizontal,
    },
    SubTab {
        id: "library",
        label_key: "settings.subtab.general.library",
        icon: IconName::LibraryBig,
    },
    SubTab {
        id: "window",
        label_key: "settings.subtab.general.window",
        icon: IconName::AppWindow,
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
        id: "controller",
        label_key: "settings.subtab.controller.controller",
        icon: IconName::Gamepad2,
    },
    SubTab {
        id: "big-picture",
        label_key: "settings.subtab.controller.big_picture",
        icon: IconName::Tv,
    },
    SubTab {
        id: "overlay",
        label_key: "settings.subtab.controller.overlay",
        icon: IconName::Layers,
    },
];

/// Sub-tabs of Settings -> Game defaults.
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
        id: "gpu",
        label_key: "settings.subtab.defaults.gpu",
        icon: IconName::Gpu,
    },
    SubTab {
        id: "launch",
        label_key: "settings.subtab.defaults.launch",
        icon: IconName::Rocket,
    },
    SubTab {
        id: "replay",
        label_key: "settings.subtab.defaults.replay",
        icon: IconName::Video,
    },
];

/// Horizontal sub-tabs inside a single game's Performance section.
pub(crate) const GAME_PERFORMANCE_TABS: &[SubTab] = &[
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
        id: "ultrawide",
        label_key: "settings.group.ultrawide",
        icon: IconName::Monitor,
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
        id: "compat",
        label_key: "settings.subtab.advanced.compat",
        icon: IconName::Wrench,
    },
    SubTab {
        id: "imports",
        label_key: "settings.subtab.advanced.imports",
        icon: IconName::Import,
    },
];

/// Sub-tabs of Settings -> Advanced adjusted for the current host (Windows
/// hides Wine download settings so the middle tab covers Epic tools only).
pub(crate) fn supported_advanced_tabs() -> Vec<SubTab> {
    ADVANCED_TABS
        .iter()
        .copied()
        .map(|mut tab| {
            if tab.id == "compat" && cfg!(windows) {
                tab.label_key = "settings.subtab.advanced.compat_windows";
            }
            tab
        })
        .collect()
}

/// Map a Game defaults sub-tab ID to its [`FieldSection`].
pub(crate) fn defaults_section_for_tab(tab: &str) -> FieldSection {
    match tab {
        "wine" => FieldSection::Wine,
        "performance" | "replay" => FieldSection::Performance,
        "gpu" => FieldSection::Gpu,
        "launch" => FieldSection::Launch,
        _ => FieldSection::Wine,
    }
}

/// Sub-tabs of `Settings -> Game defaults` that have at least one supported
/// shared field on the current host.
pub(crate) fn supported_defaults_tabs() -> Vec<SubTab> {
    DEFAULTS_TABS
        .iter()
        .copied()
        .filter(|tab| {
            let section = defaults_section_for_tab(tab.id);
            crate::registry::FIELDS.iter().any(|f| {
                f.section == section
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

/// Which sub-tab a registry field belongs to in compact App Settings mode
/// and in a game's Performance sub-tabs.
pub(crate) fn subtab_of(spec: &FieldSpec) -> Option<&'static str> {
    match spec.section {
        FieldSection::Wine => Some("wine"),
        FieldSection::Performance => {
            if spec.path == "panel.optiscaler" {
                Some("optiscaler")
            } else if spec.path == "panel.ultrawide" {
                Some("ultrawide")
            } else if spec.path == "panel.replay" || spec.path.starts_with("iroriReplay.") {
                Some("replay")
            } else {
                Some("performance")
            }
        }
        FieldSection::Gpu => Some("gpu"),
        FieldSection::Launch => Some("launch"),
        FieldSection::General => general_subtab(spec.path),
        FieldSection::Controller => controller_subtab(spec.path),
        FieldSection::Saves => {
            if spec.path == "action.reset-settings" {
                Some("library")
            } else {
                Some("saves")
            }
        }
        FieldSection::Advanced => advanced_subtab(spec.path),
        // CloudSaves defaults live on Settings -> Saves & backup; Appearance and Artwork stay flat.
        FieldSection::CloudSaves | FieldSection::Appearance | FieldSection::Artwork => None,
    }
}

fn controller_subtab(path: &str) -> Option<&'static str> {
    match path {
        "panel.controllers"
        | "disableController"
        | "panel.button-map"
        | "iroriController.hidePointer"
        | "gamepadInitialRepeatDelay"
        | "gamepadRepeatDelay"
        | "iroriUi.bigPictureHoldButton"
        | "iroriUi.bigPictureHoldMs" => Some("controller"),
        "iroriUi.bigPictureScale"
        | "startInConsoleMode"
        | "iroriUi.bigPictureInGameMode"
        | "iroriUi.bigPictureOnController"
        | "iroriUi.bigPictureFullscreen"
        | "iroriBigPicture.sounds"
        | "iroriBigPicture.soundVolume"
        | "iroriBigPicture.idleMinutes"
        | "iroriBigPicture.idleScreen" => Some("big-picture"),
        "iroriOverlay.enabled"
        | "panel.overlay"
        | "iroriOverlay.side"
        | "iroriOverlay.screenshotChord"
        | "iroriOverlay.screenshotKey"
        | "iroriOverlay.volumeChords"
        | "iroriOverlay.momentChord"
        | "iroriOverlay.volumeStep"
        | "iroriOverlay.levelNotice"
        | "iroriOverlay.backStart" => Some("overlay"),
        _ => None,
    }
}

fn advanced_subtab(path: &str) -> Option<&'static str> {
    match path {
        "steamGridDbApiKey"
        | "iroriIgdb"
        | "panel.igdb"
        | "iroriSteamTitleMatch"
        | "iroriSteamTagLimit"
        | "iroriVndb"
        | "iroriLaunchBox"
        | "panel.launchbox"
        | "iroriUi.programIconArt"
        | "iroriArtCacheLimit" => Some("artwork"),
        "panel.eos-overlay"
        | "panel.egl-sync"
        | "iroriCompatToolsPath"
        | "defaultWinePrefixDir"
        | "iroriCrossoverBottlesPath"
        | "defaultSteamPath"
        | "iroriProtonCpuLevel"
        | "showValveProton"
        | "action.open-windows-files"
        | "allowInstallationBrokenAnticheat" => Some("compat"),
        "action.import-heroic"
        | "action.import-lutris"
        | "action.import-bottles"
        | "action.import-faugus"
        | "iroriLauncherImports.lutris"
        | "iroriLauncherImports.bottles"
        | "iroriLauncherImports.faugus"
        | "action.import-playnite" => Some("imports"),
        _ => None,
    }
}

/// Short choice fields rendered as one-click segmented buttons instead of
/// dropdown selects.
pub(crate) fn is_segmented_choice(path: &str) -> bool {
    matches!(
        path,
        "iroriUi.theme"
            | "iroriUi.translucency"
            | "iroriUi.density"
            | "iroriUi.libraryBackground"
            | "iroriUi.coverHover"
            | "iroriUi.libraryFocusColumns"
    )
}

fn general_subtab(path: &str) -> Option<&'static str> {
    match path {
        "uiLanguage"
        | "panel.libraryFolders"
        | "iroriInstallPerStore"
        | "addDesktopShortcuts"
        | "addStartMenuShortcuts"
        | "iroriShortcutIconFromExe"
        | "addSteamShortcuts" => Some("basics"),
        "iroriUi.groupCopies"
        | "iroriUi.showAgeRatings"
        | "iroriUi.ageRatingBoard"
        | "iroriUi.trailerAutoplay"
        | "iroriUi.libraryOpenDetailsOnSelect"
        | "maxRecentGames"
        | "iroriLaunchersRescan"
        | "iroriAchievementNotices"
        | "iroriAchievementToast.overGame"
        | "panel.achievement-details"
        | "iroriFileAchievements"
        | "iroriNews"
        | "iroriDeals"
        | "iroriRecomps"
        | "iroriRecompsCatalogUrl" => Some("library"),
        "iroriStartWithSystem"
        | "iroriStartWithSystemMinimized"
        | "startInTray"
        | "iroriUi.startMaximized"
        | "noTrayIcon"
        | "exitToTray"
        | "minimizeOnLaunch"
        | "darkTrayIcon"
        | "iroriGenericTrayIcon"
        | "hideWindowOnProtocolLaunch"
        | "iroriUi.middleClickScroll"
        | "iroriUi.quickLaunchShortcut"
        | "panel.quick_launch" => Some("window"),
        "maxDownloadSpeed"
        | "maxWorkers"
        | "downloadNoHttps"
        | "iroriWebDownloads.defaultFolder"
        | "iroriWebDownloads.maxConcurrent"
        | "iroriWebDownloads.autoExtract"
        | "iroriWebDownloads.deleteArchiveAfterExtract"
        | "iroriWebDownloads.autoAddToLibrary"
        | "iroriWebDownloads.bittorrent"
        | "iroriWebDownloads.aria2Path"
        | "checkForUpdatesOnStartup"
        | "autoUpdateGames"
        | "iroriAutoUpdateComponents"
        | "iroriAutoUpdateFrom"
        | "iroriAutoUpdateUntil"
        | "iroriAutoUpdateUnmetered"
        | "checkUpdatesInterval"
        | "iroriNetworkMode"
        | "iroriNetworkTimeout" => Some("downloads"),
        "discordRPC"
        | "discordClientId"
        | "iroriSunshine.enabled"
        | "iroriSunshine.games"
        | "iroriSunshine.bigPicture"
        | "iroriSunshine.address"
        | "iroriSunshine.matchClient"
        | "panel.sunshine"
        | "cometSupport"
        | "disablePlaytimeSync"
        | "disableGOGPresence" => Some("integrations"),
        _ => None,
    }
}

/// Whether `spec` should stay hidden in compact App Settings mode because its
/// parent feature is currently turned off.
pub(crate) fn is_hidden_by_parent(spec: &FieldSpec, snapshot: &Value) -> bool {
    if spec
        .requires
        .iter()
        .any(|c| bool_at(snapshot, c.path) != c.equals)
    {
        return true;
    }
    match spec.path {
        "iroriAutoUpdateFrom" | "iroriAutoUpdateUntil" | "iroriAutoUpdateUnmetered" => {
            !bool_at(snapshot, "autoUpdateGames") && !bool_at(snapshot, "iroriAutoUpdateComponents")
        }
        "iroriShortcutIconFromExe" => {
            !bool_at(snapshot, "addDesktopShortcuts") && !bool_at(snapshot, "addStartMenuShortcuts")
        }
        "panel.quick_launch" => !bool_at(snapshot, "iroriUi.quickLaunchShortcut"),
        "panel.achievement-details" => !bool_at(snapshot, "iroriAchievementNotices"),
        "panel.sunshine" => !bool_at(snapshot, "iroriSunshine.enabled"),
        "panel.igdb" => !bool_at(snapshot, "iroriIgdb"),
        "iroriUi.libraryBackgroundPicture" => {
            get_path(snapshot, "iroriUi.libraryBackground").and_then(Value::as_str)
                != Some("picture")
        }
        "iroriUi.libraryBackgroundStrength" | "iroriUi.libraryBackgroundDim" => matches!(
            get_path(snapshot, "iroriUi.libraryBackground").and_then(Value::as_str),
            None | Some("" | "none")
        ),
        _ => false,
    }
}

/// Shared one-line group description shown under selected group headers so
/// sibling rows do not have to repeat the same explanation.
pub(crate) fn group_description_key(group_key: &str) -> Option<&'static str> {
    match group_key {
        "settings.group.upscalers" => Some("settings.group_desc.upscalers"),
        "settings.group.wine_sync" => Some("settings.group_desc.wine_sync"),
        "settings.group.artwork_sources" => Some("settings.group_desc.artwork_sources"),
        "settings.group.imports" => Some("settings.group_desc.imports"),
        _ => None,
    }
}

/// Two related short fields laid out side by side on a single row in compact
/// App Settings mode.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FieldPair {
    pub first: &'static str,
    pub second: &'static str,
    pub label_key: &'static str,
    pub help_key: &'static str,
    pub tooltip_key: &'static str,
    pub first_sublabel_key: &'static str,
    pub second_sublabel_key: &'static str,
    pub separator: Option<&'static str>,
}

pub(crate) const FIELD_PAIRS: &[FieldPair] = &[
    FieldPair {
        first: "iroriAutoUpdateFrom",
        second: "iroriAutoUpdateUntil",
        label_key: "settings.pair.update_hours",
        help_key: "settings.pair.update_hours_help",
        tooltip_key: "settings.pair.update_hours.tip",
        first_sublabel_key: "settings.pair.from",
        second_sublabel_key: "settings.pair.until",
        separator: None,
    },
    FieldPair {
        first: "gamescope.gameWidth",
        second: "gamescope.gameHeight",
        label_key: "settings.pair.game_resolution",
        help_key: "",
        tooltip_key: "settings.pair.game_resolution.tip",
        first_sublabel_key: "settings.pair.width",
        second_sublabel_key: "settings.pair.height",
        separator: Some("×"),
    },
    FieldPair {
        first: "gamescope.upscaleWidth",
        second: "gamescope.upscaleHeight",
        label_key: "settings.pair.output_resolution",
        help_key: "",
        tooltip_key: "settings.pair.output_resolution.tip",
        first_sublabel_key: "settings.pair.width",
        second_sublabel_key: "settings.pair.height",
        separator: Some("×"),
    },
    FieldPair {
        first: "gamescope.fpsLimiter",
        second: "gamescope.fpsLimiterNoFocus",
        label_key: "settings.pair.fps_limits",
        help_key: "",
        tooltip_key: "settings.pair.fps_limits.tip",
        first_sublabel_key: "settings.pair.active",
        second_sublabel_key: "settings.pair.unfocused",
        separator: None,
    },
    FieldPair {
        first: "gamepadInitialRepeatDelay",
        second: "gamepadRepeatDelay",
        label_key: "settings.pair.controller_repeat",
        help_key: "settings.pair.controller_repeat_help",
        tooltip_key: "settings.pair.controller_repeat.tip",
        first_sublabel_key: "settings.pair.delay",
        second_sublabel_key: "settings.pair.interval",
        separator: None,
    },
    FieldPair {
        first: "iroriLudusaviFullLimit",
        second: "iroriLudusaviDifferentialLimit",
        label_key: "settings.pair.ludusavi_retention",
        help_key: "settings.pair.ludusavi_retention_help",
        tooltip_key: "settings.pair.ludusavi_retention.tip",
        first_sublabel_key: "settings.pair.full_backups",
        second_sublabel_key: "settings.pair.incremental_per_full",
        separator: None,
    },
];

/// Return the [`FieldPair`] that starts with `first` followed immediately by
/// `second`.
pub(crate) fn match_pair(first: &str, second: &str) -> Option<&'static FieldPair> {
    FIELD_PAIRS
        .iter()
        .find(|p| p.first == first && p.second == second)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::registry::{FIELDS, Scope, find};

    use super::*;

    #[test]
    fn every_app_and_shared_field_on_subtabbed_pages_has_a_subtab() {
        for f in FIELDS {
            let needs_tab = match f.section {
                FieldSection::General
                | FieldSection::Controller
                | FieldSection::Saves
                | FieldSection::Advanced => f.scope == Scope::App,
                FieldSection::Wine
                | FieldSection::Performance
                | FieldSection::Gpu
                | FieldSection::Launch => f.scope == Scope::Shared,
                _ => false,
            };
            if !needs_tab {
                if f.section == FieldSection::CloudSaves {
                    assert_eq!(
                        subtab_of(f),
                        None,
                        "{} should live on Settings -> Saves",
                        f.path
                    );
                }
                continue;
            }
            let tab = subtab_of(f).unwrap_or_else(|| panic!("{} lacks a sub-tab", f.path));
            let valid = match f.section {
                FieldSection::General => GENERAL_TABS.iter().any(|t| t.id == tab),
                FieldSection::Controller => CONTROLLER_TABS.iter().any(|t| t.id == tab),
                FieldSection::Saves => BACKUP_TABS.iter().any(|t| t.id == tab),
                FieldSection::Advanced => ADVANCED_TABS.iter().any(|t| t.id == tab),
                _ => DEFAULTS_TABS
                    .iter()
                    .any(|t| t.id == tab && defaults_section_for_tab(t.id) == f.section),
            };
            assert!(valid, "{} mapped to invalid sub-tab {tab}", f.path);
        }
    }

    #[test]
    fn sidebar_groups_cover_every_settings_section_once() {
        let mut seen = HashSet::new();
        for group in SIDEBAR_GROUPS {
            for &s in group.sections {
                assert!(seen.insert(s), "duplicate sidebar section {s:?}");
            }
        }
        assert_eq!(seen.len(), SettingsSection::ALL.len());
    }

    #[test]
    fn field_pairs_share_section_and_subtab() {
        for pair in FIELD_PAIRS {
            let a = find(pair.first).unwrap_or_else(|| panic!("missing {}", pair.first));
            let b = find(pair.second).unwrap_or_else(|| panic!("missing {}", pair.second));
            assert_eq!(a.section, b.section, "{} vs {}", a.path, b.path);
            assert_eq!(a.group, b.group, "{} vs {}", a.path, b.group);
            assert_eq!(subtab_of(a), subtab_of(b), "{} vs {}", a.path, b.path);
        }
    }

    #[test]
    fn hidden_by_parent_follows_parent_state() {
        let off = serde_json::json!({
            "autoUpdateGames": false,
            "iroriAutoUpdateComponents": false,
            "addDesktopShortcuts": false,
            "addStartMenuShortcuts": false,
            "iroriAchievementNotices": false,
            "discordRPC": false,
            "iroriSunshine": { "enabled": false },
            "iroriIgdb": false,
            "iroriUi": { "libraryBackground": "none", "quickLaunchShortcut": false },
            "gamescope": { "iroriEnabled": false }
        });
        assert!(is_hidden_by_parent(
            find("iroriAutoUpdateFrom").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(
            find("iroriShortcutIconFromExe").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(
            find("panel.quick_launch").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(
            find("panel.achievement-details").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(find("discordClientId").unwrap(), &off));
        assert!(is_hidden_by_parent(find("panel.sunshine").unwrap(), &off));
        assert!(is_hidden_by_parent(find("panel.igdb").unwrap(), &off));
        assert!(is_hidden_by_parent(
            find("iroriUi.libraryBackgroundPicture").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(
            find("iroriUi.libraryBackgroundStrength").unwrap(),
            &off
        ));
        assert!(is_hidden_by_parent(
            find("gamescope.gameWidth").unwrap(),
            &off
        ));

        let game_art = serde_json::json!({
            "iroriUi": { "libraryBackground": "game_art" }
        });
        assert!(is_hidden_by_parent(
            find("iroriUi.libraryBackgroundPicture").unwrap(),
            &game_art
        ));
        assert!(!is_hidden_by_parent(
            find("iroriUi.libraryBackgroundStrength").unwrap(),
            &game_art
        ));

        let picture = serde_json::json!({
            "iroriUi": { "libraryBackground": "picture", "quickLaunchShortcut": true },
            "autoUpdateGames": true,
            "addDesktopShortcuts": true,
            "iroriAchievementNotices": true,
            "discordRPC": true,
            "iroriSunshine": { "enabled": true },
            "iroriIgdb": true,
            "gamescope": { "iroriEnabled": true }
        });
        assert!(!is_hidden_by_parent(
            find("iroriUi.libraryBackgroundPicture").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("iroriAutoUpdateFrom").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("iroriShortcutIconFromExe").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("panel.quick_launch").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("panel.achievement-details").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("discordClientId").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(
            find("panel.sunshine").unwrap(),
            &picture
        ));
        assert!(!is_hidden_by_parent(find("panel.igdb").unwrap(), &picture));
        assert!(!is_hidden_by_parent(
            find("gamescope.gameWidth").unwrap(),
            &picture
        ));
    }

    #[test]
    fn layout_keys_exist_in_english_catalog() {
        crate::i18n::register();
        for g in SIDEBAR_GROUPS {
            assert!(
                !crate::i18n::english(g.label_key).is_empty(),
                "{}",
                g.label_key
            );
        }
        for t in GENERAL_TABS
            .iter()
            .chain(CONTROLLER_TABS)
            .chain(DEFAULTS_TABS)
            .chain(GAME_PERFORMANCE_TABS)
            .chain(BACKUP_TABS)
            .chain(ADVANCED_TABS)
        {
            assert!(
                !crate::i18n::english(t.label_key).is_empty(),
                "{}",
                t.label_key
            );
        }
        assert!(
            !crate::i18n::english("settings.subtab.advanced.compat_windows").is_empty(),
            "settings.subtab.advanced.compat_windows"
        );
        for p in FIELD_PAIRS {
            assert!(
                !crate::i18n::english(p.label_key).is_empty(),
                "{}",
                p.label_key
            );
            if !p.help_key.is_empty() {
                assert!(
                    !crate::i18n::english(p.help_key).is_empty(),
                    "{}",
                    p.help_key
                );
            }
            if !p.tooltip_key.is_empty() {
                assert!(
                    !crate::i18n::english(p.tooltip_key).is_empty(),
                    "{}",
                    p.tooltip_key
                );
            }
            assert!(
                !crate::i18n::english(p.first_sublabel_key).is_empty(),
                "{}",
                p.first_sublabel_key
            );
            assert!(
                !crate::i18n::english(p.second_sublabel_key).is_empty(),
                "{}",
                p.second_sublabel_key
            );
        }
    }

    #[test]
    fn performance_and_replay_fields_split_into_separate_subtabs() {
        assert_eq!(
            subtab_of(find("panel.performance-hud").unwrap()),
            Some("performance")
        );
        assert_eq!(
            subtab_of(find("panel.optiscaler").unwrap()),
            Some("optiscaler")
        );
        assert_eq!(
            subtab_of(find("panel.ultrawide").unwrap()),
            Some("ultrawide")
        );
        assert_eq!(subtab_of(find("panel.replay").unwrap()), Some("replay"));
        assert_eq!(
            subtab_of(find("iroriReplay.enabled").unwrap()),
            Some("replay")
        );
        let tabs: Vec<_> = supported_game_performance_tabs()
            .into_iter()
            .map(|t| t.id)
            .collect();
        if cfg!(target_os = "linux") {
            assert_eq!(tabs, ["performance", "optiscaler", "ultrawide", "replay"]);
        } else if cfg!(target_os = "macos") {
            assert_eq!(tabs, ["performance", "optiscaler", "ultrawide"]);
        } else {
            assert_eq!(tabs, ["optiscaler", "ultrawide"]);
        }

        let without_opti: Vec<_> = game_performance_tabs_for(false, false)
            .into_iter()
            .map(|t| t.id)
            .collect();
        if cfg!(target_os = "linux") {
            assert_eq!(without_opti, ["performance", "ultrawide", "replay"]);
        } else if cfg!(target_os = "macos") {
            assert_eq!(without_opti, ["performance", "ultrawide"]);
        } else {
            assert_eq!(without_opti, ["ultrawide"]);
        }

        let steam_with_opti: Vec<_> = game_performance_tabs_for(true, true)
            .into_iter()
            .map(|t| t.id)
            .collect();
        if cfg!(target_os = "linux") {
            assert_eq!(
                steam_with_opti,
                ["performance", "optiscaler", "ultrawide", "replay"]
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(steam_with_opti, ["performance", "optiscaler", "ultrawide"]);
        } else {
            assert_eq!(steam_with_opti, ["optiscaler", "ultrawide"]);
        }
    }
}
