use super::options::{
    FPS_LIMIT_HELP, FPS_LIMITER, NEEDS_DXMT, NEEDS_DXVK, NEEDS_FPS_LIMIT, NEEDS_GAMESCOPE, NEEDS_LIMITER,
    NEEDS_MANGOHUD, NEEDS_REPLAY, NEEDS_UPSCALING, NEEDS_VKD3D, REPLAY_AUDIO, REPLAY_CAPTURE,
    REPLAY_CODEC, REPLAY_FPS, REPLAY_QUALITY, REPLAY_RESOLUTION, REPLAY_SECONDS, UPSCALE_METHOD,
    WINDOW_TYPE,
};
use super::types::{
    CustomKind,
    FieldKind::{Choice, Custom, Panel, Text, Toggle},
    FieldSection::{Performance, Wine},
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, game, game_only,
};
use irori_runtime::DxTool;

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- Wine & Proton ----
    game_only(
        "iroriNoWine",
        "settings.field.no_wine.label",
        Wine,
        "settings.group.compatibility_layer",
        Toggle,
    )
    .help("settings.field.no_wine.help")
    .keywords(&["wine", "proton", "native", "openjk", "port", "replacement"]),
    game(
        "wineVersion",
        "settings.field.wine_version.label",
        Wine,
        "settings.group.compatibility_layer",
        Custom(CustomKind::WineVersion),
    )
    .tooltip("settings.field.wine_version.tip")
    .keywords(&["wine", "proton", "ge", "version", "runner"]),
    game(
        "winePrefix",
        "settings.field.wine_prefix.label",
        Wine,
        "settings.group.compatibility_layer",
        Text(TextKind::Directory),
    )
    .help("settings.field.wine_prefix.help")
    .tooltip("settings.field.wine_prefix.tip")
    .placeholder(Key("settings.field.wine_prefix.placeholder"))
    .keywords(&["prefix", "wineprefix", "path", "bottle"]),
    game(
        "wineCrossoverBottle",
        "settings.field.wine_crossover_bottle.label",
        Wine,
        "settings.group.compatibility_layer",
        Text(TextKind::Plain),
    )
    .tag(Verbatim("CrossOver"))
    .help("settings.field.wine_crossover_bottle.help")
    .tooltip("settings.field.wine_crossover_bottle.tip")
    .keywords(&["crossover", "bottle", "prefix", "mac"]),
    game(
        "disableUMU",
        "settings.field.disable_umu.label",
        Wine,
        "settings.group.compatibility_layer",
        Toggle,
    )
    .inverted()
    .tag(Verbatim("Proton"))
    .help("settings.field.disable_umu.help")
    .tooltip("settings.field.disable_umu.tip")
    .keywords(&["umu", "proton", "protonfixes", "fixes"]),
    game_only(
        "iroriUmuId",
        "settings.field.umu_id.label",
        Wine,
        "settings.group.compatibility_layer",
        Text(TextKind::Plain),
    )
    .tag(Verbatim("umu"))
    .help("settings.field.umu_id.help")
    .tooltip("settings.field.umu_id.tip")
    .placeholder(Verbatim("umu-1091500"))
    .keywords(&["umu", "gameid", "protonfixes", "proton", "fixes"]),
    game_only(
        "panel.umu",
        "settings.field.panel_umu.label",
        Wine,
        "settings.group.compatibility_layer",
        Panel(PanelKind::Umu),
    )
    .tooltip("settings.field.panel_umu.tip")
    .keywords(&["umu", "gameid", "protonfixes", "database"]),
    game(
        "iroriProtonPreferSdl",
        "settings.field.proton_prefer_sdl.label",
        Wine,
        "settings.group.compatibility_layer",
        Toggle,
    )
    .tag(Verbatim("Proton"))
    .help("settings.field.proton_prefer_sdl.help")
    .tooltip("settings.field.proton_prefer_sdl.tip")
    .keywords(&[
        "sdl",
        "controller",
        "gamepad",
        "joystick",
        "hidraw",
        "evdev",
        "proton_prefer_sdl",
    ]),
    game(
        "iroriDllOverrides",
        "settings.field.dll_overrides.label",
        Wine,
        "settings.group.compatibility_layer",
        Custom(CustomKind::DllOverrides),
    )
    .help("settings.field.dll_overrides.help")
    .tooltip("settings.field.dll_overrides.tip")
    .keywords(&[
        "dll",
        "overrides",
        "winedlloverrides",
        "native",
        "builtin",
        "disabled",
        "lutris",
    ]),
    game(
        "iroriAutoProxyDlls",
        "settings.field.auto_proxy_dlls.label",
        Wine,
        "settings.group.compatibility_layer",
        Toggle,
    )
    .help("settings.field.auto_proxy_dlls.help")
    .tooltip("settings.field.auto_proxy_dlls.tip")
    .keywords(&[
        "dll",
        "proxy",
        "auto",
        "winedlloverrides",
        "mod",
        "winmm",
        "version",
        "dinput8",
    ]),
    game(
        "enableWoW64",
        "settings.field.enable_wow64.label",
        Wine,
        "settings.group.compatibility_layer",
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .help("settings.field.enable_wow64.help")
    .tooltip("settings.field.enable_wow64.tip")
    .keywords(&["wow64", "32-bit", "multilib"]),
    game(
        "enableEsync",
        "settings.field.enable_esync.label",
        Wine,
        "settings.group.wine_sync",
        Toggle,
    )
    .help("settings.field.enable_esync.help")
    .tooltip("settings.field.enable_esync.tip")
    .keywords(&["esync", "eventfd", "sync", "performance"]),
    game(
        "enableFsync",
        "settings.field.enable_fsync.label",
        Wine,
        "settings.group.wine_sync",
        Toggle,
    )
    .help("settings.field.enable_fsync.help")
    .tooltip("settings.field.enable_fsync.tip")
    .keywords(&["fsync", "futex", "sync", "performance"]),
    game(
        "iroriNtsync",
        "settings.field.ntsync.label",
        Wine,
        "settings.group.wine_sync",
        Toggle,
    )
    .help("settings.field.ntsync.help")
    .tooltip("settings.field.ntsync.tip")
    .keywords(&["ntsync", "kernel", "sync", "performance"]),
    game(
        "enableMsync",
        "settings.field.enable_msync.label",
        Wine,
        "settings.group.wine_sync",
        Toggle,
    )
    .tooltip("settings.field.enable_msync.tip")
    .tag(Verbatim("macOS"))
    .keywords(&["msync", "sync", "mac"]),
    game(
        "iroriRetinaMode",
        "settings.field.retina_mode.label",
        Wine,
        "settings.group.display",
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .help("settings.field.retina_mode.help")
    .tooltip("settings.field.retina_mode.tip")
    .keywords(&["retina", "hidpi", "resolution", "scaling", "mac"]),
    game(
        "iroriMetalFxDlss",
        "settings.field.metal_fx_dlss.label",
        Wine,
        "settings.group.display",
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .help("settings.field.metal_fx_dlss.help")
    .keywords(&[
        "dlss",
        "metalfx",
        "upscaling",
        "nvidia",
        "d3dmetal",
        "dxmt",
        "game porting toolkit",
        "gptk",
        "crossover",
        "mac",
    ]),
    game(
        "autoInstallDxvk",
        "settings.field.auto_install_dxvk.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .help("settings.field.auto_install_dxvk.help")
    .tooltip("settings.field.auto_install_dxvk.tip")
    .keywords(&["dxvk", "directx", "d3d11", "vulkan"]),
    game(
        "autoInstallVkd3d",
        "settings.field.auto_install_vkd3d.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .help("settings.field.auto_install_vkd3d.help")
    .tooltip("settings.field.auto_install_vkd3d.tip")
    .keywords(&["vkd3d", "directx 12", "d3d12", "vulkan"])
    .requires(NEEDS_DXVK),
    game(
        "autoInstallDxvkNvapi",
        "settings.field.auto_install_dxvk_nvapi.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .help("settings.field.auto_install_dxvk_nvapi.help")
    .tooltip("settings.field.auto_install_dxvk_nvapi.tip")
    .keywords(&["nvapi", "dlss", "nvidia"])
    .requires(NEEDS_DXVK),
    game(
        "iroriDxvkVersion",
        "settings.field.dxvk_version.label",
        Wine,
        "settings.group.graphics_translation",
        Custom(CustomKind::ToolVersion(DxTool::Dxvk)),
    )
    .help("settings.field.tool_version.help")
    .tooltip("settings.field.dxvk_version.tip")
    .keywords(&["dxvk", "version", "release"])
    .requires(NEEDS_DXVK),
    game(
        "iroriVkd3dVersion",
        "settings.field.vkd3d_version.label",
        Wine,
        "settings.group.graphics_translation",
        Custom(CustomKind::ToolVersion(DxTool::Vkd3d)),
    )
    .help("settings.field.tool_version.help")
    .tooltip("settings.field.vkd3d_version.tip")
    .keywords(&["vkd3d", "version", "release"])
    .requires(NEEDS_VKD3D),
    game(
        "iroriDescriptorHeap",
        "settings.field.descriptor_heap.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .help("settings.field.descriptor_heap.help")
    .tooltip("settings.field.descriptor_heap.tip")
    .keywords(&[
        "descriptor heap",
        "descriptor_heap",
        "vkd3d_config",
        "proton_vkd3d_heap",
        "d3d12",
    ]),
    game(
        "preferSystemLibs",
        "settings.field.prefer_system_libs.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .help("settings.field.prefer_system_libs.help")
    .tooltip("settings.field.prefer_system_libs.tip")
    .keywords(&["libraries", "ld_library_path", "system"]),
    game(
        "iroriUseDxmt",
        "settings.field.use_dxmt.label",
        Wine,
        "settings.group.graphics_translation",
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .help("settings.field.use_dxmt.help")
    .tooltip("settings.field.use_dxmt.tip")
    .keywords(&[
        "dxmt",
        "directx",
        "d3d10",
        "d3d11",
        "metal",
        "winemetal",
        "sikarugir",
        "mac",
    ]),
    game(
        "iroriDxmtVersion",
        "settings.field.dxmt_version.label",
        Wine,
        "settings.group.graphics_translation",
        Custom(CustomKind::DxmtVersion),
    )
    .tag(Verbatim("macOS"))
    .help("settings.field.tool_version.help")
    .tooltip("settings.field.dxmt_version.tip")
    .keywords(&["dxmt", "version", "release", "metal", "mac"])
    .requires(NEEDS_DXMT),
    game(
        "eacRuntime",
        "settings.field.eac_runtime.label",
        Wine,
        "settings.group.anti_cheat",
        Toggle,
    )
    .tooltip("settings.field.eac_runtime.tip")
    .keywords(&["eac", "easyanticheat", "anticheat", "runtime"]),
    game(
        "battlEyeRuntime",
        "settings.field.battleye_runtime.label",
        Wine,
        "settings.group.anti_cheat",
        Toggle,
    )
    .tooltip("settings.field.battleye_runtime.tip")
    .keywords(&["battleye", "anticheat", "runtime"]),
    // ---- Performance ----
    game_only(
        "panel.performance-hud",
        "settings.field.panel_performance_hud.label",
        Performance,
        "settings.group.performance_hud",
        Panel(PanelKind::PerformanceHud),
    )
    .tooltip("settings.field.panel_performance_hud.tip")
    .keywords(&[
        "hud",
        "mangohud",
        "metal",
        "overlay",
        "fps",
        "frametime",
        "performance",
        "in-game stats",
        "stats",
    ]),
    game_only(
        "panel.optiscaler",
        "settings.field.panel_optiscaler.label",
        Performance,
        "settings.group.optiscaler",
        Panel(PanelKind::Optiscaler),
    )
    .tooltip("settings.field.panel_optiscaler.tip")
    .keywords(&[
        "optiscaler",
        "upscaling",
        "dlss",
        "xess",
        "fsr",
        "fakenvapi",
        "optipatcher",
        "proxy",
        "shortcut",
    ]),
    game(
        "useGameMode",
        "settings.field.use_game_mode.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .help("settings.field.use_game_mode.help")
    .tooltip("settings.field.use_game_mode.tip")
    .keywords(&["gamemode", "feral", "performance", "cpu governor"]),
    game(
        "showMangohud",
        "settings.field.show_mangohud.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .help("settings.field.show_mangohud.help")
    .tooltip("settings.field.show_mangohud.tip")
    .keywords(&["mangohud", "overlay", "fps", "hud"]),
    game(
        "iroriMangohudHidden",
        "settings.field.mangohud_hidden.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .help("settings.field.mangohud_hidden.help")
    .keywords(&["mangohud", "hidden", "overlay", "no_display", "hud"])
    .requires(NEEDS_MANGOHUD),
    game(
        "showFps",
        "settings.field.show_fps.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .tooltip("settings.field.show_fps.tip")
    .keywords(&["fps", "hud", "dxvk", "counter"]),
    game(
        "iroriReplay.enabled",
        "settings.field.replay_enabled.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .help("settings.field.replay_enabled.help")
    .tooltip("settings.field.replay_enabled.tip")
    .keywords(&["replay", "clip", "record", "video", "instant replay"]),
    game(
        "panel.replay",
        "settings.field.panel_replay.label",
        Performance,
        "settings.group.replay_buffer",
        Panel(PanelKind::Replay),
    )
    .tooltip("settings.field.panel_replay.tip")
    .keywords(&[
        "replay",
        "clip",
        "record",
        "video",
        "capture",
        "gpu-screen-recorder",
        "shadowplay",
    ]),
    game(
        "iroriReplay.seconds",
        "settings.field.replay_seconds.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_SECONDS),
    )
    .tooltip("settings.field.replay_seconds.tip")
    .keywords(&["replay", "clip", "length", "duration", "seconds"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.quality",
        "settings.field.replay_quality.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_QUALITY),
    )
    .help("settings.field.replay_quality.help")
    .tooltip("settings.field.replay_quality.tip")
    .keywords(&["replay", "clip", "quality", "bitrate"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.audio",
        "settings.field.replay_audio.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_AUDIO),
    )
    .tooltip("settings.field.replay_audio.tip")
    .keywords(&["replay", "clip", "audio", "sound", "microphone"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.capture",
        "settings.field.replay_capture.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_CAPTURE),
    )
    .help("settings.field.replay_capture.help")
    .tooltip("settings.field.replay_capture.tip")
    .keywords(&["replay", "clip", "monitor", "screen", "portal", "wayland"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.folder",
        "settings.field.replay_folder.label",
        Performance,
        "settings.group.replay_buffer",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.replay_folder.tip")
    .placeholder(Key("settings.field.replay_folder.placeholder"))
    .keywords(&["replay", "clip", "folder", "videos", "output"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.fps",
        "settings.field.replay_fps.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_FPS),
    )
    .keywords(&["replay", "clip", "fps", "frame rate", "framerate"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.codec",
        "settings.field.replay_codec.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_CODEC),
    )
    .help("settings.field.replay_codec.help")
    .keywords(&["replay", "clip", "codec", "h264", "hevc", "av1", "encoder"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.resolution",
        "settings.field.replay_resolution.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_RESOLUTION),
    )
    .help("settings.field.replay_resolution.help")
    .keywords(&["replay", "clip", "resolution", "size", "1080p", "scale"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.monitor",
        "settings.field.replay_monitor.label",
        Performance,
        "settings.group.replay_buffer",
        Text(TextKind::Plain),
    )
    .placeholder(Key("settings.field.replay_monitor.placeholder"))
    .help("settings.field.replay_monitor.help")
    .keywords(&[
        "replay",
        "clip",
        "monitor",
        "display",
        "screen",
        "connector",
    ])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.restart",
        "settings.field.replay_restart.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .help("settings.field.replay_restart.help")
    .keywords(&["replay", "clip", "restart", "crash", "recorder"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.journal",
        "settings.field.replay_journal.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .help("settings.field.replay_journal.help")
    .keywords(&["replay", "clip", "journal", "note", "diary"])
    .requires(NEEDS_REPLAY),
    game(
        "enableDXVKFpsLimit",
        "settings.field.enable_dxvk_fps_limit.label",
        Performance,
        "settings.group.frame_rate",
        Toggle,
    )
    .help(FPS_LIMIT_HELP)
    .tooltip("settings.field.enable_dxvk_fps_limit.tip")
    .keywords(&[
        "fps",
        "limit",
        "cap",
        "dxvk",
        "frame rate",
        "mangohud",
        "fps_limit",
    ]),
    game(
        "DXVKFpsCap",
        "settings.field.dxvk_fps_cap.label",
        Performance,
        "settings.group.frame_rate",
        Text(TextKind::Digits { max_len: 4 }),
    )
    .tooltip("settings.field.dxvk_fps_cap.tip")
    .placeholder(Verbatim("60"))
    .keywords(&["fps", "limit", "cap"])
    .requires(NEEDS_FPS_LIMIT),
    // Linux only (`supported_on_host`): DXVK is the only limiter elsewhere.
    game(
        "iroriFpsLimiter",
        "settings.field.fps_limiter.label",
        Performance,
        "settings.group.frame_rate",
        Choice(FPS_LIMITER),
    )
    .help("settings.field.fps_limiter.help")
    .keywords(&["fps", "limit", "limiter", "gamescope", "mangohud", "dxvk"])
    .requires(NEEDS_FPS_LIMIT),
    game(
        "gamescope.iroriEnabled",
        "settings.field.gamescope_enabled.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .help("settings.field.gamescope_enabled.help")
    .tooltip("settings.field.gamescope_enabled.tip")
    .keywords(&["gamescope", "compositor", "presenter", "window"]),
    game(
        "gamescope.enableUpscaling",
        "settings.field.gamescope_enable_upscaling.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .help("settings.field.gamescope_enable_upscaling.help")
    .tooltip("settings.field.gamescope_enable_upscaling.tip")
    .keywords(&["gamescope", "upscale", "resolution"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.upscaleMethod",
        "settings.field.gamescope_upscale_method.label",
        Performance,
        "settings.group.gamescope",
        Choice(UPSCALE_METHOD),
    )
    .tooltip("settings.field.gamescope_upscale_method.tip")
    .keywords(&["gamescope", "fsr", "nis", "integer"])
    .requires(NEEDS_UPSCALING),
    game(
        "gamescope.windowType",
        "settings.field.gamescope_window_type.label",
        Performance,
        "settings.group.gamescope",
        Choice(WINDOW_TYPE),
    )
    .tooltip("settings.field.gamescope_window_type.tip")
    .keywords(&["gamescope", "fullscreen", "borderless", "windowed"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.gameWidth",
        "settings.field.gamescope_game_width.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 5 }),
    )
    .tooltip("settings.field.gamescope_game_width.tip")
    .placeholder(Verbatim("1280"))
    .keywords(&["gamescope", "resolution", "width"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.gameHeight",
        "settings.field.gamescope_game_height.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 5 }),
    )
    .tooltip("settings.field.gamescope_game_height.tip")
    .placeholder(Verbatim("720"))
    .keywords(&["gamescope", "resolution", "height"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.upscaleWidth",
        "settings.field.gamescope_upscale_width.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 5 }),
    )
    .tooltip("settings.field.gamescope_upscale_width.tip")
    .placeholder(Verbatim("2560"))
    .keywords(&["gamescope", "resolution", "width"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.upscaleHeight",
        "settings.field.gamescope_upscale_height.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 5 }),
    )
    .tooltip("settings.field.gamescope_upscale_height.tip")
    .placeholder(Verbatim("1440"))
    .keywords(&["gamescope", "resolution", "height"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.enableLimiter",
        "settings.field.gamescope_enable_limiter.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_limiter.tip")
    .keywords(&["gamescope", "fps", "limit"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.fpsLimiter",
        "settings.field.gamescope_fps_limiter.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 3 }),
    )
    .tooltip("settings.field.gamescope_fps_limiter.tip")
    .placeholder(Verbatim("60"))
    .keywords(&["gamescope", "fps", "limit"])
    .requires(NEEDS_LIMITER),
    game(
        "gamescope.fpsLimiterNoFocus",
        "settings.field.gamescope_fps_limiter_no_focus.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 3 }),
    )
    .tooltip("settings.field.gamescope_fps_limiter_no_focus.tip")
    .placeholder(Verbatim("30"))
    .keywords(&["gamescope", "fps", "limit", "focus", "background"])
    .requires(NEEDS_LIMITER),
    game(
        "gamescope.enableForceGrabCursor",
        "settings.field.gamescope_enable_force_grab_cursor.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_force_grab_cursor.tip")
    .keywords(&["gamescope", "cursor", "mouse", "grab"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.enableHdr",
        "settings.field.gamescope_enable_hdr.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .help("settings.field.gamescope_enable_hdr.help")
    .keywords(&["gamescope", "hdr", "high dynamic range", "hdr-enabled"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.additionalOptions",
        "settings.field.gamescope_additional_options.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.gamescope_additional_options.tip")
    .placeholder(Verbatim("--adaptive-sync"))
    .keywords(&["gamescope", "options", "arguments"])
    .requires(NEEDS_GAMESCOPE),
];
