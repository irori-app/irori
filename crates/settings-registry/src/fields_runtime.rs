use super::options::{
    FPS_LIMIT_METHOD, FPS_LIMITER, NEEDS_FPS_LIMIT, NEEDS_GAMESCOPE, NEEDS_GAMESCOPE_FRAME_GEN,
    NEEDS_LIMITER, NEEDS_MANGOHUD, NEEDS_REPLAY, NEEDS_UPSCALING, REPLAY_AUDIO, REPLAY_CAPTURE,
    REPLAY_CODEC, REPLAY_FPS, REPLAY_QUALITY, REPLAY_RESOLUTION, REPLAY_SECONDS, REPLAY_STORAGE,
    UPSCALE_METHOD, VSYNC_MODES, WINDOW_TYPE,
};
use super::types::{
    ChoiceOption,
    FieldKind::{self, Choice, Panel, Text, Toggle},
    FieldSection::Performance,
    FieldSpec,
    Label::{Key, Verbatim},
    Need, PanelKind, TextKind, game, game_only,
};

const G_SYS: &str = "settings.group.system";
const G_REPLAY: &str = "settings.group.replay_buffer";
const G_FPS: &str = "settings.group.frame_rate";
const G_GS: &str = "settings.group.gamescope";

const fn perf(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game(p, l, Performance, g, k)
}

const fn replay(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    perf(p, l, G_REPLAY, k).requires(NEEDS_REPLAY)
}

const fn gs(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    perf(p, l, G_GS, k).requires(NEEDS_GAMESCOPE)
}

const fn gs_digits(
    p: &'static str,
    l: &'static str,
    max_len: usize,
    ph: &'static str,
) -> FieldSpec {
    gs(p, l, Text(TextKind::Digits { max_len })).placeholder(Verbatim(ph))
}

const fn fps_choice(p: &'static str, l: &'static str, opts: &'static [ChoiceOption]) -> FieldSpec {
    perf(p, l, G_FPS, Choice(opts)).requires(NEEDS_FPS_LIMIT)
}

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
    perf(
        "useGameMode",
        "settings.field.use_game_mode.label",
        G_SYS,
        Toggle,
    )
    .tooltip("settings.field.use_game_mode.tip")
    .keywords(&["gamemode", "feral", "performance", "cpu governor"])
    .needs(&[Need::GameMode]),
    perf(
        "showMangohud",
        "settings.field.show_mangohud.label",
        G_SYS,
        Toggle,
    )
    .tooltip("settings.field.show_mangohud.tip")
    .keywords(&["mangohud", "overlay", "fps", "hud"]),
    perf(
        "iroriMangohudHidden",
        "settings.field.mangohud_hidden.label",
        G_SYS,
        Toggle,
    )
    .tooltip("settings.field.mangohud_hidden.help")
    .keywords(&["mangohud", "hidden", "overlay", "no_display", "hud"])
    .requires(NEEDS_MANGOHUD),
    perf("showFps", "settings.field.show_fps.label", G_SYS, Toggle)
        .tooltip("settings.field.show_fps.tip")
        .keywords(&["fps", "hud", "dxvk", "counter"]),
    perf(
        "iroriReplay.enabled",
        "settings.field.replay_enabled.label",
        G_REPLAY,
        Toggle,
    )
    .tooltip("settings.field.replay_enabled.tip")
    .keywords(&["replay", "clip", "record", "video", "instant replay"]),
    perf(
        "panel.replay",
        "settings.field.panel_replay.label",
        G_REPLAY,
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
    replay(
        "iroriReplay.seconds",
        "settings.field.replay_seconds.label",
        Choice(REPLAY_SECONDS),
    )
    .tooltip("settings.field.replay_seconds.tip")
    .keywords(&["replay", "clip", "length", "duration", "seconds"]),
    replay(
        "iroriReplay.quality",
        "settings.field.replay_quality.label",
        Choice(REPLAY_QUALITY),
    )
    .tooltip("settings.field.replay_quality.tip")
    .keywords(&["replay", "clip", "quality", "bitrate"]),
    replay(
        "iroriReplay.audio",
        "settings.field.replay_audio.label",
        Choice(REPLAY_AUDIO),
    )
    .tooltip("settings.field.replay_audio.tip")
    .keywords(&["replay", "clip", "audio", "sound", "microphone"]),
    replay(
        "iroriReplay.capture",
        "settings.field.replay_capture.label",
        Choice(REPLAY_CAPTURE),
    )
    .tooltip("settings.field.replay_capture.tip")
    .keywords(&["replay", "clip", "monitor", "screen", "portal", "wayland"]),
    replay(
        "iroriReplay.folder",
        "settings.field.replay_folder.label",
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.replay_folder.tip")
    .placeholder(Key("settings.field.replay_folder.placeholder"))
    .keywords(&["replay", "clip", "folder", "videos", "output"]),
    replay(
        "iroriReplay.fps",
        "settings.field.replay_fps.label",
        Choice(REPLAY_FPS),
    )
    .keywords(&["replay", "clip", "fps", "frame rate", "framerate"]),
    replay(
        "iroriReplay.codec",
        "settings.field.replay_codec.label",
        Choice(REPLAY_CODEC),
    )
    .tooltip("settings.field.replay_codec.help")
    .keywords(&["replay", "clip", "codec", "h264", "hevc", "av1", "encoder"]),
    replay(
        "iroriReplay.resolution",
        "settings.field.replay_resolution.label",
        Choice(REPLAY_RESOLUTION),
    )
    .tooltip("settings.field.replay_resolution.help")
    .keywords(&["replay", "clip", "resolution", "size", "1080p", "scale"]),
    replay(
        "iroriReplay.monitor",
        "settings.field.replay_monitor.label",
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
    ]),
    replay(
        "iroriReplay.storage",
        "settings.field.replay_storage.label",
        Choice(REPLAY_STORAGE),
    )
    .tooltip("settings.field.replay_storage.tip")
    .keywords(&["replay", "clip", "storage", "ram", "disk", "memory"]),
    replay("iroriReplay.hdr", "settings.field.replay_hdr.label", Toggle)
        .tooltip("settings.field.replay_hdr.tip")
        .keywords(&["replay", "clip", "hdr", "10bit", "hevc", "av1"]),
    replay(
        "iroriReplay.cursor",
        "settings.field.replay_cursor.label",
        Toggle,
    )
    .tooltip("settings.field.replay_cursor.tip")
    .keywords(&["replay", "clip", "cursor", "mouse", "pointer"]),
    replay(
        "iroriReplay.restart",
        "settings.field.replay_restart.label",
        Toggle,
    )
    .tooltip("settings.field.replay_restart.help")
    .keywords(&["replay", "clip", "restart", "crash", "recorder"]),
    replay(
        "iroriReplay.journal",
        "settings.field.replay_journal.label",
        Toggle,
    )
    .tooltip("settings.field.replay_journal.help")
    .keywords(&["replay", "clip", "journal", "note", "diary"]),
    perf(
        "enableDXVKFpsLimit",
        "settings.field.enable_dxvk_fps_limit.label",
        G_FPS,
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
    perf(
        "DXVKFpsCap",
        "settings.field.dxvk_fps_cap.label",
        G_FPS,
        Text(TextKind::Digits { max_len: 4 }),
    )
    .tooltip("settings.field.dxvk_fps_cap.tip")
    .placeholder(Verbatim("FPS"))
    .keywords(&["fps", "limit", "cap"])
    .requires(NEEDS_FPS_LIMIT),
    // Linux only (`supported_on_host`): DXVK is the only limiter elsewhere.
    fps_choice(
        "iroriFpsLimiter",
        "settings.field.fps_limiter.label",
        FPS_LIMITER,
    )
    .tooltip("settings.field.fps_limiter.help")
    .keywords(&["fps", "limit", "limiter", "gamescope", "mangohud", "dxvk"]),
    fps_choice(
        "iroriFpsLimitMethod",
        "settings.hud.fps_limit_method.pacing",
        FPS_LIMIT_METHOD,
    )
    .tooltip("settings.hud.fps_limit_method.help")
    .keywords(&[
        "fps", "limit", "pacing", "late", "early", "latency", "mangohud",
    ]),
    perf(
        "iroriVsync",
        "settings.hud.vsync.label",
        G_FPS,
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
    perf(
        "gamescope.iroriEnabled",
        "settings.field.gamescope_enabled.label",
        G_GS,
        Toggle,
    )
    .tooltip("settings.field.gamescope_enabled.tip")
    .keywords(&["gamescope", "compositor", "presenter", "window"]),
    gs(
        "gamescope.enableUpscaling",
        "settings.field.gamescope_enable_upscaling.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_upscaling.tip")
    .keywords(&["gamescope", "upscale", "resolution"]),
    perf(
        "gamescope.upscaleMethod",
        "settings.field.gamescope_upscale_method.label",
        G_GS,
        Choice(UPSCALE_METHOD),
    )
    .tooltip("settings.field.gamescope_upscale_method.tip")
    .keywords(&["gamescope", "fsr", "nis", "sgsr", "integer"])
    .requires(NEEDS_UPSCALING),
    gs(
        "gamescope.windowType",
        "settings.field.gamescope_window_type.label",
        Choice(WINDOW_TYPE),
    )
    .tooltip("settings.field.gamescope_window_type.tip")
    .keywords(&["gamescope", "fullscreen", "borderless", "windowed"]),
    gs_digits(
        "gamescope.gameWidth",
        "settings.field.gamescope_game_width.label",
        5,
        "1280",
    )
    .tooltip("settings.field.gamescope_game_width.tip")
    .keywords(&["gamescope", "resolution", "width"]),
    gs_digits(
        "gamescope.gameHeight",
        "settings.field.gamescope_game_height.label",
        5,
        "720",
    )
    .tooltip("settings.field.gamescope_game_height.tip")
    .keywords(&["gamescope", "resolution", "height"]),
    gs_digits(
        "gamescope.upscaleWidth",
        "settings.field.gamescope_upscale_width.label",
        5,
        "2560",
    )
    .tooltip("settings.field.gamescope_upscale_width.tip")
    .keywords(&["gamescope", "resolution", "width"]),
    gs_digits(
        "gamescope.upscaleHeight",
        "settings.field.gamescope_upscale_height.label",
        5,
        "1440",
    )
    .tooltip("settings.field.gamescope_upscale_height.tip")
    .keywords(&["gamescope", "resolution", "height"]),
    gs(
        "gamescope.enableLimiter",
        "settings.field.gamescope_enable_limiter.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_limiter.tip")
    .keywords(&["gamescope", "fps", "limit"]),
    perf(
        "gamescope.fpsLimiter",
        "settings.field.gamescope_fps_limiter.label",
        G_GS,
        Text(TextKind::Digits { max_len: 3 }),
    )
    .tooltip("settings.field.gamescope_fps_limiter.tip")
    .placeholder(Verbatim("60"))
    .keywords(&["gamescope", "fps", "limit"])
    .requires(NEEDS_LIMITER),
    gs_digits(
        "gamescope.fpsLimiterNoFocus",
        "settings.field.gamescope_fps_limiter_no_focus.label",
        3,
        "30",
    )
    .tooltip("settings.field.gamescope_fps_limiter_no_focus.tip")
    .keywords(&["gamescope", "fps", "limit", "focus", "background"]),
    gs(
        "gamescope.enableForceGrabCursor",
        "settings.field.gamescope_enable_force_grab_cursor.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_force_grab_cursor.tip")
    .keywords(&["gamescope", "cursor", "mouse", "grab"]),
    gs(
        "gamescope.enableHdr",
        "settings.field.gamescope_enable_hdr.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_enable_hdr.help")
    .keywords(&["gamescope", "hdr", "high dynamic range", "hdr-enabled"]),
    gs(
        "gamescope.enableAdaptiveSync",
        "settings.field.gamescope_adaptive_sync.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_adaptive_sync.tip")
    .keywords(&["gamescope", "vrr", "adaptive sync", "freesync", "gsync"]),
    gs_digits(
        "gamescope.iroriRefreshRate",
        "settings.field.gamescope_refresh_rate.label",
        3,
        "120",
    )
    .tooltip("settings.field.gamescope_refresh_rate.tip")
    .keywords(&["gamescope", "refresh", "rate", "hz", "display"]),
    gs(
        "gamescope.iroriFrameGen",
        "settings.field.gamescope_frame_gen.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_frame_gen.tip")
    .keywords(&[
        "gamescope",
        "anatase",
        "frame",
        "generation",
        "2x",
        "interpolation",
    ]),
    perf(
        "gamescope.iroriFrameGenQuality",
        "settings.field.gamescope_frame_gen_quality.label",
        G_GS,
        Text(TextKind::Digits { max_len: 2 }),
    )
    .tooltip("settings.field.gamescope_frame_gen_quality.tip")
    .placeholder(Verbatim("8"))
    .keywords(&[
        "gamescope",
        "anatase",
        "frame",
        "generation",
        "quality",
        "flow",
        "scale",
    ])
    .requires(NEEDS_GAMESCOPE_FRAME_GEN),
    perf(
        "gamescope.sharpness",
        "settings.field.gamescope_sharpness.label",
        G_GS,
        Text(TextKind::Digits { max_len: 2 }),
    )
    .tooltip("settings.field.gamescope_sharpness.tip")
    .placeholder(Verbatim("5"))
    .keywords(&["gamescope", "sharpness", "fsr", "nis", "sharpening"])
    .requires(NEEDS_UPSCALING),
    gs(
        "gamescope.preferOutput",
        "settings.field.gamescope_prefer_output.label",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.gamescope_prefer_output.tip")
    .placeholder(Verbatim("DP-1"))
    .keywords(&["gamescope", "display", "monitor", "output", "prefer-output"]),
    gs(
        "gamescope.exposeWayland",
        "settings.field.gamescope_expose_wayland.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_expose_wayland.tip")
    .keywords(&["gamescope", "wayland", "expose-wayland"]),
    gs(
        "gamescope.steamIntegration",
        "settings.field.gamescope_steam_integration.label",
        Toggle,
    )
    .tooltip("settings.field.gamescope_steam_integration.tip")
    .keywords(&["gamescope", "steam", "overlay", "integration"]),
    gs(
        "gamescope.additionalOptions",
        "settings.field.gamescope_additional_options.label",
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.gamescope_additional_options.tip")
    .placeholder(Verbatim("--immediate-flips"))
    .keywords(&["gamescope", "options", "arguments"]),
];
