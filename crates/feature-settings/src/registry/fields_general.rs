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
    PanelKind, TextKind, app,
};

pub(super) const BASICS_AND_WINDOW: &[FieldSpec] = &[
    // ---- General: Basics ----
    app(
        "uiLanguage",
        "settings.field.ui_language.label",
        General,
        "settings.group.language",
        Choice(&LANGUAGES),
    )
    .help("settings.field.ui_language.help")
    .tooltip("settings.field.ui_language.tip")
    .keywords(&["language", "locale", "translation", "interface"]),
    app(
        "panel.libraryFolders",
        "settings.field.panel_library_folders.label",
        General,
        "settings.group.folders",
        Panel(PanelKind::LibraryFolders),
    )
    .help("settings.field.panel_library_folders.help")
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
    .help("settings.field.install_per_store.help")
    .tooltip("settings.field.install_per_store.tip")
    .keywords(&["path", "directory", "folder", "store", "install"]),
    app(
        "addDesktopShortcuts",
        "settings.field.add_desktop_shortcuts.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .help("settings.field.add_desktop_shortcuts.help")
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
    .help("settings.field.shortcut_icon_from_exe.help")
    .keywords(&["shortcut", "icon", "exe", "program"]),
    app(
        "addSteamShortcuts",
        "settings.field.add_steam_shortcuts.label",
        General,
        "settings.group.new_installs",
        Toggle,
    )
    .help("settings.field.add_steam_shortcuts.help")
    .tooltip("settings.field.add_steam_shortcuts.tip")
    .keywords(&["steam", "shortcut", "deck"]),
    // ---- General: Window ----
    app(
        "iroriStartWithSystem",
        "settings.field.start_with_system.label",
        General,
        "settings.group.startup",
        Toggle,
    )
    .help("settings.field.start_with_system.help")
    .tooltip("settings.field.start_with_system.tip")
    .keywords(&["autostart", "login", "startup", "boot", "log in"]),
    app(
        "iroriStartWithSystemMinimized",
        "settings.field.start_with_system_minimized.label",
        General,
        "settings.group.startup",
        Toggle,
    )
    .help("settings.field.start_with_system_minimized.help")
    .tooltip("settings.field.start_with_system_minimized.tip")
    .keywords(&["autostart", "tray", "minimized", "startup"])
    .requires(NEEDS_START_WITH_SYSTEM),
    app(
        "startInTray",
        "settings.field.start_in_tray.label",
        General,
        "settings.group.startup",
        Toggle,
    )
    .help("settings.field.start_in_tray.help")
    .tooltip("settings.field.start_in_tray.tip")
    .keywords(&["tray", "minimized", "startup"])
    .requires(NEEDS_EXIT_TO_TRAY),
    app(
        "iroriUi.startMaximized",
        "settings.field.ui_start_maximized.label",
        General,
        "settings.group.startup",
        Toggle,
    )
    .help("settings.field.ui_start_maximized.help")
    .tooltip("settings.field.ui_start_maximized.tip")
    .keywords(&["maximize", "maximized", "window", "startup", "full size"]),
    app(
        "noTrayIcon",
        "settings.field.no_tray_icon.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .inverted()
    .help("settings.field.no_tray_icon.help")
    .tooltip("settings.field.no_tray_icon.tip")
    .tag(Key("settings.tag.restart_required"))
    .keywords(&[
        "tray",
        "systray",
        "icon",
        "hide",
        "show",
        "restart required",
    ]),
    app(
        "exitToTray",
        "settings.field.exit_to_tray.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .help("settings.field.exit_to_tray.help")
    .tooltip("settings.field.exit_to_tray.tip")
    .keywords(&["tray", "exit", "close", "background"])
    .requires(NEEDS_TRAY),
    app(
        "minimizeOnLaunch",
        "settings.field.minimize_on_launch.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .help("settings.field.minimize_on_launch.help")
    .tooltip("settings.field.minimize_on_launch.tip")
    .keywords(&["minimize", "hide", "launch"])
    .requires(NEEDS_TRAY),
    app(
        "darkTrayIcon",
        "settings.field.dark_tray_icon.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .tooltip("settings.field.dark_tray_icon.tip")
    .keywords(&["tray", "icon", "dark"])
    .requires(NEEDS_TRAY),
    app(
        "iroriGenericTrayIcon",
        "settings.field.generic_tray_icon.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .help("settings.field.generic_tray_icon.help")
    .tooltip("settings.field.generic_tray_icon.tip")
    .keywords(&[
        "tray", "systray", "icon", "generic", "theme", "os", "system", "gamepad", "symbolic", "old",
    ])
    .requires(NEEDS_TRAY),
    app(
        "hideWindowOnProtocolLaunch",
        "settings.field.hide_window_on_protocol_launch.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .help("settings.field.hide_window_on_protocol_launch.help")
    .tooltip("settings.field.hide_window_on_protocol_launch.tip")
    .keywords(&["protocol", "url", "heroic://", "link", "shortcut"]),
    app(
        "iroriUi.middleClickScroll",
        "settings.field.ui_middle_click_scroll.label",
        General,
        "settings.group.tray_and_window",
        Toggle,
    )
    .help("settings.field.ui_middle_click_scroll.help")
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
    .help("settings.field.quick_launch_shortcut.help")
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
    .help("settings.field.auto_update_games.help")
    .tooltip("settings.field.auto_update_games.tip")
    .keywords(&["update", "automatic"]),
    app(
        "iroriAutoUpdateComponents",
        "settings.field.auto_update_components.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .help("settings.field.auto_update_components.help")
    .tooltip("settings.field.auto_update_components.tip")
    .keywords(&["update", "automatic", "wine", "proton", "dxvk", "emulator"]),
    app(
        "iroriAutoUpdateFrom",
        "settings.field.auto_update_from.label",
        General,
        "settings.group.updates",
        Choice(UPDATE_HOURS),
    )
    .help("settings.field.auto_update_window.help")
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
    .help("settings.field.auto_update_unmetered.help")
    .tooltip("settings.field.auto_update_unmetered.tip")
    .keywords(&["update", "metered", "data limit", "mobile", "hotspot"]),
    app(
        "iroriCheckForAppUpdates",
        "settings.field.check_for_app_updates.label",
        General,
        "settings.group.updates",
        Toggle,
    )
    .help("settings.field.check_for_app_updates.help")
    .tooltip("settings.field.check_for_app_updates.tip")
    .keywords(&["irori", "version", "update", "release", "new"]),
    app(
        "checkUpdatesInterval",
        "settings.field.check_updates_interval.label",
        General,
        "settings.group.updates",
        Text(TextKind::Number { min: 5, max: 1440 }),
    )
    .help("settings.field.check_updates_interval.help")
    .tooltip("settings.field.check_updates_interval.tip")
    .keywords(&["minutes", "update", "frequency"]),
    app(
        "iroriLaunchersRescan",
        "settings.field.launchers_rescan.label",
        General,
        "settings.group.updates",
        Text(TextKind::Number { min: 0, max: 1440 }),
    )
    .help("settings.field.launchers_rescan.help")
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
        "iroriNetworkMode",
        "settings.field.network_mode.label",
        General,
        "settings.group.network",
        Custom(CustomKind::NetworkMode),
    )
    .help("settings.field.network_mode.help")
    .keywords(&[
        "offline",
        "online",
        "network",
        "internet",
        "connection",
        "airplane",
    ]),
    app(
        "iroriNetworkTimeout",
        "settings.field.network_timeout.label",
        General,
        "settings.group.network",
        Text(TextKind::Number { min: 0, max: 600 }),
    )
    .help("settings.field.network_timeout.help")
    .keywords(&["timeout", "slow", "network", "connection", "seconds"]),
    // ---- General: Integrations ----
    app(
        "iroriUi.groupCopies",
        "settings.field.ui_group_copies.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .help("settings.field.ui_group_copies.help")
    .tooltip("settings.field.ui_group_copies.tip")
    .keywords(&["copies", "duplicate", "stores", "merge", "combine", "group"]),
    app(
        "iroriUi.showAgeRatings",
        "settings.field.ui_show_age_ratings.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .help("settings.field.ui_show_age_ratings.help")
    .keywords(&["age", "rating", "pegi", "esrb", "usk", "cero", "board"]),
    app(
        "iroriUi.ageRatingBoard",
        "settings.field.ui_age_rating_board.label",
        General,
        "settings.group.library",
        Choice(AGE_RATING_BOARDS),
    )
    .help("settings.field.ui_age_rating_board.help")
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
    .help("settings.field.ui_trailer_autoplay.help")
    .keywords(&["trailer", "video", "movie", "autoplay", "ffmpeg"]),
    app(
        "iroriUi.libraryOpenDetailsOnSelect",
        "settings.field.ui_open_details_on_select.label",
        General,
        "settings.group.library",
        Toggle,
    )
    .help("settings.field.ui_open_details_on_select.help")
    .keywords(&["click", "drawer", "details", "select", "grid", "panel"]),
    app(
        "iroriAchievementNotices",
        "settings.field.achievement_notices.label",
        General,
        "settings.group.achievements",
        Toggle,
    )
    .help("settings.field.achievement_notices.help")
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
        "settings.group.achievements",
        Toggle,
    )
    .help("settings.field.achievement_toast_over_game.help")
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
        "panel.achievement-details",
        "settings.field.panel_achievement_details.label",
        General,
        "settings.group.achievements",
        Panel(PanelKind::AchievementDetails),
    )
    .help("settings.field.achievement_toast_line.help")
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
        "iroriFileAchievements",
        "settings.field.file_achievements.label",
        General,
        "settings.group.achievements",
        Toggle,
    )
    .help("settings.field.file_achievements.help")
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
        "iroriDeals",
        "settings.field.deals.label",
        General,
        "settings.group.storefront",
        Toggle,
    )
    .help("settings.field.deals.help")
    .keywords(&["deals", "sale", "discount", "price", "offers"]),
    app(
        "maxRecentGames",
        "settings.field.max_recent_games.label",
        General,
        "settings.group.storefront",
        Text(TextKind::Number { min: 1, max: 20 }),
    )
    .tooltip("settings.field.max_recent_games.tip")
    .keywords(&["recent", "tray"]),
    app(
        "discordRPC",
        "settings.field.discord_rpc.label",
        General,
        "settings.group.external_apps",
        Toggle,
    )
    .help("settings.field.discord_rpc.help")
    .tooltip("settings.field.discord_rpc.tip")
    .keywords(&["discord", "presence", "rpc"]),
    app(
        "discordClientId",
        "settings.field.discord_client_id.label",
        General,
        "settings.group.external_apps",
        Text(TextKind::Digits { max_len: 20 }),
    )
    .help("settings.field.discord_client_id.help")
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
    app(
        "iroriSunshine.enabled",
        "settings.field.sunshine_enabled.label",
        General,
        "settings.group.external_apps",
        Toggle,
    )
    .help("settings.field.sunshine_enabled.help")
    .tooltip("settings.field.sunshine_enabled.tip")
    .keywords(&[
        "sunshine",
        "moonlight",
        "stream",
        "streaming",
        "remote play",
    ]),
    app(
        "iroriSunshine.games",
        "settings.field.sunshine_games.label",
        General,
        "settings.group.external_apps",
        Choice(SUNSHINE_GAMES),
    )
    .tooltip("settings.field.sunshine_games.tip")
    .keywords(&["sunshine", "moonlight", "stream", "favourites"])
    .requires(NEEDS_SUNSHINE),
    app(
        "iroriSunshine.bigPicture",
        "settings.field.sunshine_big_picture.label",
        General,
        "settings.group.external_apps",
        Toggle,
    )
    .help("settings.field.sunshine_big_picture.help")
    .tooltip("settings.field.sunshine_big_picture.tip")
    .keywords(&["sunshine", "moonlight", "big picture", "couch"])
    .requires(NEEDS_SUNSHINE),
    app(
        "iroriSunshine.address",
        "settings.field.sunshine_address.label",
        General,
        "settings.group.external_apps",
        Text(TextKind::Plain),
    )
    .help("settings.field.sunshine_address.help")
    .tooltip("settings.field.sunshine_address.tip")
    .placeholder(Key("settings.field.sunshine_address.placeholder"))
    .keywords(&[
        "sunshine",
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
        "settings.group.external_apps",
        Toggle,
    )
    .help("settings.field.sunshine_match_client.help")
    .tooltip("settings.field.sunshine_match_client.tip")
    .keywords(&[
        "sunshine",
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
        "settings.group.external_apps",
        Panel(PanelKind::Sunshine),
    )
    .tooltip("settings.field.panel_sunshine.tip")
    .keywords(&[
        "sunshine",
        "moonlight",
        "stream",
        "password",
        "login",
        "certificate",
    ]),
    app(
        "cometSupport",
        "settings.field.comet_support.label",
        General,
        "settings.group.store_services",
        Toggle,
    )
    .tag(Verbatim("GOG"))
    .help("settings.field.comet_support.help")
    .tooltip("settings.field.comet_support.tip")
    .keywords(&["comet", "galaxy", "achievements", "gog"]),
    app(
        "disablePlaytimeSync",
        "settings.field.disable_playtime_sync.label",
        General,
        "settings.group.store_services",
        Toggle,
    )
    .inverted()
    .help("settings.field.disable_playtime_sync.help")
    .tooltip("settings.field.disable_playtime_sync.tip")
    .tag(Verbatim("GOG · Epic"))
    .keywords(&["playtime", "sync", "gog", "epic", "disable", "don't"]),
    app(
        "disableGOGPresence",
        "settings.field.disable_gog_presence.label",
        General,
        "settings.group.store_services",
        Toggle,
    )
    .inverted()
    .help("settings.field.disable_gog_presence.help")
    .tooltip("settings.field.disable_gog_presence.tip")
    .tag(Verbatim("GOG"))
    .keywords(&[
        "presence", "gog", "galaxy", "online", "disable", "hide", "don't",
    ]),
];
