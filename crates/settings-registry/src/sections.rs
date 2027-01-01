//! Top-level sections of the application settings page (`SettingsView`).

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;
use irori_ui::nav;

use crate::FieldSection;
use crate::english;

pub const PLAYBACK: [&str; 5] = [
    "iroriUi.trailerAutoplay",
    "iroriAmbientMedia.scope",
    "iroriAmbientMedia.gamePreviews",
    "iroriAmbientMedia.previewDelayMs",
    "iroriAmbientMedia.storeTrailerFallback",
];

pub const AUDIO: [&str; 5] = [
    "iroriAmbientMedia.previewSound",
    "iroriAmbientMedia.previewVolume",
    "iroriAmbientMedia.collectionMusic",
    "iroriAmbientMedia.themeMusic",
    "iroriAmbientMedia.musicVolume",
];

/// Artwork controls shown alongside playback and audio.
pub const ART_IMAGES: [&str; 2] = ["iroriPhysicalMediaLogos", "iroriUi.programIconArt"];
pub const PLAYBACK_IMAGES: [&str; 1] = ["iroriUi.animatedArtwork"];

/// Sections of the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    WineManager,
    Emulators,
    General,
    Controller,
    GameDefaults,
    PerformanceHud,
    Appearance,
    Media,
    Storage,
    Addons,
    Advanced,
    Backup,
    Logs,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 14] = [
        SettingsSection::WineManager,
        SettingsSection::Emulators,
        SettingsSection::General,
        SettingsSection::Controller,
        SettingsSection::GameDefaults,
        SettingsSection::PerformanceHud,
        SettingsSection::Appearance,
        SettingsSection::Media,
        SettingsSection::Storage,
        SettingsSection::Addons,
        SettingsSection::Advanced,
        SettingsSection::Backup,
        SettingsSection::Logs,
        SettingsSection::About,
    ];

    /// Whether this settings section is available on the current host.
    pub fn supported_on_host(self) -> bool {
        match self {
            SettingsSection::PerformanceHud => {
                irori_settings_schema::HudBackend::current().is_supported()
            }
            SettingsSection::WineManager => !cfg!(windows),
            _ => true,
        }
    }

    /// Whether this section hosts an embedded management view that owns its
    /// own page header, layout width and scrolling.
    pub fn is_embedded(self) -> bool {
        matches!(
            self,
            SettingsSection::WineManager | SettingsSection::Emulators | SettingsSection::Addons
        )
    }

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
            SettingsSection::WineManager => "wine-manager",
            SettingsSection::Emulators => "emulators",
            SettingsSection::General => "general",
            SettingsSection::Controller => "controller",
            SettingsSection::GameDefaults => "game-defaults",
            SettingsSection::PerformanceHud => "hud",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Media => "media",
            SettingsSection::Storage => "storage",
            SettingsSection::Addons => "addons",
            SettingsSection::Advanced => "advanced",
            SettingsSection::Backup => "backup",
            SettingsSection::Logs => "logs",
            SettingsSection::About => "about",
        }
    }

    /// Parse a route id; accepts Heroic's route names. Unknown or unsupported
    /// ids open General.
    pub fn from_id(id: &str) -> Self {
        let parsed = match id {
            "wine-manager" | "wine_manager" | "proton" => SettingsSection::WineManager,
            "emulators" | "emulation" | "roms" => SettingsSection::Emulators,
            "game-defaults" | "games" | "games_settings" | "wine" | "defaults" => {
                SettingsSection::GameDefaults
            }
            "controller" | "controllers" | "gamepad" | "buttons" => SettingsSection::Controller,
            "hud" | "mangohud" | "metal-hud" | "performance-hud" => SettingsSection::PerformanceHud,
            "appearance"
            | "appearance/theme"
            | "appearance/library"
            | "appearance/accessibility"
            | "appearance/packs"
            | "accessibility"
            | "packs"
            | "theme" => SettingsSection::Appearance,
            "addons" | "addon" | "extensions" | "extension" | "pack" => SettingsSection::Addons,
            "storage" | "storage-caches" | "disks" | "cleanup" => SettingsSection::Storage,
            "media" | "advanced/artwork" | "advanced/media" => SettingsSection::Media,
            "advanced" | "advanced/system" | "advanced/compat" => SettingsSection::Advanced,
            "backup" | "restore" | "export" | "sync" | "saves" | "ludusavi" | "save-backups" => {
                SettingsSection::Backup
            }
            "logs" | "log" => SettingsSection::Logs,
            "about" | "system" | "systeminfo" | "system-info" => SettingsSection::About,
            _ => SettingsSection::General,
        };
        if parsed.supported_on_host() {
            parsed
        } else {
            SettingsSection::General
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            SettingsSection::WineManager => {
                if cfg!(target_os = "macos") {
                    "settings.page.wine_manager_macos"
                } else {
                    "settings.page.wine_manager"
                }
            }
            SettingsSection::Emulators => "settings.page.emulators",
            SettingsSection::General => "settings.page.general",
            SettingsSection::Controller => "settings.page.controller",
            SettingsSection::GameDefaults => "settings.page.game_defaults",
            SettingsSection::PerformanceHud => "settings.page.performance_hud",
            SettingsSection::Appearance => "settings.page.appearance",
            SettingsSection::Storage => "settings.page.storage",
            SettingsSection::Addons => "settings.page.addons",
            SettingsSection::Media => "settings.subtab.advanced.artwork",
            SettingsSection::Advanced => "settings.page.advanced",
            SettingsSection::Backup => "settings.page.backup",
            SettingsSection::Logs => "settings.page.logs",
            SettingsSection::About => "settings.page.about",
        }
    }

    /// Name of the section in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    /// Name of the section in English (for bilingual search).
    pub fn english_label(self) -> &'static str {
        english(self.label_key())
    }

    /// Top-level route that opens this settings section.
    pub fn route(self) -> nav::Route {
        match self {
            SettingsSection::WineManager => nav::Route::WineManager,
            SettingsSection::Emulators => nav::Route::Emulators,
            other => nav::Route::Settings(other.id().into()),
        }
    }

    /// Map a registry [`FieldSection`] to the settings page that hosts it.
    pub fn from_field_section(section: FieldSection) -> Self {
        match section {
            FieldSection::General => SettingsSection::General,
            FieldSection::Controller => SettingsSection::Controller,
            FieldSection::Appearance => SettingsSection::Appearance,
            FieldSection::Advanced => SettingsSection::Advanced,
            FieldSection::Saves | FieldSection::CloudSaves => SettingsSection::Backup,
            FieldSection::Wine
            | FieldSection::Performance
            | FieldSection::Gpu
            | FieldSection::Launch
            | FieldSection::Artwork => SettingsSection::GameDefaults,
        }
    }

    /// Canonical home `(section, subtab)` for a registry [`crate::FieldSpec`],
    /// accounting for fields whose UI lives on dedicated pages (`Logs`,
    /// `Storage`, `Wine & Proton`).
    pub fn home_for_spec(spec: &crate::FieldSpec) -> (Self, Option<&'static str>) {
        match spec.path {
            "disableLogs" | "iroriShowLogOnLaunch" => (SettingsSection::Logs, None),
            "allowInstallationBrokenAnticheat" => (Self::GameDefaults, Some("wine")),
            "iroriInstallPerStore" | "panel.libraryFolders" => {
                (SettingsSection::Storage, Some("folders"))
            }
            "iroriArtCacheLimit" => (SettingsSection::Storage, Some("cleanup")),
            "iroriCompatToolsPath"
            | "defaultWinePrefixDir"
            | "iroriCrossoverBottlesPath"
            | "iroriProtonCpuLevel"
            | "showValveProton" => (SettingsSection::WineManager, Some("settings")),
            _ => {
                let tab = crate::layout::subtab_of(spec);
                if tab == Some("artwork") {
                    let display = spec.path.starts_with("iroriAmbientMedia.")
                        || PLAYBACK.contains(&spec.path)
                        || PLAYBACK_IMAGES.contains(&spec.path);
                    (
                        Self::Media,
                        Some(if display { "display" } else { "library" }),
                    )
                } else if spec.section == FieldSection::Advanced {
                    (Self::General, tab)
                } else {
                    (Self::from_field_section(spec.section), tab)
                }
            }
        }
    }

    /// Icon representing this settings section.
    pub fn icon(self) -> IconName {
        match self {
            SettingsSection::WineManager => IconName::Wine,
            SettingsSection::Emulators => IconName::Joystick,
            SettingsSection::General => IconName::Settings,
            SettingsSection::Controller => IconName::Gamepad2,
            SettingsSection::GameDefaults => IconName::SlidersHorizontal,
            SettingsSection::PerformanceHud => IconName::Activity,
            SettingsSection::Appearance => IconName::Palette,
            SettingsSection::Storage => IconName::HardDrive,
            SettingsSection::Addons => IconName::Puzzle,
            SettingsSection::Media => IconName::Images,
            SettingsSection::Advanced => IconName::Wrench,
            SettingsSection::Backup => IconName::DatabaseBackup,
            SettingsSection::Logs => IconName::ScrollText,
            SettingsSection::About => IconName::Info,
        }
    }

    /// English search terms for this section (used by both settings search and
    /// the global command palette).
    pub fn search_keywords(self) -> &'static str {
        match self {
            SettingsSection::WineManager => {
                "wine proton ge-proton umu runner prefix prefixes bottle download version rollback share proton with steam install proton downloads into steam downloadProtonToSteam compatibilitytools"
            }
            SettingsSection::Emulators => {
                "emulators emulation rom roms bios retroarch cores retroachievements console systems"
            }
            SettingsSection::General => {
                "reset factory redefinir general app language folder install updates tray window autostart startup big screen big picture console tv quick launch stores shortcuts downloads network discord sunshine library achievements notifications news deals recomp"
            }
            SettingsSection::Controller => {
                "controller controllers gamepad buttons mapping pointer overlay guide chord remap calibrate test"
            }
            SettingsSection::GameDefaults => {
                "game defaults default launch wine proton compatibility performance gpu graphics clips replay saves gamescope gamemode optiscaler"
            }
            SettingsSection::PerformanceHud => {
                "performance hud mangohud metal overlay fps frametime gpu cpu vram temperature in-game stats start hidden no_display"
            }
            SettingsSection::Appearance => {
                "appearance theme colors accent translucency font size layout covers library accessibility reduce motion"
            }
            SettingsSection::Media => {
                "media artwork animated gif webp metadata screenscraper steamgriddb igdb vndb launchbox gamedb lutris wikipedia steam tags covers videos roms"
            }
            SettingsSection::Addons => {
                "addons addon extensions extension packs theme pack layout pack custom store adapter permissions consent safe mode kill switch complementos pacotes temas"
            }
            SettingsSection::Storage => {
                "storage disk drive space size free clean cleanup delete prefix cache clear artwork stores stale metadata"
            }
            SettingsSection::Backup => {
                "game saves save backups ludusavi snapshots cloud backup restore sync export csv json schedule automatic computers devices webdav rclone settings library"
            }
            SettingsSection::Advanced => {
                "advanced steam folder windows files anti-cheat github token api rate limit paths reset defaults factory redefinir danger system"
            }
            SettingsSection::Logs => {
                "logs log launcher debug diagnostics disablelogs disable_logs write diagnostic logs turn off logs logs folder open logs folder show file report problem crash panic backtrace show open launch game starts output console"
            }
            SettingsSection::About => {
                "about system information hardware cpu gpu memory driver vulkan os kernel display monitor hdr vrr version license credits update check for new versions automatic update iroriCheckForAppUpdates feedback bug issue tour report"
            }
        }
    }

    pub fn field_section(self) -> Option<FieldSection> {
        match self {
            SettingsSection::General => Some(FieldSection::General),
            SettingsSection::Controller => Some(FieldSection::Controller),
            SettingsSection::Appearance => Some(FieldSection::Appearance),
            SettingsSection::Media | SettingsSection::Advanced => Some(FieldSection::Advanced),
            _ => None,
        }
    }
}

#[test]
fn addons_routes_keep_their_identity() {
    for route in ["addons", "extensions"] {
        assert_eq!(SettingsSection::from_id(route).id(), "addons");
    }
}
