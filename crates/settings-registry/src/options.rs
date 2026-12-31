use super::primitives::{null_opt, num_opt, num_raw, raw_opt, str_opt};
use super::types::{
    ChoiceOption, ChoiceValue, Condition,
    Label::{Key, Verbatim},
    opt, when,
};
use irori_ui::i18n::LANGUAGES as UI_LANGUAGES;

/// Interface languages by native name (never translated).
pub(super) const LANGUAGES: [ChoiceOption; UI_LANGUAGES.len()] = {
    let mut out = [opt(ChoiceValue::Str("en"), Verbatim("English")); UI_LANGUAGES.len()];
    let mut i = 0;
    while i < UI_LANGUAGES.len() {
        let lang = UI_LANGUAGES[i];
        out[i] = raw_opt(lang.code, lang.native_name);
        i += 1;
    }
    out
};

/// `iroriSessionTrackMode`: how Irori detects when a sideloaded game exits.
pub(super) const SESSION_TRACK_MODE: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.session_track.auto"),
    str_opt("process", "settings.option.session_track.process"),
    str_opt("folder", "settings.option.session_track.folder"),
];

/// `iroriGogLaunchMode`: Windows GOG launch mode (direct vs GOG Galaxy handoff).
pub(super) const GOG_LAUNCH_MODE: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.gog_launch_mode.auto"),
    str_opt("direct", "settings.option.gog_launch_mode.direct"),
    str_opt("galaxy", "settings.option.gog_launch_mode.galaxy"),
];

/// `iroriAureliaSteamMode`: Steam client integration mode for optional Aurelia launches.
pub(super) const AURELIA_STEAM_MODE: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.aurelia_steam_mode.auto"),
    str_opt("host", "settings.option.aurelia_steam_mode.host"),
    str_opt("none", "settings.option.aurelia_steam_mode.none"),
    str_opt("wine", "settings.option.aurelia_steam_mode.wine"),
];

/// `iroriWindowsGpu`: Windows' graphics preference for the game's program.
pub(super) const WINDOWS_GPU: &[ChoiceOption] = &[
    str_opt("", "settings.option.windows_gpu.unset"),
    str_opt("auto", "settings.option.windows_gpu.auto"),
    str_opt("powerSaving", "settings.option.windows_gpu.power_saving"),
    str_opt(
        "highPerformance",
        "settings.option.windows_gpu.high_performance",
    ),
];

pub const NETWORK_MODE: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.network_mode.auto"),
    str_opt("online", "settings.option.network_mode.online"),
    str_opt("offline", "settings.option.network_mode.offline"),
];

pub(super) const THEME_MODE: &[ChoiceOption] = &[
    str_opt("system", "settings.option.theme_mode.system"),
    str_opt("dark", "settings.option.theme_mode.dark"),
    str_opt("light", "settings.option.theme_mode.light"),
];

pub(super) const ANIMATED_ARTWORK: &[ChoiceOption] = &[
    str_opt("off", "settings.option.animated_artwork.off"),
    str_opt(
        "hover_or_selection",
        "settings.option.animated_artwork.hover",
    ),
    str_opt("always", "settings.option.animated_artwork.always"),
];

pub(super) const TRANSLUCENCY: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.translucency.auto"),
    str_opt("off", "settings.option.translucency.off"),
    str_opt("subtle", "settings.option.translucency.subtle"),
    str_opt("strong", "settings.option.translucency.strong"),
];

pub(super) const OVERLAY_TRIGGER: &[ChoiceOption] = &[
    raw_opt("guide", "Guide"),
    raw_opt("selectStart", "Select + Start"),
];

pub(super) const BIG_SCREEN_TRIGGER: &[ChoiceOption] = &[
    raw_opt("start", "Start"),
    raw_opt("select", "Select"),
    raw_opt("guide", "Guide"),
    str_opt("off", "settings.controller_map.overview.off"),
];

pub(super) const BIG_PICTURE_SCALE: &[ChoiceOption] = &[
    num_raw(100, "100%"),
    num_raw(125, "125%"),
    num_raw(150, "150%"),
    num_raw(175, "175%"),
    num_raw(200, "200%"),
];

pub(super) const BP_BACKDROP_BLUR: &[ChoiceOption] = &[
    null_opt("settings.option.bp_backdrop_blur.auto"),
    str_opt("off", "settings.option.bp_backdrop_blur.off"),
    str_opt("standard", "settings.option.bp_backdrop_blur.standard"),
    str_opt("soft", "settings.option.bp_backdrop_blur.soft"),
];

pub(super) const NAV_SOUNDS: &[ChoiceOption] = &[
    str_opt("off", "settings.option.nav_sounds.off"),
    str_opt("soft", "settings.option.nav_sounds.soft"),
    str_opt("classic", "settings.option.nav_sounds.classic"),
];

pub(super) const IDLE_SCREEN: &[ChoiceOption] = &[
    str_opt("slideshow", "settings.option.idle_screen.slideshow"),
    str_opt("dim", "settings.option.idle_screen.dim"),
];

pub(super) const AMBIENT_MEDIA_SCOPE: &[ChoiceOption] = &[
    str_opt("off", "settings.option.ambient_scope.off"),
    str_opt(
        "big_picture_only",
        "settings.option.ambient_scope.big_picture",
    ),
    str_opt("desktop_only", "settings.option.ambient_scope.desktop"),
    str_opt("both", "settings.option.ambient_scope.both"),
];

pub(super) const PREVIEW_DELAY: &[ChoiceOption] = &[
    num_raw(500, "0.5s"),
    num_raw(1000, "1s"),
    num_raw(1500, "1.5s"),
    num_raw(2000, "2s"),
    num_raw(2500, "2.5s"),
    num_raw(3000, "3s"),
    num_raw(5000, "5s"),
];

/// The board shown first (`ageRatingBoard`): the region's, or one by name.
pub(super) const AGE_RATING_BOARDS: &[ChoiceOption] = &[
    str_opt("", "settings.option.age_rating_board.auto"),
    raw_opt("PEGI", "PEGI"),
    raw_opt("ESRB", "ESRB"),
    raw_opt("USK", "USK"),
    raw_opt("ACB", "ACB"),
    raw_opt("CERO", "CERO"),
    raw_opt("ClassInd", "ClassInd"),
    raw_opt("GRAC", "GRAC"),
    raw_opt("CSRR", "CSRR"),
    raw_opt("GOG", "GOG"),
];

pub(super) const COVER_HOVER: &[ChoiceOption] = &[
    str_opt("lift", "settings.option.cover_hover.lift"),
    str_opt("outline", "settings.option.cover_hover.outline"),
];

pub(super) const FOCUS_COLUMNS: &[ChoiceOption] = &[
    num_opt(0, "settings.option.focus_columns.auto"),
    num_raw(1, "1"),
    num_raw(2, "2"),
    num_raw(3, "3"),
];

pub(super) const DENSITY: &[ChoiceOption] = &[
    str_opt("compact", "settings.option.density.compact"),
    str_opt("comfortable", "settings.option.density.comfortable"),
    str_opt("spacious", "settings.option.density.spacious"),
];

pub(super) const ABOUT_SECTION_SIZE: &[ChoiceOption] = &[
    str_opt("compact", "settings.option.about_size.compact"),
    str_opt("default", "settings.option.about_size.default"),
    str_opt("tall", "settings.option.about_size.tall"),
    str_opt("full", "settings.option.about_size.full"),
];

pub(super) const LIBRARY_BACKGROUND: &[ChoiceOption] = &[
    str_opt("none", "settings.option.library_background.none"),
    str_opt("game_art", "settings.option.library_background.game_art"),
    str_opt("picture", "settings.option.library_background.picture"),
];

pub(super) const LIBRARY_BACKGROUND_BLUR: &[ChoiceOption] = &[
    str_opt("soft", "settings.option.library_background_blur.soft"),
    str_opt(
        "standard",
        "settings.option.library_background_blur.standard",
    ),
    str_opt("sharp", "settings.option.library_background_blur.sharp"),
];

pub(super) const STEAM_RUNTIME: &[ChoiceOption] = &[
    opt(
        ChoiceValue::False,
        Key("settings.option.steam_runtime.none"),
    ),
    raw_opt("umu-scout", "Steam Linux Runtime 1.0 (scout)"),
    raw_opt("umu-soldier", "Steam Linux Runtime 2.0 (soldier)"),
    raw_opt("umu-sniper", "Steam Linux Runtime 3.0 (sniper)"),
    raw_opt("umu-steamrt4", "Steam Linux Runtime 4.0"),
];

pub(super) const SHARPNESS: &[ChoiceOption] = &[
    num_opt(1, "settings.option.sharpness.softest"),
    num_raw(2, "2"),
    num_raw(3, "3"),
    num_raw(4, "4"),
    num_opt(5, "settings.option.sharpness.sharpest"),
];

pub(super) const UPDATE_HOURS: &[ChoiceOption] = &[
    str_opt("", "settings.option.update_hour.any"),
    raw_opt("0", "00:00"),
    raw_opt("1", "01:00"),
    raw_opt("2", "02:00"),
    raw_opt("3", "03:00"),
    raw_opt("4", "04:00"),
    raw_opt("5", "05:00"),
    raw_opt("6", "06:00"),
    raw_opt("7", "07:00"),
    raw_opt("8", "08:00"),
    raw_opt("9", "09:00"),
    raw_opt("10", "10:00"),
    raw_opt("11", "11:00"),
    raw_opt("12", "12:00"),
    raw_opt("13", "13:00"),
    raw_opt("14", "14:00"),
    raw_opt("15", "15:00"),
    raw_opt("16", "16:00"),
    raw_opt("17", "17:00"),
    raw_opt("18", "18:00"),
    raw_opt("19", "19:00"),
    raw_opt("20", "20:00"),
    raw_opt("21", "21:00"),
    raw_opt("22", "22:00"),
    raw_opt("23", "23:00"),
];

pub(super) const UPSCALE_METHOD: &[ChoiceOption] = &[
    raw_opt("fsr", "AMD FidelityFX Super Resolution 1.0 (FSR)"),
    raw_opt("nis", "NVIDIA Image Scaling (NIS)"),
    raw_opt("sgsr", "Snapdragon Game Super Resolution (SGSR)"),
    str_opt("integer", "settings.option.upscale_method.integer"),
    str_opt("stretch", "settings.option.upscale_method.stretch"),
];

pub(super) const WINDOW_TYPE: &[ChoiceOption] = &[
    str_opt("fullscreen", "settings.option.window_type.fullscreen"),
    str_opt("borderless", "settings.option.window_type.borderless"),
    str_opt("windowed", "settings.option.window_type.windowed"),
];

pub(super) const LSFG_MULTIPLIER: &[ChoiceOption] = &[
    num_raw(2, "2×"),
    num_raw(3, "3×"),
    num_raw(4, "4×"),
    num_raw(6, "6×"),
    num_raw(8, "8×"),
];

pub(super) const LSFG_LAYER: &[ChoiceOption] = &[
    raw_opt(irori_settings_schema::LAYER_LSFG_VK, "lsfg-vk"),
    raw_opt(irori_settings_schema::LAYER_MAKO, "MAKO"),
];

pub(super) const LSFG_FLOW_SCALE: &[ChoiceOption] = &[
    num_raw(25, "25%"),
    num_raw(50, "50%"),
    num_raw(75, "75%"),
    num_raw(85, "85%"),
    num_raw(100, "100%"),
];

pub(super) const LUDUSAVI_INTERVAL: &[ChoiceOption] = &[
    num_opt(0, "settings.option.ludusavi_interval.0"),
    num_opt(15, "settings.option.ludusavi_interval.15"),
    num_opt(30, "settings.option.ludusavi_interval.30"),
    num_opt(60, "settings.option.ludusavi_interval.60"),
    num_opt(120, "settings.option.ludusavi_interval.120"),
];

pub(super) const LUDUSAVI_FULL_LIMIT: &[ChoiceOption] = &[
    num_opt(0, "settings.option.ludusavi_limit.ludusavi"),
    num_raw(1, "1"),
    num_raw(2, "2"),
    num_raw(3, "3"),
    num_raw(5, "5"),
    num_raw(10, "10"),
];

pub(super) const LUDUSAVI_DIFFERENTIAL_LIMIT: &[ChoiceOption] = &[
    str_opt("", "settings.option.ludusavi_limit.ludusavi"),
    str_opt("0", "settings.option.ludusavi_limit.none"),
    raw_opt("1", "1"),
    raw_opt("3", "3"),
    raw_opt("5", "5"),
    raw_opt("10", "10"),
];

pub(super) const ART_CACHE_LIMIT: &[ChoiceOption] = &[
    num_opt(0, "settings.option.art_cache_limit.0"),
    num_opt(512, "settings.option.art_cache_limit.512"),
    num_opt(1024, "settings.option.art_cache_limit.1024"),
    num_opt(2048, "settings.option.art_cache_limit.2048"),
    num_opt(5120, "settings.option.art_cache_limit.5120"),
    num_opt(10240, "settings.option.art_cache_limit.10240"),
];

pub(super) const REPLAY_SECONDS: &[ChoiceOption] = &[
    num_opt(15, "settings.option.replay_seconds.15"),
    num_opt(30, "settings.option.replay_seconds.30"),
    num_opt(60, "settings.option.replay_seconds.60"),
    num_opt(120, "settings.option.replay_seconds.120"),
    num_opt(300, "settings.option.replay_seconds.300"),
    num_opt(600, "settings.option.replay_seconds.600"),
];

pub(super) const REPLAY_QUALITY: &[ChoiceOption] = &[
    str_opt("medium", "settings.option.replay_quality.medium"),
    str_opt("high", "settings.option.replay_quality.high"),
    str_opt("very_high", "settings.option.replay_quality.very_high"),
    str_opt("ultra", "settings.option.replay_quality.ultra"),
];

pub(super) const REPLAY_AUDIO: &[ChoiceOption] = &[
    str_opt("desktop", "settings.option.replay_audio.desktop"),
    str_opt(
        "desktop_and_mic",
        "settings.option.replay_audio.desktop_and_mic",
    ),
    str_opt("game", "settings.option.replay_audio.game"),
    str_opt("none", "settings.option.replay_audio.none"),
];

pub(super) const REPLAY_FPS: &[ChoiceOption] = &[
    num_opt(30, "settings.option.replay_fps.30"),
    num_opt(60, "settings.option.replay_fps.60"),
    num_opt(120, "settings.option.replay_fps.120"),
    num_opt(144, "settings.option.replay_fps.144"),
];

pub(super) const REPLAY_CODEC: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.replay_codec.auto"),
    str_opt("h264", "settings.option.replay_codec.h264"),
    str_opt("hevc", "settings.option.replay_codec.hevc"),
    str_opt("av1", "settings.option.replay_codec.av1"),
];

pub(super) const REPLAY_RESOLUTION: &[ChoiceOption] = &[
    str_opt("native", "settings.option.replay_resolution.native"),
    str_opt("3840x2160", "settings.option.replay_resolution.2160"),
    str_opt("2560x1440", "settings.option.replay_resolution.1440"),
    str_opt("1920x1080", "settings.option.replay_resolution.1080"),
    str_opt("1280x720", "settings.option.replay_resolution.720"),
];

pub(super) const REPLAY_CAPTURE: &[ChoiceOption] = &[
    str_opt("screen", "settings.option.replay_capture.screen"),
    str_opt("portal", "settings.option.replay_capture.portal"),
];

pub(super) const REPLAY_STORAGE: &[ChoiceOption] = &[
    str_opt("ram", "settings.option.replay_storage.ram"),
    str_opt("disk", "settings.option.replay_storage.disk"),
];

pub(super) const FPS_LIMITER: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.fps_limiter.auto"),
    raw_opt("gamescope", "gamescope"),
    raw_opt("mangohud", "MangoHud"),
    raw_opt("dxvk", "DXVK"),
];

pub(super) const FPS_LIMIT_METHOD: &[ChoiceOption] = &[
    str_opt("late", "settings.hud.fps_limit_method.late_short"),
    str_opt("early", "settings.hud.fps_limit_method.early_short"),
];

pub(super) const VSYNC_MODES: &[ChoiceOption] = &[
    str_opt("default", "settings.hud.vsync.default"),
    str_opt("off", "settings.hud.vsync.off"),
    str_opt("mailbox", "settings.hud.vsync.mailbox"),
    str_opt("adaptive", "settings.hud.vsync.adaptive"),
    str_opt("on", "settings.hud.vsync.on"),
];

pub(super) const PROTON_CPU_LEVEL: &[ChoiceOption] = &[
    str_opt("auto", "settings.option.proton_cpu_level.auto"),
    str_opt("baseline", "settings.option.proton_cpu_level.baseline"),
    str_opt("v3", "settings.option.proton_cpu_level.v3"),
];

pub(super) const SUNSHINE_GAMES: &[ChoiceOption] = &[
    str_opt("installed", "settings.option.sunshine_games.installed"),
    str_opt("favourites", "settings.option.sunshine_games.favourites"),
];

pub(super) const NEEDS_AGE_RATINGS: &[Condition] = &[when(
    "iroriUi.showAgeRatings",
    true,
    "settings.requires.age_ratings",
)];
pub(super) const NEEDS_TRAY: &[Condition] =
    &[when("noTrayIcon", false, "settings.requires.tray_icon")];
pub(super) const NEEDS_EXIT_TO_TRAY: &[Condition] = &[
    when("noTrayIcon", false, "settings.requires.tray_icon"),
    when("exitToTray", true, "settings.requires.close_to_tray"),
];
pub(super) const NEEDS_START_WITH_SYSTEM: &[Condition] = &[
    when("noTrayIcon", false, "settings.requires.tray_icon"),
    when(
        "iroriStartWithSystem",
        true,
        "settings.requires.start_with_system",
    ),
];
pub(super) const NEEDS_WAYLAND: &[Condition] = &[when(
    "enableWineWayland",
    true,
    "settings.requires.wine_wayland",
)];
pub(super) const NEEDS_FSR: &[Condition] = &[when("enableFSR", true, "settings.requires.fsr")];
pub(super) const NEEDS_DXVK: &[Condition] =
    &[when("autoInstallDxvk", true, "settings.requires.dxvk")];
pub(super) const NEEDS_DXMT: &[Condition] = &[when("iroriUseDxmt", true, "settings.requires.dxmt")];
pub(super) const NEEDS_FPS_LIMIT: &[Condition] = &[when(
    "enableDXVKFpsLimit",
    true,
    "settings.requires.fps_limit",
)];
pub(super) const NEEDS_MANGOHUD: &[Condition] =
    &[when("showMangohud", true, "settings.requires.mangohud")];
pub(super) const NEEDS_NVAPI: &[Condition] = &[when(
    "autoInstallDxvkNvapi",
    true,
    "settings.requires.dxvk_nvapi",
)];
pub(super) const NEEDS_ACHIEVEMENT_NOTICES: &[Condition] = &[when(
    "iroriAchievementNotices",
    true,
    "settings.requires.achievement_notices",
)];
pub(super) const NEEDS_LSFG: &[Condition] =
    &[when("iroriLsfg.enabled", true, "settings.requires.lsfg")];
pub(super) const NEEDS_VKD3D: &[Condition] =
    &[when("autoInstallVkd3d", true, "settings.requires.vkd3d")];
pub(super) const NEEDS_SUNSHINE: &[Condition] = &[when(
    "iroriSunshine.enabled",
    true,
    "settings.requires.sunshine",
)];
pub(super) const NEEDS_DISCORD: &[Condition] =
    &[when("discordRPC", true, "settings.requires.discord")];
pub(super) const NEEDS_REPLAY: &[Condition] = &[when(
    "iroriReplay.enabled",
    true,
    "settings.requires.replay",
)];
pub(super) const NEEDS_GAMESCOPE: &[Condition] = &[when(
    "gamescope.iroriEnabled",
    true,
    "settings.requires.gamescope",
)];
pub(super) const NEEDS_UPSCALING: &[Condition] = &[
    when(
        "gamescope.iroriEnabled",
        true,
        "settings.requires.gamescope",
    ),
    when(
        "gamescope.enableUpscaling",
        true,
        "settings.requires.gamescope_upscaling",
    ),
];
pub(super) const NEEDS_LIMITER: &[Condition] = &[
    when(
        "gamescope.iroriEnabled",
        true,
        "settings.requires.gamescope",
    ),
    when(
        "gamescope.enableLimiter",
        true,
        "settings.requires.gamescope_limiter",
    ),
];
pub(super) const NEEDS_GAMESCOPE_FRAME_GEN: &[Condition] = &[
    when(
        "gamescope.iroriEnabled",
        true,
        "settings.requires.gamescope",
    ),
    when(
        "gamescope.iroriFrameGen",
        true,
        "settings.requires.gamescope_frame_gen",
    ),
];
pub(super) const NEEDS_WALLPAPER_COLORS: &[Condition] = &[when(
    "iroriUi.wallpaperColors",
    true,
    "settings.requires.wallpaper_colors",
)];
pub(super) const NEEDS_AUTO_EXTRACT: &[Condition] = &[when(
    "iroriWebDownloads.autoExtract",
    true,
    "settings.requires.web_auto_extract",
)];
pub(super) const NEEDS_BITTORRENT: &[Condition] = &[when(
    "iroriWebDownloads.bittorrent",
    true,
    "settings.requires.web_bittorrent",
)];
const GAME_PREVIEWS_ON: Condition = when(
    "iroriAmbientMedia.gamePreviews",
    true,
    "settings.requires.game_previews",
);
pub(super) const NEEDS_GAME_PREVIEWS: &[Condition] = &[GAME_PREVIEWS_ON];
pub(super) const NEEDS_PREVIEW_SOUND: &[Condition] = &[
    GAME_PREVIEWS_ON,
    when(
        "iroriAmbientMedia.previewSound",
        true,
        "settings.requires.preview_sound",
    ),
];

/// `iroriWineDpi`: Windows DPI (`LogPixels`) applied to Linux Wine/Proton prefixes.
pub(super) const WINE_DPI: &[ChoiceOption] = &[
    num_opt(0, "settings.option.wine_dpi.default"),
    num_raw(96, "100% (96 DPI)"),
    num_raw(120, "125% (120 DPI)"),
    num_raw(144, "150% (144 DPI)"),
    num_raw(168, "175% (168 DPI)"),
    num_raw(192, "200% (192 DPI)"),
    num_raw(216, "225% (216 DPI)"),
    num_raw(240, "250% (240 DPI)"),
];
