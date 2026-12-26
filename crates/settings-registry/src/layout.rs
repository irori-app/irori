//! Declarative layout of the application settings views: sidebar grouping,
//! horizontal sub-tabs for long pages, dependent-field hiding, group
//! descriptions, and side-by-side field pairs.

pub mod preferences;
pub mod tabs;

use serde_json::Value;
pub use tabs::{
    BACKUP_TABS, CONTROLLER_TABS, DEFAULTS_TABS, GAME_DISPLAY_PERF_TABS, GAME_WINE_TABS,
    GENERAL_TABS, SIDEBAR_GROUPS, SubTab, defaults_sections_for_tab, supported_defaults_tabs,
};

use crate::values::{bool_at, get_path};
use crate::{FieldSection, FieldSpec};

/// Which sub-tab a registry field belongs to in compact App Settings mode
/// and in a game's sidebar sections under [`FieldSection::Performance`].
pub fn subtab_of(spec: &FieldSpec) -> Option<&'static str> {
    match spec.section {
        FieldSection::Wine => Some("wine"),
        FieldSection::Performance => {
            if spec.path == "panel.performance-hud" {
                Some("hud")
            } else if spec.path == "panel.optiscaler" {
                Some("optiscaler")
            } else if spec.path == "panel.replay" || spec.path.starts_with("iroriReplay.") {
                Some("replay")
            } else if spec.group == "settings.group.gamescope" {
                Some("gamescope")
            } else {
                Some("performance")
            }
        }
        FieldSection::Gpu => Some("performance"),
        FieldSection::Launch => Some("launch"),
        FieldSection::General => general_subtab(spec.path),
        FieldSection::Controller => controller_subtab(spec.path),
        FieldSection::Saves => Some("saves"),
        FieldSection::Advanced => advanced_subtab(spec.path),
        // CloudSaves defaults live on Settings -> Saves & backup; Appearance and Artwork stay flat.
        FieldSection::CloudSaves | FieldSection::Appearance | FieldSection::Artwork => None,
    }
}

fn controller_subtab(path: &str) -> Option<&'static str> {
    match path {
        "panel.button-map" => Some("overview"),
        "panel.game-remaps" => Some("in-game-remaps"),
        "panel.controllers" | "panel.controller-test" => Some("test"),

        _ => None,
    }
}

fn advanced_subtab(path: &str) -> Option<&'static str> {
    match path {
        "iroriAutoFillArtwork"
        | "panel.score-refresh"
        | "panel.artwork-backlog"
        | "steamGridDbApiKey"
        | "iroriIgdb"
        | "panel.igdb"
        | "iroriSteamTitleMatch"
        | "iroriSteamTagLimit"
        | "iroriGameDb"
        | "iroriLutris"
        | "iroriWikipedia"
        | "iroriVndb"
        | "iroriLaunchBox"
        | "panel.launchbox"
        | "iroriPhysicalMediaLogos"
        | "panel.screenscraper"
        | "iroriUi.programIconArt"
        | "iroriUi.animatedArtwork" => Some("artwork"),
        "githubApiToken" => Some("integrations"),
        "defaultSteamPath"
        | "action.open-windows-files"
        | "allowInstallationBrokenAnticheat"
        | "action.reset-settings" => Some("app"),
        // Relocated to their dedicated pages (`Logs`, `Storage`, `Wine & Proton`).
        "disableLogs"
        | "iroriShowLogOnLaunch"
        | "iroriArtCacheLimit"
        | "iroriCompatToolsPath"
        | "defaultWinePrefixDir"
        | "iroriCrossoverBottlesPath"
        | "iroriProtonCpuLevel"
        | "showValveProton" => None,
        _ => None,
    }
}

/// Per-game sidebar sub-tab mapping: unifies `Display & GPU` with `Frame Rate &
/// Sync` (`display-perf`) and keeps `Gamescope` on its own sub-tab under
/// `Game Settings -> Display & Performance`.
pub fn game_subtab_of(spec: &FieldSpec) -> Option<&'static str> {
    match spec.section {
        FieldSection::Performance if spec.group == "settings.group.gamescope" => Some("gamescope"),
        FieldSection::Performance
            if matches!(
                spec.group,
                "settings.group.frame_rate" | "settings.group.system"
            ) =>
        {
            Some("display-perf")
        }
        FieldSection::Gpu
            if spec.group == "settings.group.upscalers"
                || matches!(spec.path, "enableFSR" | "maxSharpness") =>
        {
            Some("upscalers")
        }
        FieldSection::Gpu => Some("display-perf"),
        _ => subtab_of(spec),
    }
}

/// Short choice fields rendered as one-click segmented capsule rails instead
/// of dropdown selects.
pub fn is_segmented_choice(path: &str) -> bool {
    matches!(
        path,
        "iroriUi.theme"
            | "iroriUi.translucency"
            | "iroriUi.density"
            | "iroriUi.aboutSectionSize"
            | "iroriUi.animatedArtwork"
            | "iroriUi.libraryBackground"
            | "iroriUi.libraryBackgroundBlur"
            | "iroriUi.coverHover"
            | "iroriUi.libraryFocusColumns"
            | "gamescope.windowType"
            | "gamescope.upscaleMethod"
            | "iroriSunshine.games"
            | "iroriProtonCpuLevel"
            | "iroriLudusaviInterval"
            | "iroriBigPicture.sounds"
            | "iroriBigPicture.idleScreen"
            | "iroriBigPicture.backdropBlur"
            | "iroriSessionTrackMode"
    )
}

fn general_subtab(path: &str) -> Option<&'static str> {
    match path {
        "uiLanguage"
        | "iroriStartWithSystem"
        | "iroriStartWithSystemMinimized"
        | "startInTray"
        | "iroriUi.startMaximized"
        | "noTrayIcon"
        | "exitToTray"
        | "minimizeOnLaunch"
        | "hideWindowOnProtocolLaunch"
        | "iroriUi.middleClickScroll"
        | "iroriUi.quickLaunchShortcut"
        | "panel.quick_launch" => Some("app"),
        "iroriUi.bigPictureLayout"
        | "iroriBigPicture.coverShape"
        | "iroriUi.bigPictureTheme"
        | "iroriUi.bigPictureAccent"
        | "iroriBigPicture.expandFocusedCover"
        | "iroriBigPicture.backdropBlur"
        | "iroriBigPicture.backdropOpacity"
        | "iroriBigPicture.customSoundPack"
        | "iroriUi.bigPictureScale"
        | "startInConsoleMode"
        | "iroriUi.bigPictureHoldButton"
        | "iroriOverlay.toggleTrigger"
        | "panel.overlay"
        | "panel.big-screen-navigation"
        | "iroriUi.bigPictureInGameMode"
        | "iroriUi.bigPictureOnController"
        | "iroriUi.bigPictureFullscreen"
        | "iroriBigPicture.sounds"
        | "iroriBigPicture.soundVolume"
        | "iroriBigPicture.idleMinutes"
        | "iroriBigPicture.idleScreen" => Some("big-picture"),
        "iroriAmbientMedia.scope"
        | "iroriAmbientMedia.gamePreviews"
        | "iroriAmbientMedia.previewDelayMs"
        | "iroriAmbientMedia.storeTrailerFallback"
        | "iroriAmbientMedia.previewSound"
        | "iroriAmbientMedia.previewVolume"
        | "iroriAmbientMedia.collectionMusic"
        | "iroriAmbientMedia.themeMusic"
        | "iroriAmbientMedia.musicVolume" => Some("artwork"),
        "panel.libraryFolders"
        | "iroriInstallPerStore"
        | "addDesktopShortcuts"
        | "addStartMenuShortcuts"
        | "iroriShortcutIconFromExe"
        | "addSteamShortcuts"
        | "iroriUi.viewerMode"
        | "iroriUi.groupCopies"
        | "iroriUi.showAgeRatings"
        | "iroriUi.ageRatingBoard"
        | "iroriUi.trailerAutoplay"
        | "iroriUi.libraryOpenDetailsOnSelect"
        | "iroriUi.sidebarRecentGames"
        | "maxRecentGames"
        | "iroriLaunchersRescan"
        | "iroriNews"
        | "iroriDeals"
        | "iroriRecomps"
        | "iroriRecompsCatalogUrl"
        | "disablePlaytimeSync"
        | "panel.removedGames" => Some("library"),
        "maxDownloadSpeed"
        | "downloadNoHttps"
        | "iroriWebDownloads.defaultFolder"
        | "iroriWebDownloads.autoExtract"
        | "iroriWebDownloads.deleteArchiveAfterExtract"
        | "iroriWebDownloads.autoAddToLibrary"
        | "panel.web-debrid"
        | "iroriWebDownloads.bittorrent"
        | "iroriWebDownloads.aria2Path"
        | "checkForUpdatesOnStartup"
        | "autoUpdateGames"
        | "iroriAutoUpdateComponents"
        | "iroriAutoUpdateFrom"
        | "iroriAutoUpdateUntil"
        | "iroriAutoUpdateUnmetered"
        | "iroriNetworkMode" => Some("downloads"),
        "iroriNotificationEmoji"
        | "iroriAchievementNotices"
        | "iroriAchievementToast.overGame"
        | "iroriFileAchievements"
        | "panel.achievement-details"
        | "discordRPC"
        | "discordClientId"
        | "iroriSunshine.enabled"
        | "iroriSunshine.games"
        | "iroriSunshine.bigPicture"
        | "iroriSunshine.address"
        | "iroriSunshine.matchClient"
        | "panel.sunshine" => Some("integrations"),
        _ => None,
    }
}

/// Whether `spec` should stay hidden in compact App Settings mode because its
/// parent feature is currently turned off.
pub fn is_hidden_by_parent(spec: &FieldSpec, snapshot: &Value) -> bool {
    // HDR stays discoverable beside its Wayland switch. Its requires rule
    // still disables the control and explains how to make it available.
    if spec.path == "enableHDR" {
        return false;
    }
    if spec
        .requires
        .iter()
        .any(|c| bool_at(snapshot, c.path) != c.equals)
    {
        return true;
    }
    match spec.path {
        "iroriStartWithSystemMinimized" => bool_at(snapshot, "startInTray"),
        "iroriAutoUpdateFrom" | "iroriAutoUpdateUntil" | "iroriAutoUpdateUnmetered" => {
            !bool_at(snapshot, "autoUpdateGames") && !bool_at(snapshot, "iroriAutoUpdateComponents")
        }
        "iroriShortcutIconFromExe" => {
            !bool_at(snapshot, "addDesktopShortcuts") && !bool_at(snapshot, "addStartMenuShortcuts")
        }
        "panel.quick_launch" => !bool_at(snapshot, "iroriUi.quickLaunchShortcut"),
        "panel.sunshine" => !bool_at(snapshot, "iroriSunshine.enabled"),
        "iroriSessionTrackProcess" => {
            get_path(snapshot, "iroriSessionTrackMode").and_then(Value::as_str) != Some("process")
        }
        "iroriSessionTrackFolder" => {
            get_path(snapshot, "iroriSessionTrackMode").and_then(Value::as_str) != Some("folder")
        }
        "iroriBigPicture.soundVolume" => {
            get_path(snapshot, "iroriBigPicture.sounds").and_then(Value::as_str) == Some("off")
        }
        "iroriBigPicture.idleScreen" => {
            get_path(snapshot, "iroriBigPicture.idleMinutes").and_then(Value::as_u64) == Some(0)
        }
        "iroriUi.libraryBackgroundPicture" => {
            get_path(snapshot, "iroriUi.libraryBackground").and_then(Value::as_str)
                != Some("picture")
        }
        "iroriUi.libraryBackgroundStrength"
        | "iroriUi.libraryBackgroundDim"
        | "iroriUi.libraryBackgroundBlur" => matches!(
            get_path(snapshot, "iroriUi.libraryBackground").and_then(Value::as_str),
            None | Some("" | "none")
        ),
        "iroriBigPicture.backdropBlur" | "iroriBigPicture.backdropOpacity" => matches!(
            get_path(snapshot, "iroriUi.bigPictureBackdrop").and_then(Value::as_str),
            Some("gradient" | "solid")
        ),
        _ => false,
    }
}

/// Shared one-line group description shown under selected group headers only
/// when needed; kept empty for self-evident groups under "Less is more".
pub fn group_description_key(_group_key: &str) -> Option<&'static str> {
    None
}

/// Two related short fields laid out side by side on a single row in compact
/// App Settings mode.
#[derive(Debug, Clone, Copy)]
pub struct FieldPair {
    pub first: &'static str,
    pub second: &'static str,
    pub label_key: &'static str,
    pub help_key: &'static str,
    pub tooltip_key: &'static str,
    pub first_sublabel_key: &'static str,
    pub second_sublabel_key: &'static str,
    pub separator: Option<&'static str>,
}

pub const FIELD_PAIRS: &[FieldPair] = &[
    FieldPair {
        first: "iroriBigPicture.sounds",
        second: "iroriBigPicture.soundVolume",
        label_key: "settings.field.nav_sounds.label",
        help_key: "",
        tooltip_key: "settings.field.nav_sounds.help",
        first_sublabel_key: "settings.pair.style",
        second_sublabel_key: "settings.pair.volume_pct",
        separator: None,
    },
    FieldPair {
        first: "iroriBigPicture.idleMinutes",
        second: "iroriBigPicture.idleScreen",
        label_key: "settings.field.idle_screen.label",
        help_key: "",
        tooltip_key: "settings.field.idle_minutes.help",
        first_sublabel_key: "settings.pair.after_min",
        second_sublabel_key: "settings.pair.style",
        separator: None,
    },
    FieldPair {
        first: "iroriUi.sidebarRecentGames",
        second: "maxRecentGames",
        label_key: "settings.pair.recent_games",
        help_key: "",
        tooltip_key: "settings.field.max_recent_games.tip",
        first_sublabel_key: "settings.pair.sidebar",
        second_sublabel_key: "settings.pair.keep",
        separator: None,
    },
    FieldPair {
        first: "iroriAutoUpdateFrom",
        second: "iroriAutoUpdateUntil",
        label_key: "settings.pair.update_hours",
        help_key: "",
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
        first: "iroriLudusaviFullLimit",
        second: "iroriLudusaviDifferentialLimit",
        label_key: "settings.pair.ludusavi_retention",
        help_key: "",
        tooltip_key: "settings.pair.ludusavi_retention.tip",
        first_sublabel_key: "settings.pair.full_backups",
        second_sublabel_key: "settings.pair.incremental_per_full",
        separator: None,
    },
];

/// Return the [`FieldPair`] that starts with `first` followed immediately by
/// `second`.
pub fn match_pair(first: &str, second: &str) -> Option<&'static FieldPair> {
    FIELD_PAIRS
        .iter()
        .find(|p| p.first == first && p.second == second)
}

/// Only expose existing legacy defaults, so they can be reviewed and switched
/// off without rewriting global or per-game values on startup.
pub fn legacy_graphics_parent(spec: &FieldSpec) -> Option<&'static str> {
    match spec.path {
        "enableFSR" | "maxSharpness" => Some("enableFSR"),
        "iroriSmoothMotion" => Some("iroriSmoothMotion"),
        _ if spec.group == "settings.group.frame_generation" => Some("iroriLsfg.enabled"),
        _ => None,
    }
}

/// Whether `path` on `subtab` renders its tooltip text inline as row help.
pub fn has_inline_help(subtab: Option<&str>, path: &str) -> bool {
    (matches!(subtab, Some("display-perf" | "performance" | "upscalers"))
        && matches!(
            path,
            "enableFSR"
                | "enableHDR"
                | "useGameMode"
                | "enableWineWayland"
                | "iroriGpu"
                | "iroriWineDpi"
                | "iroriShaderCacheSize"
                | "iroriFsr4Upgrade"
                | "iroriXessUpgrade"
                | "iroriDlssUpgrade"
        ))
        || matches!(subtab, Some("downloads" | "integrations"))
        || path == "iroriAutoFillArtwork"
}
