//! Library artwork services and the fields used to configure each service.
use gpui_kit::{App, Hsla, SharedString, assets::IconName, component::ActiveTheme as _};
use irori_ui::i18n::t;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Roms,
    Grid,
    Igdb,
    Local,
}

impl Provider {
    pub const ALL: [Self; 4] = [Self::Roms, Self::Grid, Self::Igdb, Self::Local];

    pub fn name(self) -> &'static str {
        match self {
            Self::Roms => "ScreenScraper",
            Self::Grid => "SteamGridDB",
            Self::Igdb => "IGDB",
            Self::Local => "LaunchBox",
        }
    }

    pub fn field(self) -> &'static str {
        match self {
            Self::Roms => "panel.screenscraper",
            Self::Grid => "steamGridDbApiKey",
            Self::Igdb => "panel.igdb",
            Self::Local => "iroriLaunchBox",
        }
    }

    pub fn contains(self, path: &str) -> bool {
        self.field() == path
            || matches!(
                (self, path),
                (Self::Igdb, "iroriIgdb") | (Self::Local, "panel.launchbox")
            )
    }

    pub fn card(self, cx: &App) -> (&'static str, SharedString, IconName, Hsla) {
        let theme = cx.theme();
        match self {
            Self::Roms => (
                "media-roms",
                t("settings.media.roms"),
                IconName::Gamepad2,
                theme.magenta,
            ),
            Self::Grid => (
                "media-grid",
                t("settings.media.grid"),
                IconName::Image,
                theme.blue,
            ),
            Self::Igdb => (
                "media-igdb",
                t("settings.media.igdb"),
                IconName::LibraryBig,
                theme.primary,
            ),
            Self::Local => (
                "media-local",
                t("settings.media.local"),
                IconName::DatabaseBackup,
                theme.success,
            ),
        }
    }
}

pub const PROVIDERS: [&str; 5] = [
    "iroriGameDb",
    "iroriLutris",
    "iroriWikipedia",
    "iroriIgdb",
    "iroriVndb",
];

pub fn source_path(key: &str) -> Option<&'static str> {
    Some(match key {
        "GameDB" => "iroriGameDb",
        "VNDB" => "iroriVndb",
        "Wikipedia" => "iroriWikipedia",
        "Lutris" => "iroriLutris",
        _ => return None,
    })
}
