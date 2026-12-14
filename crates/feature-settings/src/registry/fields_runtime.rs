use super::options::{
    FPS_LIMIT_METHOD, FPS_LIMITER, NEEDS_FPS_LIMIT, NEEDS_GAMESCOPE, NEEDS_LIMITER, NEEDS_MANGOHUD,
    NEEDS_REPLAY, NEEDS_UPSCALING, REPLAY_AUDIO, REPLAY_CAPTURE, REPLAY_CODEC, REPLAY_FPS,
    REPLAY_QUALITY, REPLAY_RESOLUTION, REPLAY_SECONDS, REPLAY_STORAGE, UPSCALE_METHOD, VSYNC_MODES,
    WINDOW_TYPE,
};
use super::types::{
    FieldKind::{Choice, Panel, Text, Toggle},
    FieldSection::Performance,
    FieldSpec,
    Label::{Key, Verbatim},
    Need, PanelKind, TextKind, game, game_only,
};

pub(super) const FIELDS: &[FieldSpec] = &[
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
    .tooltip("settings.field.use_game_mode.tip")
    .keywords(&["gamemode", "feral", "performance", "cpu governor"])
    .needs(&[Need::GameMode]),
    game(
        "showMangohud",
        "settings.field.show_mangohud.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .tooltip("settings.field.show_mangohud.tip")
    .keywords(&["mangohud", "overlay", "fps", "hud"]),
    game(
        "iroriMangohudHidden",
        "settings.field.mangohud_hidden.label",
        Performance,
        "settings.group.system",
        Toggle,
    )
    .tooltip("settings.field.mangohud_hidden.help")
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
    .tooltip("settings.field.replay_codec.help")
    .keywords(&["replay", "clip", "codec", "h264", "hevc", "av1", "encoder"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.resolution",
        "settings.field.replay_resolution.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_RESOLUTION),
    )
    .tooltip("settings.field.replay_resolution.help")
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
    .tooltip("settings.field.replay_monitor.help")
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
        "iroriReplay.storage",
        "settings.field.replay_storage.label",
        Performance,
        "settings.group.replay_buffer",
        Choice(REPLAY_STORAGE),
    )
    .tooltip("settings.field.replay_storage.tip")
    .keywords(&["replay", "clip", "storage", "ram", "disk", "memory"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.hdr",
        "settings.field.replay_hdr.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .tooltip("settings.field.replay_hdr.tip")
    .keywords(&["replay", "clip", "hdr", "10bit", "hevc", "av1"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.cursor",
        "settings.field.replay_cursor.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .tooltip("settings.field.replay_cursor.tip")
    .keywords(&["replay", "clip", "cursor", "mouse", "pointer"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.restart",
        "settings.field.replay_restart.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .tooltip("settings.field.replay_restart.help")
    .keywords(&["replay", "clip", "restart", "crash", "recorder"])
    .requires(NEEDS_REPLAY),
    game(
        "iroriReplay.journal",
        "settings.field.replay_journal.label",
        Performance,
        "settings.group.replay_buffer",
        Toggle,
    )
    .tooltip("settings.field.replay_journal.help")
    .keywords(&["replay", "clip", "journal", "note", "diary"])
    .requires(NEEDS_REPLAY),
    game(
        "enableDXVKFpsLimit",
        "settings.field.enable_dxvk_fps_limit.label",
        Performance,
        "settings.group.frame_rate",
        Toggle,
    )
    .tooltip("settings.field.enable_dxvk_fps_limit.tip")
    .keywords(&[
        "fps",
        "limit",
        "cap",
        "dxvk",
        "frame rate",
        "mangohud",
        "gamescope",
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
    .placeholder(Verbatim("FPS"))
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
    .tooltip("settings.field.fps_limiter.help")
    .keywords(&["fps", "limit", "limiter", "gamescope", "mangohud", "dxvk"])
    .requires(NEEDS_FPS_LIMIT),
    game(
        "iroriFpsLimitMethod",
        "settings.hud.fps_limit_method.pacing",
        Performance,
        "settings.group.frame_rate",
        Choice(FPS_LIMIT_METHOD),
    )
    .tooltip("settings.hud.fps_limit_method.help")
    .keywords(&[
        "fps", "limit", "pacing", "late", "early", "latency", "mangohud",
    ])
    .requires(NEEDS_FPS_LIMIT),
    game(
        "iroriVsync",
        "settings.hud.vsync.label",
        Performance,
        "settings.group.frame_rate",
        Choice(VSYNC_MODES),
    )
    .tooltip("settings.hud.vsync.help")
    .keywords(&[
        "vsync",
        "sync",
        "tearing",
        "mailbox",
        "adaptive",
        "vertical sync",
    ]),
    game(
        "gamescope.iroriEnabled",
        "settings.field.gamescope_enabled.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enabled.tip")
    .keywords(&["gamescope", "compositor", "presenter", "window"]),
    game(
        "gamescope.enableUpscaling",
        "settings.field.gamescope_enable_upscaling.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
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
    .requires(NEEDS_GAMESCOPE),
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
    .tooltip("settings.field.gamescope_enable_hdr.help")
    .keywords(&["gamescope", "hdr", "high dynamic range", "hdr-enabled"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.enableAdaptiveSync",
        "settings.field.gamescope_adaptive_sync.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_adaptive_sync.tip")
    .keywords(&["gamescope", "vrr", "adaptive sync", "freesync", "gsync"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.sharpness",
        "settings.field.gamescope_sharpness.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Digits { max_len: 2 }),
    )
    .tooltip("settings.field.gamescope_sharpness.tip")
    .placeholder(Verbatim("5"))
    .keywords(&["gamescope", "sharpness", "fsr", "nis", "sharpening"])
    .requires(NEEDS_UPSCALING),
    game(
        "gamescope.preferOutput",
        "settings.field.gamescope_prefer_output.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.gamescope_prefer_output.tip")
    .placeholder(Verbatim("DP-1"))
    .keywords(&["gamescope", "display", "monitor", "output", "prefer-output"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.exposeWayland",
        "settings.field.gamescope_expose_wayland.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_expose_wayland.tip")
    .keywords(&["gamescope", "wayland", "expose-wayland"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.steamIntegration",
        "settings.field.gamescope_steam_integration.label",
        Performance,
        "settings.group.gamescope",
        Toggle,
    )
    .tooltip("settings.field.gamescope_steam_integration.tip")
    .keywords(&["gamescope", "steam", "overlay", "integration"])
    .requires(NEEDS_GAMESCOPE),
    game(
        "gamescope.additionalOptions",
        "settings.field.gamescope_additional_options.label",
        Performance,
        "settings.group.gamescope",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.gamescope_additional_options.tip")
    .placeholder(Verbatim("--immediate-flips"))
    .keywords(&["gamescope", "options", "arguments"])
    .requires(NEEDS_GAMESCOPE),
];
