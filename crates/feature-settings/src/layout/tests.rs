use super::tabs::tab;
use gpui_kit::assets::IconName;
use std::collections::HashSet;

use crate::registry::{FIELDS, FieldSection, Scope, find};
use crate::view::SettingsSection;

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
        if matches!(
            f.path,
            "disableLogs"
                | "iroriShowLogOnLaunch"
                | "iroriArtCacheLimit"
                | "iroriCompatToolsPath"
                | "defaultWinePrefixDir"
                | "iroriCrossoverBottlesPath"
                | "iroriProtonCpuLevel"
                | "showValveProton"
        ) {
            assert_eq!(
                subtab_of(f),
                None,
                "{} lives on its dedicated settings section",
                f.path
            );
            continue;
        }
        let tab = subtab_of(f).unwrap_or_else(|| panic!("{} lacks a sub-tab", f.path));
        let valid = match f.section {
            FieldSection::General => {
                (tab == "folders" && f.path == "iroriInstallPerStore")
                    || tab == "artwork"
                    || GENERAL_TABS.iter().any(|t| t.id == tab)
            }
            FieldSection::Controller => CONTROLLER_TABS.iter().any(|t| t.id == tab),
            FieldSection::Saves => BACKUP_TABS.iter().any(|t| t.id == tab),
            FieldSection::Advanced => {
                (tab == "wine" && f.path == "allowInstallationBrokenAnticheat")
                    || matches!(tab, "artwork" | "integrations" | "app" | "recovery")
            }
            _ => DEFAULTS_TABS
                .iter()
                .any(|t| t.id == tab && defaults_sections_for_tab(t.id).contains(&f.section)),
        };
        assert!(valid, "{} mapped to invalid sub-tab {tab}", f.path);
    }
}

#[test]
fn fourteen_sidebar_items_cover_all_settings_destinations_once() {
    use super::tabs::SidebarItem::*;
    let mut pages = HashSet::new();
    let mut preferences = HashSet::new();
    for item in SIDEBAR_GROUPS.iter().flat_map(|g| g.items) {
        match *item {
            Page(section) => assert!(pages.insert(section)),
            Preference(tab) => assert!(preferences.insert(tab)),
        }
    }
    assert_eq!(preferences.len() + pages.len(), 14);
    assert_eq!(preferences, GENERAL_TABS.iter().map(|t| t.id).collect());
    for section in [
        SettingsSection::General,
        SettingsSection::Media,
        SettingsSection::Logs,
        SettingsSection::PerformanceHud,
    ] {
        assert!(pages.insert(section));
    }
    assert!(!pages.contains(&SettingsSection::Advanced));
    assert_eq!(pages.len() + 1, SettingsSection::ALL.len());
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
        "gamescope": { "iroriEnabled": false },
        "noTrayIcon": false,
        "iroriStartWithSystem": true,
        "startInTray": true
    });
    assert!(is_hidden_by_parent(
        find("iroriStartWithSystemMinimized").unwrap(),
        &off
    ));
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
    assert!(!is_hidden_by_parent(
        find("panel.achievement-details").unwrap(),
        &off
    ));
    assert!(is_hidden_by_parent(find("discordClientId").unwrap(), &off));
    assert!(is_hidden_by_parent(find("panel.sunshine").unwrap(), &off));
    assert!(!is_hidden_by_parent(find("panel.igdb").unwrap(), &off));
    assert!(is_hidden_by_parent(
        find("iroriUi.libraryBackgroundPicture").unwrap(),
        &off
    ));
    assert!(is_hidden_by_parent(
        find("iroriUi.libraryBackgroundStrength").unwrap(),
        &off
    ));
    assert!(is_hidden_by_parent(
        find("iroriUi.libraryBackgroundBlur").unwrap(),
        &off
    ));
    assert!(!is_hidden_by_parent(
        find("iroriUi.heroBannerStrength").unwrap(),
        &off
    ));
    assert!(!is_hidden_by_parent(
        find("iroriUi.showHeroLogos").unwrap(),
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
    assert!(!is_hidden_by_parent(
        find("iroriUi.libraryBackgroundBlur").unwrap(),
        &game_art
    ));
    assert!(is_segmented_choice("iroriUi.libraryBackgroundBlur"));

    let picture = serde_json::json!({
        "iroriUi": { "libraryBackground": "picture", "quickLaunchShortcut": true },
        "autoUpdateGames": true,
        "addDesktopShortcuts": true,
        "iroriAchievementNotices": true,
        "discordRPC": true,
        "iroriSunshine": { "enabled": true },
        "iroriIgdb": true,
        "gamescope": { "iroriEnabled": true },
        "noTrayIcon": false,
        "iroriStartWithSystem": true,
        "startInTray": false
    });
    assert!(!is_hidden_by_parent(
        find("iroriStartWithSystemMinimized").unwrap(),
        &picture
    ));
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

    // Big Picture backdrop blur/opacity hide only when Background is Gradient or Solid.
    for bg in ["", "art"] {
        let snap = serde_json::json!({ "iroriUi": { "bigPictureBackdrop": bg } });
        assert!(!is_hidden_by_parent(
            find("iroriBigPicture.backdropBlur").unwrap(),
            &snap
        ));
        assert!(!is_hidden_by_parent(
            find("iroriBigPicture.backdropOpacity").unwrap(),
            &snap
        ));
    }
    for bg in ["gradient", "solid"] {
        let snap = serde_json::json!({ "iroriUi": { "bigPictureBackdrop": bg } });
        assert!(is_hidden_by_parent(
            find("iroriBigPicture.backdropBlur").unwrap(),
            &snap
        ));
        assert!(is_hidden_by_parent(
            find("iroriBigPicture.backdropOpacity").unwrap(),
            &snap
        ));
    }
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
        .chain(GAME_DISPLAY_PERF_TABS)
        .chain(GAME_PERFORMANCE_TABS)
        .chain(BACKUP_TABS)
    {
        assert!(
            !crate::i18n::english(t.label_key).is_empty(),
            "{}",
            t.label_key
        );
    }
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
        Some("hud")
    );
    assert_eq!(
        subtab_of(find("panel.optiscaler").unwrap()),
        Some("optiscaler")
    );
    assert_eq!(subtab_of(find("panel.replay").unwrap()), Some("replay"));
    assert_eq!(
        subtab_of(find("iroriReplay.enabled").unwrap()),
        Some("replay")
    );
    assert_eq!(
        game_subtab_of(find("gamescope.fpsLimiterNoFocus").unwrap()),
        Some("gamescope")
    );
    let tabs: Vec<_> = supported_game_performance_tabs()
        .into_iter()
        .map(|t| t.id)
        .collect();
    if cfg!(target_os = "linux") {
        assert_eq!(tabs, ["hud", "performance", "optiscaler", "replay"]);
    } else if cfg!(any(target_os = "macos", target_os = "windows")) {
        assert_eq!(tabs, ["hud", "performance", "optiscaler"]);
    } else {
        assert_eq!(tabs, ["optiscaler"]);
    }

    let without_opti: Vec<_> = game_performance_tabs_for(false, false)
        .into_iter()
        .map(|t| t.id)
        .collect();
    if cfg!(target_os = "linux") {
        assert_eq!(without_opti, ["hud", "performance", "replay"]);
    } else if cfg!(any(target_os = "macos", target_os = "windows")) {
        assert_eq!(without_opti, ["hud", "performance"]);
    } else {
        assert!(without_opti.is_empty());
    }

    let steam_with_opti: Vec<_> = game_performance_tabs_for(true, true)
        .into_iter()
        .map(|t| t.id)
        .collect();
    if cfg!(target_os = "linux") {
        assert_eq!(
            steam_with_opti,
            ["hud", "performance", "optiscaler", "replay"]
        );
    } else if cfg!(target_os = "macos") {
        assert_eq!(steam_with_opti, ["hud", "optiscaler"]);
    } else if cfg!(target_os = "windows") {
        assert_eq!(steam_with_opti, ["hud", "performance", "optiscaler"]);
    } else {
        assert_eq!(steam_with_opti, ["optiscaler"]);
    }

    if cfg!(windows) {
        let default_tabs: Vec<_> = supported_defaults_tabs()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(default_tabs, ["launch"]);
    }
}

#[test]
fn graphics_defaults_move_to_performance_and_games_group_upscalers_under_display_gpu() {
    for path in [
        "iroriDlssUpgrade",
        "iroriDlssIndicator",
        "iroriFsr4Upgrade",
        "iroriXessUpgrade",
    ] {
        let spec = find(path).unwrap();
        assert_eq!(subtab_of(spec), Some("performance"));
        assert_eq!(game_subtab_of(spec), Some("display-perf"));
        assert!(legacy_graphics_parent(spec).is_none());
    }
    for (path, parent) in [
        ("iroriLsfg.multiplier", "iroriLsfg.enabled"),
        ("iroriSmoothMotion", "iroriSmoothMotion"),
        ("maxSharpness", "enableFSR"),
    ] {
        let spec = find(path).unwrap();
        assert_eq!(legacy_graphics_parent(spec), Some(parent));
        assert_eq!(subtab_of(spec), Some("performance"));
    }
}

/// Sub-tabs for legacy test coverage of Performance section partitioning.
const GAME_PERFORMANCE_TABS: &[SubTab] = &[
    tab("hud", "settings.page.performance_hud", IconName::Activity),
    tab(
        "performance",
        "settings.subtab.defaults.performance",
        IconName::Gauge,
    ),
    tab("optiscaler", "settings.group.optiscaler", IconName::Scaling),
    tab("replay", "settings.subtab.defaults.replay", IconName::Video),
];

/// Horizontal sub-tabs of a game's Performance section supported on the
/// current host (`Replay` is Linux-only).
fn supported_game_performance_tabs() -> Vec<SubTab> {
    game_performance_tabs_for(false, true)
}

/// Horizontal sub-tabs of a game's Performance section supported on the
/// current host and applicable to a specific game.
fn game_performance_tabs_for(is_steam: bool, supports_optiscaler: bool) -> Vec<SubTab> {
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

#[test]
fn compact_fields_keep_platform_filters_and_independent_neighbors() {
    let paths = [
        "iroriUseDxmt",
        "iroriDxmtVersion",
        "eacRuntime",
        "battlEyeRuntime",
        "addDesktopShortcuts",
        "addSteamShortcuts",
        "iroriShortcutIconFromExe",
    ];
    let fields = paths.map(|path| find(path).unwrap());
    let groups: Vec<_> = compact::groups(&fields).map(|g| g.len()).collect();
    assert_eq!(groups, [2, 2, 2, 1]);
    // With the first member hidden, the version must survive as a standalone control.
    let filtered: Vec<_> = fields.into_iter().skip(1).collect();
    let groups: Vec<_> = compact::groups(&filtered).map(|g| g.len()).collect();
    assert_eq!(groups, [1, 2, 2, 1]);
}
