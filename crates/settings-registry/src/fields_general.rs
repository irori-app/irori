use super::options::{
    AGE_RATING_BOARDS, LANGUAGES, NEEDS_ACHIEVEMENT_NOTICES, NEEDS_AGE_RATINGS, NEEDS_DISCORD,
    NEEDS_EXIT_TO_TRAY, NEEDS_START_WITH_SYSTEM, NEEDS_SUNSHINE, NEEDS_TRAY, SUNSHINE_GAMES,
    UPDATE_HOURS,
};
use super::primitives::str_opt;
use super::types::{
    ChoiceOption, CustomKind,
    FieldKind::{self, Choice, Custom, Panel, Text, Toggle},
    FieldSection::General,
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, app, when,
};

const SIDEBAR_GAME_ART: &[ChoiceOption] = &[
    str_opt("cover", "settings.option.sidebar_game_art.cover"),
    str_opt("icon", "settings.option.sidebar_game_art.icon"),
    str_opt("none", "settings.option.sidebar_game_art.none"),
];

const TITLE_BAR_MEDIA: &[ChoiceOption] = &[
    str_opt("all", "settings.option.title_bar_media.all"),
    str_opt("irori_only", "settings.option.title_bar_media.irori_only"),
    str_opt("off", "settings.option.title_bar_media.off"),
];

const G_TRAY: &str = "settings.group.tray_and_window";
const G_FOLDERS: &str = "settings.group.folders";
const G_NEW: &str = "settings.group.new_installs";
const G_QL: &str = "settings.group.quick_launch";
const G_UPD: &str = "settings.group.updates";
const G_NET: &str = "settings.group.network";
const G_LIB: &str = "settings.group.library";
const G_NOTIF: &str = "settings.group.notifications";
const G_STORE: &str = "settings.group.storefront";
const G_DISCORD: &str = "settings.group.discord";
const G_SUN: &str = "settings.group.sunshine";

const fn general(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, General, g, k)
}

const fn tray(p: &'static str, l: &'static str) -> FieldSpec {
    general(p, l, G_TRAY, Toggle)
}

const fn lib(p: &'static str, l: &'static str) -> FieldSpec {
    general(p, l, G_LIB, Toggle)
}

const fn sun(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    general(p, l, G_SUN, k).requires(NEEDS_SUNSHINE)
}

pub(super) const BASICS_AND_WINDOW: &[FieldSpec] = &[
    // ---- General: App & startup ----
    general(
        "uiLanguage",
        "settings.field.ui_language.label",
        G_TRAY,
        Choice(&LANGUAGES),
    )
    .tooltip("settings.field.ui_language.tip")
    .keywords(&["language", "locale", "translation", "interface"]),
    general(
        "panel.libraryFolders",
        "settings.field.panel_library_folders.label",
        G_FOLDERS,
        Panel(PanelKind::LibraryFolders),
    )
    .tooltip("settings.field.panel_library_folders.help")
    .keywords(&[
        "library",
        "folders",
        "drive",
        "sd card",
        "move",
        "install",
        "default",
        "default install folder",
        "path",
        "directory",
        "games",
    ]),
    general(
        "iroriInstallPerStore",
        "settings.field.install_per_store.label",
        G_FOLDERS,
        Toggle,
    )
    .tooltip("settings.field.install_per_store.tip")
    .keywords(&["path", "directory", "folder", "store", "install"]),
    general(
        "addDesktopShortcuts",
        "settings.field.add_desktop_shortcuts.label",
        G_NEW,
        Toggle,
    )
    .tooltip("settings.field.add_desktop_shortcuts.tip")
    .keywords(&["shortcut", "desktop"]),
    general(
        "addStartMenuShortcuts",
        "settings.field.add_start_menu_shortcuts.label",
        G_NEW,
        Toggle,
    )
    .tooltip("settings.field.add_start_menu_shortcuts.tip")
    .keywords(&["shortcut", "start menu", "applications"]),
    general(
        "iroriShortcutIconFromExe",
        "settings.field.shortcut_icon_from_exe.label",
        G_NEW,
        Toggle,
    )
    .tooltip("settings.field.shortcut_icon_from_exe.help")
    .keywords(&["shortcut", "icon", "exe", "program"]),
    general(
        "addSteamShortcuts",
        "settings.field.add_steam_shortcuts.label",
        G_NEW,
        Toggle,
    )
    .tooltip("settings.field.add_steam_shortcuts.tip")
    .keywords(&["steam", "shortcut", "deck"]),
    // ---- General: Startup & tray ----
    general(
        "noTrayIcon",
        "settings.field.tray_icon.label",
        G_TRAY,
        Custom(CustomKind::TrayIcon),
    )
    .tooltip("settings.field.tray_icon.tip")
    .keywords(&[
        "tray",
        "systray",
        "icon",
        "off",
        "hide",
        "show",
        "generic",
        "theme",
        "os",
        "system",
        "gamepad",
        "silhouette",
        "dark",
        "symbolic",
        "monochrome",
        "logo",
    ]),
    tray("exitToTray", "settings.field.exit_to_tray.label")
        .tooltip("settings.field.exit_to_tray.tip")
        .keywords(&["tray", "exit", "close", "background"])
        .requires(NEEDS_TRAY),
    tray("startInTray", "settings.field.start_in_tray.label")
        .tooltip("settings.field.start_in_tray.tip")
        .keywords(&["tray", "minimized", "startup"])
        .requires(NEEDS_EXIT_TO_TRAY),
    tray(
        "minimizeOnLaunch",
        "settings.field.minimize_on_launch.label",
    )
    .tooltip("settings.field.minimize_on_launch.tip")
    .keywords(&["minimize", "hide", "launch"])
    .requires(NEEDS_TRAY),
    tray(
        "iroriStartWithSystem",
        "settings.field.start_with_system.label",
    )
    .tooltip("settings.field.start_with_system.tip")
    .keywords(&["autostart", "login", "startup", "boot", "log in"]),
    tray(
        "iroriStartWithSystemMinimized",
        "settings.field.start_with_system_minimized.label",
    )
    .tooltip("settings.field.start_with_system_minimized.tip")
    .keywords(&["autostart", "tray", "minimized", "startup"])
    .requires(NEEDS_START_WITH_SYSTEM),
    tray(
        "iroriUi.startMaximized",
        "settings.field.ui_start_maximized.label",
    )
    .tooltip("settings.field.ui_start_maximized.tip")
    .keywords(&["maximize", "maximized", "window", "startup", "full size"]),
    tray(
        "hideWindowOnProtocolLaunch",
        "settings.field.hide_window_on_protocol_launch.label",
    )
    .tooltip("settings.field.hide_window_on_protocol_launch.tip")
    .keywords(&["protocol", "url", "heroic://", "link", "shortcut"]),
    tray(
        "iroriUi.middleClickScroll",
        "settings.field.ui_middle_click_scroll.label",
    )
    .tooltip("settings.field.ui_middle_click_scroll.tip")
    .keywords(&[
        "middle",
        "mouse",
        "scroll",
        "autoscroll",
        "wheel",
        "drag",
        "scrollanywhere",
    ]),
    general(
        "iroriUi.titleBarMedia",
        "settings.field.ui_title_bar_media.label",
        G_TRAY,
        Choice(TITLE_BAR_MEDIA),
    )
    .tooltip("settings.field.ui_title_bar_media.tip")
    .keywords(&[
        "title bar",
        "top bar",
        "media",
        "mini-player",
        "mini player",
        "player",
        "music",
        "audio",
        "now playing",
        "ambient",
        "external",
        "system audio",
        "spotify",
        "mpris",
    ]),
    general(
        "iroriUi.quickLaunchShortcut",
        "settings.field.quick_launch_shortcut.label",
        G_QL,
        Toggle,
    )
    .tooltip("settings.field.quick_launch_shortcut.help")
    .keywords(&[
        "quick launch",
        "launcher",
        "palette",
        "shortcut",
        "hotkey",
        "keyboard",
    ]),
    general(
        "panel.quick_launch",
        "settings.field.panel_quick_launch.label",
        G_QL,
        Panel(PanelKind::QuickLaunch),
    )
    .keywords(&["quick launch", "launcher", "shortcut", "hotkey", "command"]),
];

pub(super) const UPDATES_AND_INTEGRATIONS: &[FieldSpec] = &[
    // ---- General: Updates & Network ----
    general(
        "checkForUpdatesOnStartup",
        "settings.field.check_for_updates_on_startup.label",
        G_UPD,
        Toggle,
    )
    .tooltip("settings.field.check_for_updates_on_startup.tip")
    .keywords(&["update", "startup"]),
    general(
        "autoUpdateGames",
        "settings.field.auto_update_games.label",
        G_UPD,
        Toggle,
    )
    .tooltip("settings.field.auto_update_games.tip")
    .keywords(&["update", "automatic"]),
    general(
        "iroriAutoUpdateComponents",
        "settings.field.auto_update_components.label",
        G_UPD,
        Toggle,
    )
    .tooltip("settings.field.auto_update_components.tip")
    .keywords(&["update", "automatic", "wine", "proton", "dxvk", "emulator"]),
    general(
        "iroriAutoUpdateFrom",
        "settings.field.auto_update_from.label",
        G_UPD,
        Choice(UPDATE_HOURS),
    )
    .tooltip("settings.field.auto_update_from.tip")
    .keywords(&["update", "schedule", "night", "window", "time"]),
    general(
        "iroriAutoUpdateUntil",
        "settings.field.auto_update_until.label",
        G_UPD,
        Choice(UPDATE_HOURS),
    )
    .tooltip("settings.field.auto_update_until.tip")
    .keywords(&["update", "schedule", "night", "window", "time"]),
    general(
        "iroriAutoUpdateUnmetered",
        "settings.field.auto_update_unmetered.label",
        G_UPD,
        Toggle,
    )
    .tooltip("settings.field.auto_update_unmetered.tip")
    .keywords(&["update", "metered", "data limit", "mobile", "hotspot"]),
    general(
        "iroriNetworkMode",
        "settings.field.network_mode.label",
        G_NET,
        Custom(CustomKind::NetworkMode),
    )
    .tooltip("settings.field.network_mode.help")
    .keywords(&[
        "offline",
        "online",
        "network",
        "internet",
        "connection",
        "airplane",
    ]),
    general(
        "downloadNoHttps",
        "settings.field.download_no_https.label",
        G_NET,
        Toggle,
    )
    .tag(Verbatim("Epic"))
    .tooltip("settings.field.download_no_https.tip")
    .keywords(&["https", "lancache", "cdn", "cache"]),
    // ---- General: Library ----
    lib("iroriUi.viewerMode", "settings.field.ui_viewer_mode.label")
        .tooltip("settings.field.ui_viewer_mode.tip")
        .keywords(&[
            "viewer",
            "viewer mode",
            "read-only",
            "browse",
            "hide play",
            "launch",
            "install",
            "showcase",
            "kiosk",
        ]),
    lib(
        "iroriUi.groupCopies",
        "settings.field.ui_group_copies.label",
    )
    .tooltip("settings.field.ui_group_copies.tip")
    .keywords(&["copies", "duplicate", "stores", "merge", "combine", "group"]),
    lib(
        "iroriUi.showAgeRatings",
        "settings.field.ui_show_age_ratings.label",
    )
    .tooltip("settings.field.ui_show_age_ratings.help")
    .keywords(&["age", "rating", "pegi", "esrb", "usk", "cero", "board"]),
    general(
        "iroriUi.ageRatingBoard",
        "settings.field.ui_age_rating_board.label",
        G_LIB,
        Choice(AGE_RATING_BOARDS),
    )
    .tooltip("settings.field.ui_age_rating_board.help")
    .keywords(&[
        "age", "rating", "pegi", "esrb", "usk", "cero", "board", "region",
    ])
    .requires(NEEDS_AGE_RATINGS),
    lib(
        "iroriUi.trailerAutoplay",
        "settings.field.ui_trailer_autoplay.label",
    )
    .tooltip("settings.field.ui_trailer_autoplay.help")
    .keywords(&["trailer", "video", "movie", "autoplay", "ffmpeg"]),
    lib(
        "iroriUi.libraryOpenDetailsOnSelect",
        "settings.field.ui_open_details_on_select.label",
    )
    .tooltip("settings.field.ui_open_details_on_select.help")
    .keywords(&["click", "drawer", "details", "select", "grid", "panel"]),
    lib(
        "iroriUi.sidebarRecentGames",
        "settings.field.ui_sidebar_recent_games.label",
    )
    .tooltip("settings.field.ui_sidebar_recent_games.tip")
    .keywords(&[
        "recent",
        "recently played",
        "sidebar",
        "hide",
        "navigation",
        "history",
    ]),
    general(
        "maxRecentGames",
        "settings.field.max_recent_games.label",
        G_LIB,
        Text(TextKind::Number { min: 1, max: 20 }),
    )
    .tooltip("settings.field.max_recent_games.tip")
    .keywords(&["recent", "tray", "history", "recently played"]),
    general(
        "iroriUi.sidebarGameArt",
        "settings.field.ui_sidebar_game_art.label",
        G_LIB,
        Choice(SIDEBAR_GAME_ART),
    )
    .tooltip("settings.field.ui_sidebar_game_art.tip")
    .keywords(&[
        "sidebar",
        "icon",
        "cover",
        "artwork",
        "thumbnail",
        "pinned",
        "recent",
        "none",
        "text",
    ]),
    general(
        "iroriLaunchersRescan",
        "settings.field.launchers_rescan.label",
        G_LIB,
        Text(TextKind::Number { min: 0, max: 1440 }),
    )
    .tooltip("settings.field.launchers_rescan.tip")
    .keywords(&[
        "battle.net",
        "ea",
        "ubisoft",
        "rockstar",
        "taptap",
        "xbox",
        "launcher",
        "rescan",
        "minutes",
    ]),
    lib(
        "disablePlaytimeSync",
        "settings.field.disable_playtime_sync.label",
    )
    .inverted()
    .tooltip("settings.field.disable_playtime_sync.tip")
    .tag(Verbatim("Steam · GOG · Epic"))
    .keywords(&[
        "playtime", "sync", "steam", "gog", "epic", "disable", "don't",
    ]),
    general(
        "panel.removedGames",
        "settings.field.panel_removed_games.label",
        G_LIB,
        Panel(PanelKind::RemovedGames),
    )
    .tooltip("settings.field.panel_removed_games.help")
    .keywords(&[
        "removed", "restore", "excluded", "store", "games", "library",
    ]),
    // ---- General: Notifications & achievements ----
    general(
        "iroriNotificationEmoji",
        "settings.field.notification_emoji.label",
        G_NOTIF,
        Toggle,
    )
    .tooltip("settings.field.notification_emoji.help")
    .keywords(&["notification", "emoji", "desktop", "symbol", "icon"]),
    general(
        "iroriAchievementNotices",
        "settings.field.achievement_notices.label",
        G_NOTIF,
        Toggle,
    )
    .tooltip("settings.field.achievement_notices.tip")
    .keywords(&[
        "achievements",
        "trophies",
        "unlocked",
        "notification",
        "retroachievements",
    ]),
    general(
        "iroriAchievementToast.overGame",
        "settings.field.achievement_toast_over_game.label",
        G_NOTIF,
        Toggle,
    )
    .tooltip("settings.field.achievement_toast_over_game.help")
    .keywords(&[
        "achievements",
        "unlocked",
        "overlay",
        "in-game",
        "toast",
        "popup",
    ])
    .requires(NEEDS_ACHIEVEMENT_NOTICES),
    general(
        "iroriFileAchievements",
        "settings.field.file_achievements.label",
        G_NOTIF,
        Toggle,
    )
    .tooltip("settings.field.file_achievements.tip")
    .keywords(&[
        "achievements",
        "goldberg",
        "gbe",
        "emulator",
        "steam_api",
        "codex",
        "drm-free",
        "offline",
    ]),
    general(
        "panel.achievement-details",
        "settings.field.panel_achievement_details.label",
        G_NOTIF,
        Panel(PanelKind::AchievementDetails),
    )
    .tooltip("settings.field.achievement_toast_line.help")
    .keywords(&[
        "achievements",
        "unlocked",
        "notification",
        "toast",
        "lines",
        "game title",
        "description",
        "rarity",
        "progress",
        "points",
    ]),
    general("iroriNews", "settings.field.news.label", G_STORE, Toggle)
        .tooltip("settings.field.news.help")
        .keywords(&[
            "news",
            "patch notes",
            "updates",
            "releases",
            "rss",
            "announcements",
        ]),
    general("iroriDeals", "settings.field.deals.label", G_STORE, Toggle)
        .tooltip("settings.field.deals.help")
        .keywords(&["deals", "sale", "discount", "price", "offers"]),
    general(
        "iroriRecomps",
        "settings.field.recomps.label",
        G_STORE,
        Toggle,
    )
    .tooltip("settings.field.recomps.help")
    .keywords(&[
        "recomp",
        "recompilation",
        "decompilation",
        "pc port",
        "store",
    ]),
    general(
        "iroriRecompsCatalogUrl",
        "settings.field.recomps_catalog_url.label",
        G_STORE,
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.recomps_catalog_url.help")
    .placeholder(Verbatim("https://recomplauncher.com/pc-catalog.json"))
    .requires(&[when(
        "iroriRecomps",
        true,
        "settings.field.recomps_catalog_url.off",
    )])
    .keywords(&["recomp", "catalog", "url", "custom", "json"]),
    // ---- General: Discord ----
    general(
        "discordRPC",
        "settings.field.discord_rpc.label",
        G_DISCORD,
        Toggle,
    )
    .tooltip("settings.field.discord_rpc.tip")
    .keywords(&["discord", "presence", "rpc"]),
    general(
        "discordClientId",
        "settings.field.discord_client_id.label",
        G_DISCORD,
        Text(TextKind::Digits { max_len: 20 }),
    )
    .tooltip("settings.field.discord_client_id.tip")
    .placeholder(Key("settings.field.discord_client_id.placeholder"))
    .keywords(&[
        "discord",
        "presence",
        "rpc",
        "client id",
        "application",
        "developers",
    ])
    .requires(NEEDS_DISCORD),
    // ---- General: Sunshine / Apollo ----
    general(
        "iroriSunshine.enabled",
        "settings.field.sunshine_enabled.label",
        G_SUN,
        Toggle,
    )
    .tooltip("settings.field.sunshine_enabled.tip")
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "stream",
        "streaming",
        "remote play",
    ]),
    general(
        "panel.sunshine",
        "settings.field.panel_sunshine.label",
        G_SUN,
        Panel(PanelKind::Sunshine),
    )
    .tooltip("settings.field.panel_sunshine.tip")
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "stream",
        "password",
        "login",
        "certificate",
        "flatpak",
    ]),
    sun(
        "iroriSunshine.games",
        "settings.field.sunshine_games.label",
        Choice(SUNSHINE_GAMES),
    )
    .tooltip("settings.field.sunshine_games.tip")
    .keywords(&["sunshine", "apollo", "moonlight", "stream", "favourites"]),
    sun(
        "iroriSunshine.bigPicture",
        "settings.field.sunshine_big_picture.label",
        Toggle,
    )
    .tooltip("settings.field.sunshine_big_picture.tip")
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "big screen",
        "big picture",
        "couch",
    ]),
    sun(
        "iroriSunshine.address",
        "settings.field.sunshine_address.label",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.sunshine_address.tip")
    .placeholder(Key("settings.field.sunshine_address.placeholder"))
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "address",
        "another computer",
        "remote",
        "certificate",
        "fingerprint",
    ]),
    sun(
        "iroriSunshine.matchClient",
        "settings.field.sunshine_match_client.label",
        Toggle,
    )
    .tooltip("settings.field.sunshine_match_client.tip")
    .keywords(&[
        "sunshine",
        "apollo",
        "moonlight",
        "resolution",
        "refresh rate",
        "fps",
        "hdr",
        "gamescope",
    ]),
];
