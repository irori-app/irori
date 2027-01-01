//! Group placement shared by the preference cards and field navigation.
use crate::FieldSpec;

pub const LOOK: [(&str, &str); 4] = [
    ("look-tab-0", "settings.group.theme"),
    ("look-tab-1", "settings.pref.background"),
    ("look-tab-2", "settings.group.interface"),
    ("look-tab-3", "settings.pref.game"),
];
pub const SCREEN: [(&str, &str); 4] = [
    ("big-screen-start", "settings.pref.start_sound"),
    ("big-screen-look", "settings.pref.visual"),
    ("big-screen-nav", "settings.big_screen.navigation"),
    ("big-screen-game", "settings.big_screen.during"),
];

pub fn ordered_fields(key: &str, fields: &[&'static FieldSpec]) -> Vec<&'static FieldSpec> {
    let mut rows: Vec<_> = fields.iter().copied().filter(|f| area(f) == key).collect();
    if key == "settings.group.sunshine" {
        rows.sort_by_key(|f| match f.path {
            "iroriSunshine.enabled" => 0,
            "iroriSunshine.address" => 1,
            "panel.sunshine" => 2,
            _ => 3,
        });
    }
    if key == "settings.group.new_installs" {
        rows.sort_by_key(|f| f.path == "iroriShortcutIconFromExe");
    }
    rows
}

pub fn area(f: &FieldSpec) -> &'static str {
    match f.path {
        "iroriUi.heroBannerStrength" | "iroriUi.showHeroLogos" => "settings.pref.game",
        "panel.web-debrid" => "settings.pref.debrid",
        "iroriWebDownloads.bittorrent" | "iroriWebDownloads.aria2Path" | "downloadNoHttps" => {
            "settings.pref.torrents"
        }
        "noTrayIcon" | "exitToTray" | "startInTray" | "minimizeOnLaunch" => "settings.pref.tray",
        "panel.removedGames" => "settings.field.panel_removed_games.label",
        "iroriUi.translucency" => "settings.field.ui_translucency.label",
        "iroriUi.accentColor" => "settings.field.ui_accent_color.label",
        "iroriUi.wallpaperColors" | "iroriUi.wallpaperColorsFile" => {
            "settings.field.ui_wallpaper_colors.label"
        }
        "iroriBigPicture.sounds"
        | "iroriBigPicture.soundVolume"
        | "iroriBigPicture.customSoundPack" => "settings.field.nav_sounds.label",
        "iroriBigPicture.idleMinutes" | "iroriBigPicture.idleScreen" => {
            "settings.field.idle_screen.label"
        }
        "iroriUi.bigPictureScale" | "iroriUi.bigPictureFullscreen" => "settings.group.display",
        "panel.big-screen-navigation" => "settings.big_screen.navigation",
        "panel.overlay" | "iroriOverlay.toggleTrigger" => "settings.big_screen.during",
        "iroriUi.bigPictureHoldButton"
        | "panel.steam-guide-overlay"
        | "startInConsoleMode"
        | "iroriUi.bigPictureOnController"
        | "iroriUi.bigPictureInGameMode" => "settings.big_screen.access",
        "iroriNews"
        | "iroriDeals"
        | "iroriRecomps"
        | "iroriRecompsCatalogUrl"
        | "iroriLaunchersRescan"
        | "disablePlaytimeSync" => "settings.pref.stores",
        _ if f.group == "settings.group.game_page" => "settings.pref.game",
        _ => f.group,
    }
}

pub fn tab(key: &str) -> usize {
    match key {
        "settings.group.display"
        | "settings.field.nav_sounds.label"
        | "settings.group.background"
        | "settings.field.ui_translucency.label"
        | "settings.group.big_picture" => 1,
        "settings.group.interface"
        | "settings.group.sidebar"
        | "settings.group.library_look"
        | "settings.big_screen.navigation" => 2,
        "settings.big_screen.during" | "settings.pref.game" | "settings.group.game_page" => 3,
        _ => 0,
    }
}

pub fn folded(key: &str) -> bool {
    matches!(
        key,
        "settings.group.paths_system"
            | "settings.pref.torrents"
            | "settings.group.danger_zone"
            | "settings.group.new_installs"
            | "settings.pref.stores"
            | "settings.field.panel_removed_games.label"
    )
}

/// Sort by row first, so small displays keep primary groups ahead of disclosures.
pub fn position(key: &str) -> (u8, bool) {
    match key {
        "settings.group.discord" | "settings.group.updates" => (1, false),
        "settings.group.web_downloads" | "settings.group.sunshine" => (2, true),
        "settings.pref.debrid" | "settings.group.github" => (3, true),
        "settings.pref.torrents" => (4, true),
        "settings.pref.tray"
        | "settings.group.library"
        | "settings.field.nav_sounds.label"
        | "settings.field.ui_accent_color.label"
        | "settings.field.ui_translucency.label"
        | "settings.group.library_look" => (0, true),
        "settings.group.paths_system"
        | "settings.group.new_installs"
        | "settings.group.display" => (1, false),
        "settings.group.quick_launch"
        | "settings.field.ui_wallpaper_colors.label"
        | "settings.field.idle_screen.label"
        | "settings.pref.stores" => (1, true),
        "settings.field.panel_removed_games.label" | "settings.group.danger_zone" => (2, false),
        _ => (0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_page_preferences_map_to_game_page_tab() {
        assert_eq!(tab("settings.group.game_page"), 3);
        for path in [
            "iroriUi.aboutSectionSize",
            "iroriUi.showGamePageCompatBadges",
            "panel.default-detail-rows",
            "iroriUi.heroBannerStrength",
            "iroriUi.showHeroLogos",
        ] {
            let spec = crate::FIELDS
                .iter()
                .find(|f| f.path == path)
                .unwrap_or_else(|| panic!("missing appearance field {path}"));
            assert_eq!(
                area(spec),
                "settings.pref.game",
                "field {path} must belong to settings.pref.game so Appearance look_tab == 3 renders it"
            );
            assert_eq!(
                tab(area(spec)),
                3,
                "field {path} (group={}) must live in Appearance -> Game page tab (3)",
                spec.group
            );
        }
    }
}
