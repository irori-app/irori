use super::options::{
    ART_CACHE_LIMIT, COVER_HOVER, DENSITY, FOCUS_COLUMNS, LIBRARY_BACKGROUND,
    LUDUSAVI_DIFFERENTIAL_LIMIT, LUDUSAVI_FULL_LIMIT, NEEDS_WALLPAPER_COLORS, PROTON_CPU_LEVEL,
    THEME_MODE, TRANSLUCENCY,
};
use super::types::{
    ActionKind, CustomKind,
    FieldKind::{Action, Choice, Custom, Panel, Text, Toggle},
    FieldSection::{Advanced, Appearance, Saves},
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, app,
};

pub(super) const APPEARANCE: &[FieldSpec] = &[
    // ---- Appearance ----
    app(
        "iroriUi.theme",
        "settings.field.ui_theme.label",
        Appearance,
        "settings.group.theme",
        Choice(THEME_MODE),
    )
    .tooltip("settings.field.ui_theme.tip")
    .keywords(&["dark", "light", "system", "mode"]),
    app(
        "iroriUi.themeName",
        "settings.field.ui_theme_name.label",
        Appearance,
        "settings.group.theme",
        Custom(CustomKind::ThemeName),
    )
    .tooltip("settings.field.ui_theme_name.tip")
    .keywords(&[
        "colors",
        "palette",
        "catppuccin",
        "gruvbox",
        "tokyo",
        "everforest",
        "solarized",
        "ayu",
        "omarchy",
        "cosmic",
        "kde",
    ]),
    app(
        "iroriUi.accentColor",
        "settings.field.ui_accent_color.label",
        Appearance,
        "settings.group.theme",
        Custom(CustomKind::AccentColor),
    )
    .tooltip("settings.field.ui_accent_color.tip")
    .keywords(&[
        "accent",
        "colour",
        "color",
        "highlight",
        "tint",
        "picker",
        "system",
        "desktop",
        "hue",
        "wheel",
        "custom",
    ]),
    app(
        "iroriUi.translucency",
        "settings.field.ui_translucency.label",
        Appearance,
        "settings.group.theme",
        Choice(TRANSLUCENCY),
    )
    .tooltip("settings.field.ui_translucency.tip")
    .keywords(&[
        "translucency",
        "transparency",
        "blur",
        "glass",
        "vibrancy",
        "mica",
        "acrylic",
    ]),
    app(
        "iroriUi.wallpaperColors",
        "settings.field.ui_wallpaper_colors.label",
        Appearance,
        "settings.group.theme",
        Toggle,
    )
    .tag(Verbatim("pywal · wallust · matugen"))
    .tooltip("settings.field.ui_wallpaper_colors.tip")
    .keywords(&[
        "pywal",
        "wal",
        "wallust",
        "matugen",
        "material you",
        "wallpaper",
        "colour",
        "color",
        "palette",
    ]),
    app(
        "iroriUi.wallpaperColorsFile",
        "settings.field.ui_wallpaper_colors_file.label",
        Appearance,
        "settings.group.theme",
        Text(TextKind::File),
    )
    .tooltip("settings.field.ui_wallpaper_colors_file.tip")
    .placeholder(Verbatim("~/.cache/wal/colors.json"))
    .keywords(&[
        "pywal",
        "wallust",
        "matugen",
        "colors.json",
        "template",
        "file",
    ])
    .requires(NEEDS_WALLPAPER_COLORS),
    app(
        "iroriUi.fontFamily",
        "settings.field.ui_font_family.label",
        Appearance,
        "settings.group.interface",
        Custom(CustomKind::FontFamily),
    )
    .tooltip("settings.field.ui_font_family.tip")
    .keywords(&["font", "typeface", "manrope", "text", "family"]),
    app(
        "iroriUi.fontSize",
        "settings.field.ui_font_size.label",
        Appearance,
        "settings.group.interface",
        Custom(CustomKind::FontSize),
    )
    .tooltip("settings.field.ui_font_size.tip")
    .keywords(&["zoom", "font", "scale", "text size"]),
    app(
        "iroriUi.density",
        "settings.field.ui_density.label",
        Appearance,
        "settings.group.interface",
        Choice(DENSITY),
    )
    .tooltip("settings.field.ui_density.tip")
    .keywords(&[
        "density", "compact", "spacious", "spacing", "padding", "dense",
    ]),
    app(
        "iroriUi.reduceMotion",
        "settings.field.ui_reduce_motion.label",
        Appearance,
        "settings.group.interface",
        Toggle,
    )
    .tooltip("settings.field.ui_reduce_motion.tip")
    .keywords(&[
        "animation",
        "animations",
        "disable animations",
        "transitions",
        "accessibility",
        "motion",
    ]),
    app(
        "iroriUi.libraryBackground",
        "settings.field.ui_library_background.label",
        Appearance,
        "settings.group.background",
        Choice(LIBRARY_BACKGROUND),
    )
    .tooltip("settings.field.ui_library_background.tip")
    .keywords(&[
        "background",
        "wallpaper",
        "backdrop",
        "art",
        "picture",
        "image",
    ]),
    app(
        "iroriUi.libraryBackgroundPicture",
        "settings.field.ui_library_background_picture.label",
        Appearance,
        "settings.group.background",
        Text(TextKind::File),
    )
    .tooltip("settings.field.ui_library_background_picture.tip")
    .keywords(&["background", "wallpaper", "picture", "image"]),
    app(
        "iroriUi.libraryBackgroundStrength",
        "settings.field.ui_library_background_strength.label",
        Appearance,
        "settings.group.background",
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.ui_library_background_strength.tip")
    .keywords(&["background", "strength", "opacity", "intensity"]),
    app(
        "iroriUi.libraryBackgroundDim",
        "settings.field.ui_library_background_dim.label",
        Appearance,
        "settings.group.background",
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.ui_library_background_dim.tip")
    .keywords(&["background", "dim", "darken", "fade"]),
    app(
        "panel.library-look-shortcut",
        "settings.appearance.look_shortcut_title",
        Appearance,
        "settings.group.library_look",
        Panel(PanelKind::LibraryLookShortcut),
    )
    .tooltip("settings.appearance.look_shortcut_help")
    .keywords(&[
        "look",
        "layout",
        "grid",
        "list",
        "focus",
        "cover",
        "covers",
        "tile",
        "size",
        "shape",
        "box art",
        "square",
        "banner",
        "corners",
        "rounded",
        "caption",
        "title",
        "badges",
        "store",
        "favourite",
        "favorite",
        "star",
        "protondb",
        "steam deck",
        "categories",
        "tags",
        "columns",
        "row size",
        "above the library",
        "continue playing",
        "recently played",
        "top section",
        "crop",
        "whole",
        "fit",
        "aspect",
        "one store",
    ]),
    app(
        "iroriUi.libraryQuickControls",
        "settings.field.ui_library_quick_controls.label",
        Appearance,
        "settings.group.library_look",
        Toggle,
    )
    .tooltip("settings.field.ui_library_quick_controls.tip")
    .keywords(&[
        "quick",
        "view tabs",
        "tabs",
        "sort",
        "filter",
        "installed",
        "favourites",
        "favorites",
        "group",
        "header",
        "toolbar",
    ]),
    app(
        "iroriUi.coverHover",
        "settings.field.ui_cover_hover.label",
        Appearance,
        "settings.group.library_look",
        Choice(COVER_HOVER),
    )
    .tooltip("settings.field.ui_cover_hover.tip")
    .keywords(&["cover", "hover", "lift", "pointer", "focus", "animation"]),
    app(
        "iroriUi.libraryFocusColumns",
        "settings.field.ui_focus_columns.label",
        Appearance,
        "settings.group.library_look",
        Choice(FOCUS_COLUMNS),
    )
    .tooltip("settings.field.ui_focus_columns.help")
    .keywords(&["focus", "column", "covers", "row", "width", "resize"]),
    app(
        "iroriUi.libraryAutoLayout",
        "settings.field.ui_auto_layout.label",
        Appearance,
        "settings.group.library_look",
        Toggle,
    )
    .tooltip("settings.field.ui_auto_layout.help")
    .keywords(&[
        "focus",
        "grid",
        "width",
        "window",
        "automatic",
        "resize",
        "layout",
    ]),
];

pub(super) const ADVANCED: &[FieldSpec] = &[
    // ---- Advanced -> Artwork & metadata ----
    app(
        "steamGridDbApiKey",
        "settings.field.steam_grid_db_api_key.label",
        Advanced,
        "settings.group.artwork_sources",
        Text(TextKind::Secret),
    )
    .tooltip("settings.field.steam_grid_db_api_key.tip")
    .placeholder(Key("settings.field.steam_grid_db_api_key.placeholder"))
    .keywords(&["steamgriddb", "artwork", "cover", "key"]),
    app(
        "iroriIgdb",
        "settings.field.igdb.label",
        Advanced,
        "settings.group.artwork_sources",
        Toggle,
    )
    .tooltip("settings.field.igdb.tip")
    .keywords(&[
        "igdb",
        "twitch",
        "metadata",
        "description",
        "genres",
        "artwork",
        "cover",
        "screenshots",
    ]),
    app(
        "panel.igdb",
        "settings.field.panel_igdb.label",
        Advanced,
        "settings.group.artwork_sources",
        Panel(PanelKind::Igdb),
    )
    .tooltip("settings.field.panel_igdb.tip")
    .keywords(&["igdb", "twitch", "client id", "client secret"]),
    app(
        "iroriSteamTitleMatch",
        "settings.field.steam_title_match.label",
        Advanced,
        "settings.group.artwork_sources",
        Toggle,
    )
    .tooltip("settings.field.steam_title_match.tip")
    .keywords(&[
        "steam", "app id", "link", "match", "tags", "protondb", "metadata",
    ]),
    app(
        "iroriSteamTagLimit",
        "settings.field.steam_tag_limit.label",
        Advanced,
        "settings.group.artwork_sources",
        Text(TextKind::Number { min: 5, max: 20 }),
    )
    .tooltip("settings.field.steam_tag_limit.tip")
    .keywords(&["steam", "tags", "limit", "metadata"]),
    app(
        "iroriVndb",
        "settings.field.vndb.label",
        Advanced,
        "settings.group.artwork_sources",
        Toggle,
    )
    .tooltip("settings.field.vndb.tip")
    .keywords(&[
        "vndb",
        "visual novel",
        "metadata",
        "description",
        "developer",
        "cover",
        "screenshots",
    ]),
    app(
        "iroriLaunchBox",
        "settings.field.launchbox.label",
        Advanced,
        "settings.group.artwork_sources",
        Toggle,
    )
    .tooltip("settings.field.launchbox.tip")
    .keywords(&[
        "launchbox",
        "box art",
        "cover",
        "rom",
        "emulation",
        "region",
        "download",
    ]),
    app(
        "panel.launchbox",
        "settings.field.panel_launchbox.label",
        Advanced,
        "settings.group.artwork_sources",
        Panel(PanelKind::LaunchBox),
    )
    .keywords(&["launchbox", "game list", "remove", "disk", "space"]),
    app(
        "iroriUi.programIconArt",
        "settings.field.ui_program_icon_art.label",
        Advanced,
        "settings.group.artwork_sources",
        Toggle,
    )
    .tooltip("settings.field.ui_program_icon_art.help")
    .keywords(&[
        "icon",
        "exe",
        "program",
        "cover",
        "art",
        "missing",
        "placeholder",
        "lutris",
    ]),
    app(
        "iroriArtCacheLimit",
        "settings.field.art_cache_limit.label",
        Advanced,
        "settings.group.artwork_cache",
        Choice(ART_CACHE_LIMIT),
    )
    .tooltip("settings.field.art_cache_limit.tip")
    .keywords(&[
        "art",
        "image",
        "cache",
        "clear",
        "stale metadata",
        "disk",
        "space",
        "size",
        "limit",
        "thumbnail",
    ]),
    // ---- Advanced -> Wine & system ----
    app(
        "githubApiToken",
        "settings.field.github_api_token.label",
        Advanced,
        "settings.group.github",
        Text(TextKind::Secret),
    )
    .tooltip("settings.field.github_api_token.tip")
    .placeholder(Key("settings.field.github_api_token.placeholder"))
    .keywords(&[
        "github",
        "token",
        "pat",
        "api",
        "rate limit",
        "releases",
        "proton",
        "wine",
        "emulators",
        "updates",
    ]),
    app(
        "iroriCompatToolsPath",
        "settings.field.compat_tools_path.label",
        Advanced,
        "settings.group.paths_system",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.compat_tools_path.tip")
    .placeholder(Key("settings.field.compat_tools_path.placeholder"))
    .keywords(&["proton", "wine", "download", "folder", "path", "ge-proton"]),
    app(
        "defaultWinePrefixDir",
        "settings.field.default_wine_prefix_dir.label",
        Advanced,
        "settings.group.paths_system",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.default_wine_prefix_dir.tip")
    .keywords(&["prefix", "path", "wineprefix"]),
    app(
        "iroriCrossoverBottlesPath",
        "settings.field.crossover_bottles_path.label",
        Advanced,
        "settings.group.paths_system",
        Text(TextKind::Directory),
    )
    .tag(Verbatim("CrossOver"))
    .tooltip("settings.field.crossover_bottles_path.tip")
    .placeholder(Verbatim("~/Library/Application Support/CrossOver/Bottles"))
    .keywords(&["crossover", "bottle", "bottles", "path", "mac"]),
    app(
        "defaultSteamPath",
        "settings.field.default_steam_path.label",
        Advanced,
        "settings.group.paths_system",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.default_steam_path.tip")
    .keywords(&["steam", "proton", "path"]),
    app(
        "iroriProtonCpuLevel",
        "settings.field.proton_cpu_level.label",
        Advanced,
        "settings.group.paths_system",
        Choice(PROTON_CPU_LEVEL),
    )
    .tooltip("settings.field.proton_cpu_level.tip")
    .keywords(&[
        "proton",
        "cachyos",
        "wineland",
        "v3",
        "avx2",
        "x86-64",
        "cpu",
        "processor",
    ]),
    app(
        "showValveProton",
        "settings.field.show_valve_proton.label",
        Advanced,
        "settings.group.paths_system",
        Toggle,
    )
    .tooltip("settings.field.show_valve_proton.tip")
    .keywords(&["proton", "valve", "steam"]),
    app(
        "action.open-windows-files",
        "settings.field.action_open_windows_files.label",
        Advanced,
        "settings.group.paths_system",
        Action(ActionKind::OpenWindowsFiles),
    )
    .tooltip("settings.field.action_open_windows_files.tip")
    .keywords(&[
        "exe",
        "msi",
        "bat",
        "reg",
        "double click",
        "open with",
        "file",
        "wine",
        "default",
    ]),
    app(
        "allowInstallationBrokenAnticheat",
        "settings.field.allow_installation_broken_anticheat.label",
        Advanced,
        "settings.group.paths_system",
        Toggle,
    )
    .tag(Verbatim("Linux"))
    .tooltip("settings.field.allow_installation_broken_anticheat.tip")
    .keywords(&["anticheat", "eac", "battleye", "denied"]),
    app(
        "disableLogs",
        "settings.logs.write_diagnostic",
        Advanced,
        "settings.group.diagnostics",
        Toggle,
    )
    .inverted()
    .tooltip("settings.logs.write_diagnostic_tip")
    .keywords(&[
        "logs",
        "diagnostic",
        "disablelogs",
        "write diagnostic logs",
        "logging",
    ]),
    app(
        "iroriShowLogOnLaunch",
        "settings.field.show_log_on_launch.label",
        Advanced,
        "settings.group.diagnostics",
        Toggle,
    )
    .tooltip("settings.field.show_log_on_launch.tip")
    .keywords(&[
        "log",
        "diagnostics",
        "launch",
        "show",
        "game starts",
        "output",
    ]),
    app(
        "action.reset-settings",
        "settings.field.action_reset_settings.label",
        Advanced,
        "settings.group.danger_zone",
        Action(ActionKind::ResetSettings),
    )
    .tooltip("settings.field.action_reset_settings.tip")
    .keywords(&["reset", "defaults", "factory", "redefinir", "danger"]),
];

pub(super) const SAVES: &[FieldSpec] = &[
    // ---- Saves ----
    app(
        "iroriSaveSnapshots",
        "settings.field.save_snapshots.label",
        Saves,
        "settings.group.save_sync",
        Text(TextKind::Number { min: 0, max: 50 }),
    )
    .tooltip("settings.field.save_snapshots.help")
    .keywords(&[
        "save", "snapshot", "cloud", "sync", "restore", "undo", "keep",
    ]),
    app(
        "panel.ludusavi",
        "settings.field.panel_ludusavi.label",
        Saves,
        "settings.group.ludusavi",
        Panel(PanelKind::Ludusavi),
    )
    .tooltip("settings.field.panel_ludusavi.tip")
    .keywords(&["ludusavi", "backup", "save", "install"]),
    app(
        "iroriLudusaviPath",
        "settings.field.ludusavi_path.label",
        Saves,
        "settings.group.ludusavi",
        Text(TextKind::File),
    )
    .tooltip("settings.field.ludusavi_path.tip")
    .placeholder(Key("settings.field.ludusavi_path.placeholder"))
    .keywords(&["ludusavi", "program", "path", "flatpak"]),
    app(
        "iroriLudusaviBackupPath",
        "settings.field.ludusavi_backup_path.label",
        Saves,
        "settings.group.ludusavi",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.ludusavi_backup_path.tip")
    .placeholder(Key("settings.field.ludusavi_backup_path.placeholder"))
    .keywords(&["ludusavi", "backup", "folder", "path"]),
    app(
        "iroriLudusaviFullLimit",
        "settings.field.ludusavi_full_limit.label",
        Saves,
        "settings.group.ludusavi",
        Choice(LUDUSAVI_FULL_LIMIT),
    )
    .tooltip("settings.field.ludusavi_full_limit.tip")
    .keywords(&["ludusavi", "backup", "retention", "keep", "full", "limit"]),
    app(
        "iroriLudusaviDifferentialLimit",
        "settings.field.ludusavi_differential_limit.label",
        Saves,
        "settings.group.ludusavi",
        Choice(LUDUSAVI_DIFFERENTIAL_LIMIT),
    )
    .tooltip("settings.field.ludusavi_differential_limit.tip")
    .keywords(&[
        "ludusavi",
        "backup",
        "retention",
        "keep",
        "differential",
        "limit",
    ]),
];
