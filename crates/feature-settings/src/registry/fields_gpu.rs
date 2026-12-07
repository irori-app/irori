use super::options::{
    LSFG_FLOW_SCALE, LSFG_LAYER, LSFG_MULTIPLIER, NEEDS_FSR, NEEDS_LSFG, NEEDS_NVAPI,
    NEEDS_WAYLAND, SHARPNESS, WINDOWS_GPU,
};
use super::types::{
    CustomKind,
    FieldKind::{Choice, Custom, Text, Toggle},
    FieldSection::Gpu,
    FieldSpec,
    Label::{Key, Verbatim},
    Need, TextKind, game, game_only,
};

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- GPU ----
    game(
        "enableWineWayland",
        "settings.field.enable_wine_wayland.label",
        Gpu,
        "settings.group.display",
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .help("settings.field.enable_wine_wayland.help")
    .tooltip("settings.field.enable_wine_wayland.tip")
    .keywords(&["wayland", "xwayland", "display"]),
    game(
        "enableHDR",
        "settings.field.enable_hdr.label",
        Gpu,
        "settings.group.display",
        Toggle,
    )
    .help("settings.field.enable_hdr.help")
    .tooltip("settings.field.enable_hdr.tip")
    .keywords(&["hdr", "high dynamic range", "wayland"])
    .requires(NEEDS_WAYLAND),
    game(
        "enableFSR",
        "settings.field.enable_fsr.label",
        Gpu,
        "settings.group.display",
        Toggle,
    )
    .help("settings.field.enable_fsr.help")
    .tooltip("settings.field.enable_fsr.tip")
    .keywords(&["fsr", "upscale", "amd", "fidelityfx"]),
    game(
        "maxSharpness",
        "settings.field.max_sharpness.label",
        Gpu,
        "settings.group.display",
        Choice(SHARPNESS),
    )
    .tooltip("settings.field.max_sharpness.tip")
    .keywords(&["fsr", "sharpness", "strength"])
    .requires(NEEDS_FSR),
    game(
        "iroriGpu",
        "settings.field.gpu.label",
        Gpu,
        "settings.group.graphics_card",
        Custom(CustomKind::GpuCard),
    )
    .help("settings.field.gpu.help")
    .tooltip("settings.field.gpu.tip")
    .keywords(&[
        "gpu",
        "graphics card",
        "dri_prime",
        "mesa_vk_device_select",
        "prime",
        "multi gpu",
        "integrated",
        "discrete",
    ])
    .needs(&[Need::LinuxGpu, Need::SeveralGpus]),
    // Windows' own per-program choice, in place of `iroriGpu` there.
    game(
        "iroriWindowsGpu",
        "settings.field.windows_gpu.label",
        Gpu,
        "settings.group.graphics_card",
        Choice(WINDOWS_GPU),
    )
    .help("settings.field.windows_gpu.help")
    .tooltip("settings.field.windows_gpu.tip")
    .keywords(&[
        "gpu",
        "graphics card",
        "graphics preference",
        "high performance",
        "power saving",
        "integrated",
        "discrete",
        "UserGpuPreferences",
    ]),
    // Windows has no per-program way to hide a card: it is disabled for the
    // session (`irori_services::gpu_hide`), one game at a time.
    game_only(
        "iroriHideGpu",
        "settings.field.hide_gpu.label",
        Gpu,
        "settings.group.graphics_card",
        Custom(CustomKind::HiddenGpu),
    )
    .help("settings.field.hide_gpu.help")
    .keywords(&[
        "gpu",
        "graphics card",
        "hide",
        "disable",
        "device manager",
        "integrated",
        "discrete",
        "wrong gpu",
    ]),
    game(
        "nvidiaPrime",
        "settings.field.nvidia_prime.label",
        Gpu,
        "settings.group.graphics_card",
        Toggle,
    )
    .help("settings.field.nvidia_prime.help")
    .tooltip("settings.field.nvidia_prime.tip")
    .keywords(&["prime", "optimus", "dgpu", "nvidia", "hybrid"])
    .needs(&[Need::SeveralGpus, Need::NoChosenGpu]),
    game(
        "iroriSmoothMotion",
        "settings.field.smooth_motion.label",
        Gpu,
        "settings.group.frame_generation",
        Toggle,
    )
    .tag(Verbatim("NVIDIA"))
    .help("settings.field.smooth_motion.help")
    .tooltip("settings.field.smooth_motion.tip")
    .keywords(&[
        "smooth motion",
        "frame generation",
        "nvpresent",
        "nvidia",
        "fps",
    ])
    .needs(&[Need::Linux, Need::SmoothMotion]),
    game(
        "iroriLsfg.enabled",
        "settings.field.lsfg_enabled.label",
        Gpu,
        "settings.group.frame_generation",
        Toggle,
    )
    .tag(Verbatim("lsfg-vk · MAKO"))
    .help("settings.field.lsfg_enabled.help")
    .tooltip("settings.field.lsfg_enabled.tip")
    .keywords(&[
        "lossless scaling",
        "lsfg",
        "lsfg-vk",
        "mako",
        "frame generation",
        "fps",
    ])
    .needs(&[Need::Linux, Need::Lsfg]),
    game(
        "iroriLsfg.layer",
        "settings.field.lsfg_layer.label",
        Gpu,
        "settings.group.frame_generation",
        Choice(LSFG_LAYER),
    )
    .help("settings.field.lsfg_layer.help")
    .tooltip("settings.field.lsfg_layer.tip")
    .keywords(&["lsfg-vk", "mako", "frame generation", "layer"])
    .needs(&[Need::Linux, Need::Lsfg])
    .requires(NEEDS_LSFG),
    game(
        "iroriLsfg.multiplier",
        "settings.field.lsfg_multiplier.label",
        Gpu,
        "settings.group.frame_generation",
        Choice(LSFG_MULTIPLIER),
    )
    .help("settings.field.lsfg_multiplier.help")
    .tooltip("settings.field.lsfg_multiplier.tip")
    .keywords(&["lossless scaling", "lsfg", "multiplier", "frame generation"])
    .needs(&[Need::Linux, Need::Lsfg])
    .requires(NEEDS_LSFG),
    game(
        "iroriLsfg.flowScale",
        "settings.field.lsfg_flow_scale.label",
        Gpu,
        "settings.group.frame_generation",
        Choice(LSFG_FLOW_SCALE),
    )
    .help("settings.field.lsfg_flow_scale.help")
    .tooltip("settings.field.lsfg_flow_scale.tip")
    .keywords(&["lossless scaling", "lsfg", "flow scale", "frame generation"])
    .needs(&[Need::Linux, Need::Lsfg])
    .requires(NEEDS_LSFG),
    game(
        "iroriLsfg.performanceMode",
        "settings.field.lsfg_performance_mode.label",
        Gpu,
        "settings.group.frame_generation",
        Toggle,
    )
    .help("settings.field.lsfg_performance_mode.help")
    .tooltip("settings.field.lsfg_performance_mode.tip")
    .keywords(&[
        "lossless scaling",
        "lsfg",
        "performance",
        "frame generation",
    ])
    .needs(&[Need::Linux, Need::Lsfg])
    .requires(NEEDS_LSFG),
    game(
        "iroriNvidiaReflex",
        "settings.field.nvidia_reflex.label",
        Gpu,
        "settings.group.latency",
        Toggle,
    )
    .tag(Verbatim("NVIDIA"))
    .help("settings.field.nvidia_reflex.help")
    .tooltip("settings.field.nvidia_reflex.tip")
    .keywords(&[
        "reflex",
        "latency",
        "dxvk-nvapi",
        "vkreflex",
        "nvidia",
        "input lag",
    ])
    .needs(&[Need::Linux, Need::NvidiaDriver, Need::WindowsGame])
    .requires(NEEDS_NVAPI),
    game(
        "iroriDlssUpgrade",
        "settings.field.dlss_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .help("settings.field.dlss_upgrade.help")
    .tooltip("settings.field.dlss_upgrade.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["dlss", "proton_dlss_upgrade", "nvidia"]),
    game(
        "iroriDlssIndicator",
        "settings.field.dlss_indicator.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .help("settings.field.dlss_indicator.help")
    .tooltip("settings.field.dlss_indicator.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["dlss", "proton_dlss_indicator", "overlay"]),
    game(
        "iroriFsr4Upgrade",
        "settings.field.fsr4_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .help("settings.field.fsr4_upgrade.help")
    .tooltip("settings.field.fsr4_upgrade.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["fsr", "fsr4", "proton_fsr4_upgrade", "amd"]),
    game(
        "iroriXessUpgrade",
        "settings.field.xess_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .help("settings.field.xess_upgrade.help")
    .tooltip("settings.field.xess_upgrade.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["xess", "proton_xess_upgrade", "intel"]),
    game(
        "iroriShaderCacheSize",
        "settings.field.shader_cache_size.label",
        Gpu,
        "settings.group.shader_cache",
        Text(TextKind::Number { min: 0, max: 1024 }),
    )
    .help("settings.field.shader_cache_size.help")
    .tooltip("settings.field.shader_cache_size.tip")
    .keywords(&["shader", "cache", "stutter", "nvidia", "mesa", "gl"]),
];
