use super::options::{
    ABOUT_SECTION_SIZE, ART_CACHE_LIMIT, COVER_HOVER, DENSITY, FOCUS_COLUMNS, LIBRARY_BACKGROUND,
    LIBRARY_BACKGROUND_BLUR, LUDUSAVI_DIFFERENTIAL_LIMIT, LUDUSAVI_FULL_LIMIT,
    NEEDS_WALLPAPER_COLORS, PROTON_CPU_LEVEL, THEME_MODE, TRANSLUCENCY,
};
use super::types::{
    ActionKind, CustomKind,
    FieldKind::{self, Action, Choice, Custom, Panel, Text, Toggle},
    FieldSection::{Advanced, Appearance, Saves},
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, app,
};

const G_THEME: &str = "settings.group.theme";
const G_UI: &str = "settings.group.interface";
const G_BG: &str = "settings.group.background";
const G_LOOK: &str = "settings.group.library_look";
const G_GAME_PAGE: &str = "settings.group.game_page";
const G_ART: &str = "settings.group.artwork_sources";
const G_PATHS: &str = "settings.group.paths_system";
const G_DIAG: &str = "settings.group.diagnostics";
const G_LUDU: &str = "settings.group.ludusavi";

const fn ui(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, Appearance, g, k)
}

const fn adv(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, Advanced, g, k)
}

const fn save(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    app(p, l, Saves, g, k)
}

pub(super) const APPEARANCE: &[FieldSpec] = &[
    // ---- Appearance ----
    ui(
        "iroriUi.theme",
        "settings.field.ui_theme.label",
        G_THEME,
        Choice(THEME_MODE),
    )
    .tooltip("settings.field.ui_theme.tip")
    .keywords(&["dark", "light", "system", "mode"]),
    ui(
        "iroriUi.themeName",
        "settings.field.ui_theme_name.label",
        G_THEME,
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
    ui(
        "iroriUi.accentColor",
        "settings.field.ui_accent_color.label",
        G_THEME,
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
    ui(
        "iroriUi.translucency",
        "settings.field.ui_translucency.label",
        G_THEME,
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
    ui(
        "iroriUi.wallpaperColors",
        "settings.field.ui_wallpaper_colors.label",
        G_THEME,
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
    ui(
        "iroriUi.wallpaperColorsFile",
        "settings.field.ui_wallpaper_colors_file.label",
        G_THEME,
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
    ui(
        "iroriUi.fontFamily",
        "settings.field.ui_font_family.label",
        G_UI,
        Custom(CustomKind::FontFamily),
    )
    .tooltip("settings.field.ui_font_family.tip")
    .keywords(&["font", "typeface", "manrope", "text", "family"]),
    ui(
        "iroriUi.fontSize",
        "settings.field.ui_font_size.label",
        G_UI,
        Custom(CustomKind::FontSize),
    )
    .tooltip("settings.field.ui_font_size.tip")
    .keywords(&["zoom", "font", "scale", "text size"]),
    ui(
        "iroriUi.density",
        "settings.field.ui_density.label",
        G_UI,
        Choice(DENSITY),
    )
    .tooltip("settings.field.ui_density.tip")
    .keywords(&[
        "density", "compact", "spacious", "spacing", "padding", "dense",
    ]),
    ui(
        "iroriUi.reduceMotion",
        "settings.field.ui_reduce_motion.label",
        G_UI,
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
    ui(
        "iroriUi.libraryBackground",
        "settings.field.ui_library_background.label",
        G_BG,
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
    ui(
        "iroriUi.libraryBackgroundPicture",
        "settings.field.ui_library_background_picture.label",
        G_BG,
        Text(TextKind::File),
    )
    .tooltip("settings.field.ui_library_background_picture.tip")
    .keywords(&["background", "wallpaper", "picture", "image"]),
    ui(
        "iroriUi.libraryBackgroundStrength",
        "settings.field.ui_library_background_strength.label",
        G_BG,
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.ui_library_background_strength.tip")
    .keywords(&["background", "strength", "opacity", "intensity"]),
    ui(
        "iroriUi.libraryBackgroundDim",
        "settings.field.ui_library_background_dim.label",
        G_BG,
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.ui_library_background_dim.tip")
    .keywords(&["background", "dim", "darken", "fade"]),
    ui(
        "iroriUi.libraryBackgroundBlur",
        "settings.field.ui_library_background_blur.label",
        G_BG,
        Choice(LIBRARY_BACKGROUND_BLUR),
    )
    .tooltip("settings.field.ui_library_background_blur.tip")
    .keywords(&["background", "blur", "sharp", "clear", "crisp", "soft"]),
    ui(
        "iroriUi.heroBannerStrength",
        "settings.field.ui_hero_banner_strength.label",
        G_BG,
        Custom(CustomKind::Percent),
    )
    .tooltip("settings.field.ui_hero_banner_strength.tip")
    .keywords(&[
        "hero",
        "banner",
        "strength",
        "opacity",
        "brightness",
        "light",
        "game page",
    ]),
    ui(
        "iroriUi.showHeroLogos",
        "settings.field.ui_show_hero_logos.label",
        G_BG,
        Toggle,
    )
    .tooltip("settings.field.ui_show_hero_logos.tip")
    .keywords(&["logo", "logos", "hero", "title", "game page", "artwork"]),
    ui(
        "panel.library-look-shortcut",
        "settings.appearance.look_shortcut_title",
        G_LOOK,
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
    ui(
        "iroriUi.libraryQuickControls",
        "settings.field.ui_library_quick_controls.label",
        G_LOOK,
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
    ui(
        "iroriUi.coverHover",
        "settings.field.ui_cover_hover.label",
        G_LOOK,
        Choice(COVER_HOVER),
    )
    .tooltip("settings.field.ui_cover_hover.tip")
    .keywords(&["cover", "hover", "lift", "pointer", "focus", "animation"]),
    ui(
        "iroriUi.libraryFocusColumns",
        "settings.field.ui_focus_columns.label",
        G_LOOK,
        Choice(FOCUS_COLUMNS),
    )
    .tooltip("settings.field.ui_focus_columns.help")
    .keywords(&["focus", "column", "covers", "row", "width", "resize"]),
    ui(
        "iroriUi.libraryAutoLayout",
        "settings.field.ui_auto_layout.label",
        G_LOOK,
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
    ui(
        "iroriUi.aboutSectionSize",
        "settings.field.ui_about_section_size.label",
        G_GAME_PAGE,
        Choice(ABOUT_SECTION_SIZE),
    )
    .tooltip("settings.field.ui_about_section_size.tip")
    .keywords(&[
        "about",
        "description",
        "height",
        "read more",
        "expand",
        "game page",
        "compact",
        "tall",
        "full",
    ]),
    ui(
        "iroriUi.showGamePageCompatBadges",
        "settings.field.ui_show_game_page_compat_badges.label",
        G_GAME_PAGE,
        Toggle,
    )
    .tooltip("settings.field.ui_show_game_page_compat_badges.tip")
    .keywords(&[
        "protondb",
        "steam deck",
        "compatibility",
        "ratings",
        "badges",
        "linux",
        "game page",
    ]),
    ui(
        "panel.default-detail-rows",
        "settings.field.panel_default_detail_rows.label",
        G_GAME_PAGE,
        Panel(PanelKind::DefaultDetailRows),
    )
    .tooltip("settings.field.panel_default_detail_rows.tip")
    .keywords(&[
        "details",
        "rows",
        "fields",
        "game page",
        "inspector",
        "developer",
        "publisher",
        "hltb",
        "howlongtobeat",
    ]),
];

pub(super) const ADVANCED: &[FieldSpec] = &[
    // ---- Advanced -> Artwork & metadata ----
    adv(
        "iroriAutoFillArtwork",
        "settings.field.auto_fill_artwork.label",
        G_ART,
        Toggle,
    )
    .tooltip("settings.field.auto_fill_artwork.tip")
    .keywords(&[
        "artwork",
        "cover",
        "banner",
        "logo",
        "icon",
        "missing",
        "automatic",
        "fill",
    ]),
    adv(
        "panel.artwork-backlog",
        "settings.field.panel_artwork_backlog.label",
        G_ART,
        Panel(PanelKind::ArtworkBacklog),
    )
    .keywords(&["artwork", "missing", "find", "backlog", "covers", "bulk"]),
    adv(
        "steamGridDbApiKey",
        "settings.field.steam_grid_db_api_key.label",
        G_ART,
        Text(TextKind::Secret),
    )
    .tooltip("settings.field.steam_grid_db_api_key.tip")
    .placeholder(Key("settings.field.steam_grid_db_api_key.placeholder"))
    .keywords(&["steamgriddb", "artwork", "cover", "key"]),
    adv("iroriIgdb", "settings.field.igdb.label", G_ART, Toggle)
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
    adv(
        "panel.igdb",
        "settings.field.panel_igdb.label",
        G_ART,
        Panel(PanelKind::Igdb),
    )
    .tooltip("settings.field.panel_igdb.tip")
    .keywords(&["igdb", "twitch", "client id", "client secret"]),
    adv(
        "iroriSteamTitleMatch",
        "settings.field.steam_title_match.label",
        G_ART,
        Toggle,
    )
    .tooltip("settings.field.steam_title_match.tip")
    .keywords(&[
        "steam", "app id", "link", "match", "tags", "protondb", "metadata",
    ]),
    adv(
        "iroriSteamTagLimit",
        "settings.field.steam_tag_limit.label",
        G_ART,
        Text(TextKind::Number { min: 5, max: 20 }),
    )
    .tooltip("settings.field.steam_tag_limit.tip")
    .keywords(&["steam", "tags", "limit", "metadata"]),
    adv("iroriGameDb", "settings.field.gamedb.label", G_ART, Toggle)
        .tooltip("settings.field.gamedb.tip")
        .keywords(&[
            "gamedb",
            "lizardbyte",
            "metadata",
            "description",
            "genres",
            "artwork",
            "cover",
            "screenshots",
        ]),
    adv("iroriLutris", "settings.field.lutris.label", G_ART, Toggle)
        .tooltip("settings.field.lutris.tip")
        .keywords(&["lutris", "metadata", "description", "cover", "artwork"]),
    adv(
        "iroriWikipedia",
        "settings.field.wikipedia.label",
        G_ART,
        Toggle,
    )
    .tooltip("settings.field.wikipedia.tip")
    .keywords(&["wikipedia", "metadata", "description", "summary"]),
    adv("iroriVndb", "settings.field.vndb.label", G_ART, Toggle)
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
    adv(
        "iroriLaunchBox",
        "settings.field.launchbox.label",
        G_ART,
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
    adv(
        "panel.launchbox",
        "settings.field.panel_launchbox.label",
        G_ART,
        Panel(PanelKind::LaunchBox),
    )
    .keywords(&["launchbox", "game list", "remove", "disk", "space"]),
    adv(
        "iroriPhysicalMediaLogos",
        "settings.field.physical_media_logos.label",
        G_ART,
        Toggle,
    )
    .tooltip("settings.field.physical_media_logos.tip")
    .keywords(&[
        "cartridge",
        "disc",
        "cd",
        "dvd",
        "logo",
        "physical",
        "launchbox",
        "emulation",
        "big screen",
        "big picture",
    ]),
    adv(
        "panel.screenscraper",
        "settings.field.panel_screenscraper.label",
        G_ART,
        Panel(PanelKind::ScreenScraper),
    )
    .tooltip("settings.field.panel_screenscraper.tip")
    .keywords(&[
        "screenscraper",
        "video",
        "preview",
        "rom",
        "scrape",
        "media",
    ]),
    adv(
        "iroriUi.programIconArt",
        "settings.field.ui_program_icon_art.label",
        G_ART,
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
    adv(
        "iroriArtCacheLimit",
        "settings.field.art_cache_limit.label",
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
    adv(
        "githubApiToken",
        "settings.field.github_api_token.label",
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
    adv(
        "iroriCompatToolsPath",
        "settings.field.compat_tools_path.label",
        G_PATHS,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.compat_tools_path.tip")
    .placeholder(Key("settings.field.compat_tools_path.placeholder"))
    .keywords(&["proton", "wine", "download", "folder", "path", "ge-proton"]),
    adv(
        "defaultWinePrefixDir",
        "settings.field.default_wine_prefix_dir.label",
        G_PATHS,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.default_wine_prefix_dir.tip")
    .keywords(&["prefix", "path", "wineprefix"]),
    adv(
        "iroriCrossoverBottlesPath",
        "settings.field.crossover_bottles_path.label",
        G_PATHS,
        Text(TextKind::Directory),
    )
    .tag(Verbatim("CrossOver"))
    .tooltip("settings.field.crossover_bottles_path.tip")
    .placeholder(Verbatim("~/Library/Application Support/CrossOver/Bottles"))
    .keywords(&["crossover", "bottle", "bottles", "path", "mac"]),
    adv(
        "defaultSteamPath",
        "settings.field.default_steam_path.label",
        G_PATHS,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.default_steam_path.tip")
    .keywords(&["steam", "proton", "path"]),
    adv(
        "iroriProtonCpuLevel",
        "settings.field.proton_cpu_level.label",
        G_PATHS,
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
    adv(
        "showValveProton",
        "settings.field.show_valve_proton.label",
        G_PATHS,
        Toggle,
    )
    .tooltip("settings.field.show_valve_proton.tip")
    .keywords(&["proton", "valve", "steam"]),
    adv(
        "action.open-windows-files",
        "settings.field.action_open_windows_files.label",
        G_PATHS,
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
    adv(
        "allowInstallationBrokenAnticheat",
        "settings.field.allow_installation_broken_anticheat.label",
        G_PATHS,
        Toggle,
    )
    .tag(Verbatim("Linux"))
    .tooltip("settings.field.allow_installation_broken_anticheat.tip")
    .keywords(&["anticheat", "eac", "battleye", "denied"]),
    adv(
        "disableLogs",
        "settings.logs.write_diagnostic",
        G_DIAG,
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
    adv(
        "iroriShowLogOnLaunch",
        "settings.field.show_log_on_launch.label",
        G_DIAG,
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
    adv(
        "action.reset-settings",
        "settings.field.action_reset_settings.label",
        "settings.group.danger_zone",
        Action(ActionKind::ResetSettings),
    )
    .tooltip("settings.field.action_reset_settings.tip")
    .keywords(&["reset", "defaults", "factory", "redefinir", "danger"]),
];

pub(super) const SAVES: &[FieldSpec] = &[
    // ---- Saves ----
    save(
        "iroriSaveSnapshots",
        "settings.field.save_snapshots.label",
        "settings.group.save_sync",
        Text(TextKind::Number { min: 0, max: 50 }),
    )
    .tooltip("settings.field.save_snapshots.help")
    .keywords(&[
        "save", "snapshot", "cloud", "sync", "restore", "undo", "keep",
    ]),
    save(
        "panel.ludusavi",
        "settings.field.panel_ludusavi.label",
        G_LUDU,
        Panel(PanelKind::Ludusavi),
    )
    .tooltip("settings.field.panel_ludusavi.tip")
    .keywords(&["ludusavi", "backup", "save", "install"]),
    save(
        "iroriLudusaviPath",
        "settings.field.ludusavi_path.label",
        G_LUDU,
        Text(TextKind::File),
    )
    .tooltip("settings.field.ludusavi_path.tip")
    .placeholder(Key("settings.field.ludusavi_path.placeholder"))
    .keywords(&["ludusavi", "program", "path", "flatpak"]),
    save(
        "iroriLudusaviBackupPath",
        "settings.field.ludusavi_backup_path.label",
        G_LUDU,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.ludusavi_backup_path.tip")
    .placeholder(Key("settings.field.ludusavi_backup_path.placeholder"))
    .keywords(&["ludusavi", "backup", "folder", "path"]),
    save(
        "iroriLudusaviFullLimit",
        "settings.field.ludusavi_full_limit.label",
        G_LUDU,
        Choice(LUDUSAVI_FULL_LIMIT),
    )
    .tooltip("settings.field.ludusavi_full_limit.tip")
    .keywords(&["ludusavi", "backup", "retention", "keep", "full", "limit"]),
    save(
        "iroriLudusaviDifferentialLimit",
        "settings.field.ludusavi_differential_limit.label",
        G_LUDU,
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
