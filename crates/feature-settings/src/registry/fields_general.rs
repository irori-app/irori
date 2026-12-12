use super::options::{
    AGE_RATING_BOARDS, LANGUAGES, NEEDS_ACHIEVEMENT_NOTICES, NEEDS_AGE_RATINGS, NEEDS_DISCORD,
    NEEDS_EXIT_TO_TRAY, NEEDS_START_WITH_SYSTEM, NEEDS_SUNSHINE, NEEDS_TRAY, SUNSHINE_GAMES,
    UPDATE_HOURS,
};
use super::types::{
    CustomKind,
    FieldKind::{Choice, Custom, Panel, Text, Toggle},
    FieldSection::General,
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, app, when,
};

pub(super) const BASICS_AND_WINDOW: &[FieldSpec] = &[
    // ---- General: App & startup ----
    app(
        "uiLanguage",
        "settings.field.ui_language.label",
        General,
        "settings.group.tray_and_window",
        Choice(&LANGUAGES),
    )
    .tooltip("settings.field.ui_language.tip")
    .keywords(&["language", "locale", "translation", "interface"]),
    app(
        "panel.libraryFolders",
        "settings.field.panel_library_folders.label",
        General,
        "settings.group.folders",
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
    app(
        "iroriInstallPerStore",
        "settings.field.install_per_store.label",
        General,
        "settings.group.folders",
        Toggle,
    )
    .tooltip("settings.field.install_per_store.tip")
    .keywords(&["path", "directory", "folder", "store", "install"]),
    app(
        "addDesktopShortcuts",
        "settings.field.add_desktop_shortcuts.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .tooltip("settings.field.add_desktop_shortcuts.tip")
    .keywords(&["shortcut", "desktop"]),
    app(
        "addStartMenuShortcuts",
        "settings.field.add_start_menu_shortcuts.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .tooltip("settings.field.add_start_menu_shortcuts.tip")
    .keywords(&["shortcut", "start menu", "applications"]),
    app(
        "iroriShortcutIconFromExe",
        "settings.field.shortcut_icon_from_exe.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .tooltip("settings.field.shortcut_icon_from_exe.help")
    .keywords(&["shortcut", "icon", "exe", "program"]),
    app(
        "addSteamShortcuts",
        "settings.field.add_steam_shortcuts.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .tooltip("settings.field.add_steam_shortcuts.tip")
    .keywords(&["steam", "shortcut", "deck"]),
    // ---- General: Startup & tray ----
    app(
        "noTrayIcon",
        "settings.field.tray_icon.label",
        General,
        "settings.group.tray_and_window",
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
    app(
        "exitToTray",
        "settings.field.exit_to_tray.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.exit_to_tray.tip")
    .keywords(&["tray", "exit", "close", "background"])
    .requires(NEEDS_TRAY),
    app(
        "startInTray",
        "settings.field.start_in_tray.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.start_in_tray.tip")
    .keywords(&["tray", "minimized", "startup"])
    .requires(NEEDS_EXIT_TO_TRAY),
    app(
        "minimizeOnLaunch",
        "settings.field.minimize_on_launch.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.minimize_on_launch.tip")
    .keywords(&["minimize", "hide", "launch"])
    .requires(NEEDS_TRAY),
    app(
        "iroriStartWithSystem",
        "settings.field.start_with_system.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.start_with_system.tip")
    .keywords(&["autostart", "login", "startup", "boot", "log in"]),
    app(
        "iroriStartWithSystemMinimized",
        "settings.field.start_with_system_minimized.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.start_with_system_minimized.tip")
    .keywords(&["autostart", "tray", "minimized", "startup"])
    .requires(NEEDS_START_WITH_SYSTEM),
    app(
        "iroriUi.startMaximized",
        "settings.field.ui_start_maximized.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.ui_start_maximized.tip")
    .keywords(&["maximize", "maximized", "window", "startup", "full size"]),
    app(
        "hideWindowOnProtocolLaunch",
        "settings.field.hide_window_on_protocol_launch.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.hide_window_on_protocol_launch.tip")
    .keywords(&["protocol", "url", "heroic://", "link", "shortcut"]),
    app(
        "iroriUi.middleClickScroll",
        "settings.field.ui_middle_click_scroll.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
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
    app(
        "iroriUi.quickLaunchShortcut",
        "settings.field.quick_launch_shortcut.label",
        General,
        "settings.group.quick_launch",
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
    app(
        "panel.quick_launch",
        "settings.field.panel_quick_launch.label",
        General,
        "settings.group.quick_launch",
        Panel(PanelKind::QuickLaunch),
    )
    .keywords(&["quick launch", "launcher", "shortcut", "hotkey", "command"]),
];

pub(super) const UPDATES_AND_INTEGRATIONS: &[FieldSpec] = &[
    // ---- General: Updates & Network ----
    app(
        "checkForUpdatesOnStartup",
        "settings.field.check_for_updates_on_startup.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .tooltip("settings.field.check_for_updates_on_startup.tip")
    .keywords(&["update", "startup"]),
    app(
        "autoUpdateGames",
        "settings.field.auto_update_games.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .tooltip("settings.field.auto_update_games.tip")
    .keywords(&["update", "automatic"]),
    app(
        "iroriAutoUpdateComponents",
        "settings.field.auto_update_components.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .tooltip("settings.field.auto_update_components.tip")
    .keywords(&["update", "automatic", "wine", "proton", "dxvk", "emulator"]),
    app(
        "iroriAutoUpdateFrom",
        "settings.field.auto_update_from.label",
        General,
        "settings.group.updates",
        Choice(UPDATE_HOURS),
    )
    .tooltip("settings.field.auto_update_from.tip")
    .keywords(&["update", "schedule", "night", "window", "time"]),
    app(
        "iroriAutoUpdateUntil",
        "settings.field.auto_update_until.label",
        General,
        "settings.group.updates",
        Choice(UPDATE_HOURS),
    )
    .tooltip("settings.field.auto_update_until.tip")
    .keywords(&["update", "schedule", "night", "window", "time"]),
    app(
        "iroriAutoUpdateUnmetered",
        "settings.field.auto_update_unmetered.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .tooltip("settings.field.auto_update_unmetered.tip")
    .keywords(&["update", "metered", "data limit", "mobile", "hotspot"]),
    app(
        "iroriNetworkMode",
        "settings.field.network_mode.label",
        General,
        "settings.group.network",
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
    app(
        "downloadNoHttps",
        "settings.field.download_no_https.label",
        General,
        "settings.group.network",
        Toggle,
    )
    .tag(Verbatim("Epic"))
    .tooltip("settings.field.download_no_https.tip")
    .keywords(&["https", "lancache", "cdn", "cache"]),
    // ---- General: Library ----
    app(
        "iroriUi.viewerMode",
        "settings.field.ui_viewer_mode.label",
        General,
        "settings.group.library",
        Toggle,
    )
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
    app(
        "iroriUi.groupCopies",
        "settings.field.ui_group_copies.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .tooltip("settings.field.ui_group_copies.tip")
    .keywords(&["copies", "duplicate", "stores", "merge", "combine", "group"]),
    app(
        "iroriUi.showAgeRatings",
        "settings.field.ui_show_age_ratings.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .tooltip("settings.field.ui_show_age_ratings.help")
    .keywords(&["age", "rating", "pegi", "esrb", "usk", "cero", "board"]),
    app(
        "iroriUi.ageRatingBoard",
        "settings.field.ui_age_rating_board.label",
        General,
        "settings.group.library",
        Choice(AGE_RATING_BOARDS),
    )
    .tooltip("settings.field.ui_age_rating_board.help")
    .keywords(&[
        "age", "rating", "pegi", "esrb", "usk", "cero", "board", "region",
    ])
    .requires(NEEDS_AGE_RATINGS),
    app(
        "iroriUi.trailerAutoplay",
        "settings.field.ui_trailer_autoplay.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .tooltip("settings.field.ui_trailer_autoplay.help")
    .keywords(&["trailer", "video", "movie", "autoplay", "ffmpeg"]),
    app(
        "iroriUi.libraryOpenDetailsOnSelect",
        "settings.field.ui_open_details_on_select.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .tooltip("settings.field.ui_open_details_on_select.help")
    .keywords(&["click", "drawer", "details", "select", "grid", "panel"]),
    app(
        "iroriUi.sidebarRecentGames",
        "settings.field.ui_sidebar_recent_games.label",
        General,
        "settings.group.library",
        Toggle,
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
    app(
        "maxRecentGames",
        "settings.field.max_recent_games.label",
        General,
        "settings.group.library",
        Text(TextKind::Number { min: 1, max: 20 }),
    )
    .tooltip("settings.field.max_recent_games.tip")
    .keywords(&["recent", "tray", "history", "recently played"]),
    app(
        "iroriLaunchersRescan",
        "settings.field.launchers_rescan.label",
        General,
        "settings.group.library",
        Text(TextKind::Number { min: 0, max: 1440 }),
    )
    .tooltip("settings.field.launchers_rescan.tip")
    .keywords(&[
        "battle.net",
        "ea",
        "ubisoft",
        "rockstar",
        "xbox",
        "launcher",
        "rescan",
        "minutes",
    ]),
    app(
        "disablePlaytimeSync",
        "settings.field.disable_playtime_sync.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .inverted()
    .tooltip("settings.field.disable_playtime_sync.tip")
    .tag(Verbatim("Steam · GOG · Epic"))
    .keywords(&[
        "playtime", "sync", "steam", "gog", "epic", "disable", "don't",
    ]),
    // ---- General: Notifications & achievements ----
    app(
        "iroriNotificationEmoji",
        "settings.field.notification_emoji.label",
        General,
        "settings.group.notifications",
        Toggle,
    )
    .tooltip("settings.field.notification_emoji.help")
    .keywords(&["notification", "emoji", "desktop", "symbol", "icon"]),
    app(
        "iroriAchievementNotices",
        "settings.field.achievement_notices.label",
        General,
        "settings.group.notifications",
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
    app(
        "iroriAchievementToast.overGame",
        "settings.field.achievement_toast_over_game.label",
        General,
        "settings.group.notifications",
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
    app(
        "iroriFileAchievements",
        "settings.field.file_achievements.label",
        General,
        "settings.group.notifications",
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
    app(
        "panel.achievement-details",
        "settings.field.panel_achievement_details.label",
        General,
        "settings.group.notifications",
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
    app(
        "iroriNews",
        "settings.field.news.label",
        General,
        "settings.group.storefront",
        Toggle,
    )
    .tooltip("settings.field.news.help")
    .keywords(&[
        "news",
        "patch notes",
        "updates",
        "releases",
        "rss",
        "announcements",
    ]),
    app(
        "iroriDeals",
        "settings.field.deals.label",
        General,
        "settings.group.storefront",
        Toggle,
    )
    .tooltip("settings.field.deals.help")
    .keywords(&["deals", "sale", "discount", "price", "offers"]),
    app(
        "iroriRecomps",
        "settings.field.recomps.label",
        General,
        "settings.group.storefront",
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
    app(
        "iroriRecompsCatalogUrl",
        "settings.field.recomps_catalog_url.label",
        General,
        "settings.group.storefront",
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
    app(
        "discordRPC",
        "settings.field.discord_rpc.label",
        General,
        "settings.group.discord",
        Toggle,
    )
    .tooltip("settings.field.discord_rpc.tip")
    .keywords(&["discord", "presence", "rpc"]),
    app(
        "discordClientId",
        "settings.field.discord_client_id.label",
        General,
        "settings.group.discord",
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
    app(
        "iroriSunshine.enabled",
        "settings.field.sunshine_enabled.label",
        General,
        "settings.group.sunshine",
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
    app(
        "iroriSunshine.games",
        "settings.field.sunshine_games.label",
        General,
        "settings.group.sunshine",
        Choice(SUNSHINE_GAMES),
    )
    .tooltip("settings.field.sunshine_games.tip")
    .keywords(&["sunshine", "apollo", "moonlight", "stream", "favourites"])
    .requires(NEEDS_SUNSHINE),
    app(
        "iroriSunshine.bigPicture",
        "settings.field.sunshine_big_picture.label",
        General,
        "settings.group.sunshine",
        Toggle,
    )
    .tooltip("settings.field.sunshine_big_picture.tip")
    .keywords(&["sunshine", "apollo", "moonlight", "big picture", "couch"])
    .requires(NEEDS_SUNSHINE),
    app(
        "iroriSunshine.address",
        "settings.field.sunshine_address.label",
        General,
        "settings.group.sunshine",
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
    ])
    .requires(NEEDS_SUNSHINE),
    app(
        "iroriSunshine.matchClient",
        "settings.field.sunshine_match_client.label",
        General,
        "settings.group.sunshine",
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
    ])
    .requires(NEEDS_SUNSHINE),
    app(
        "panel.sunshine",
        "settings.field.panel_sunshine.label",
        General,
        "settings.group.sunshine",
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
    ]),
];
