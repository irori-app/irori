use super::options::{
    LSFG_FLOW_SCALE, LSFG_LAYER, LSFG_MULTIPLIER, NEEDS_FSR, NEEDS_LSFG, NEEDS_NVAPI,
    NEEDS_WAYLAND, SHARPNESS, WINDOWS_GPU,
};
use super::types::{
    Condition, CustomKind,
    FieldKind::{Choice, Custom, Text, Toggle},
    FieldSection::{Gpu, Launch},
    FieldSpec,
    Label::{Key, Verbatim},
    Need, TextKind, game, game_only, when,
};

const NEEDS_DLSS_UPGRADE: &[Condition] = &[when(
    "iroriDlssUpgrade",
    true,
    "settings.requires.dlss_upgrade",
)];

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
    .tooltip("settings.field.enable_wine_wayland.tip")
    .keywords(&["wayland", "xwayland", "display"]),
    game(
        "enableHDR",
        "settings.field.enable_hdr.label",
        Gpu,
        "settings.group.display",
        Toggle,
    )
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
        "iroriNvidiaReflex",
        "settings.field.nvidia_reflex.label",
        Gpu,
        "settings.group.display",
        Toggle,
    )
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
        "iroriGpu",
        "settings.field.gpu.label",
        Gpu,
        "settings.group.graphics_card",
        Custom(CustomKind::GpuCard),
    )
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
    // Windows' own per-program choice, placed under Launch on Windows.
    game(
        "iroriWindowsGpu",
        "settings.field.windows_gpu.label",
        Launch,
        "settings.group.graphics_card",
        Choice(WINDOWS_GPU),
    )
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
        Launch,
        "settings.group.graphics_card",
        Custom(CustomKind::HiddenGpu),
    )
    .tooltip("settings.field.hide_gpu.help")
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
        "iroriDlssUpgrade",
        "settings.field.dlss_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .tooltip("settings.field.dlss_upgrade.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["dlss", "proton_dlss_upgrade", "nvidia"])
    .needs(&[Need::NvidiaDriver]),
    game(
        "iroriDlssIndicator",
        "settings.field.dlss_indicator.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
    .tooltip("settings.field.dlss_indicator.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["dlss", "proton_dlss_indicator", "overlay"])
    .needs(&[Need::NvidiaDriver])
    .requires(NEEDS_DLSS_UPGRADE),
    game(
        "iroriFsr4Upgrade",
        "settings.field.fsr4_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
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
    .tooltip("settings.field.xess_upgrade.tip")
    .tag(Verbatim("Proton"))
    .keywords(&["xess", "proton_xess_upgrade", "intel"]),
    game(
        "iroriShaderCacheSize",
        "settings.field.shader_cache_size.label",
        Gpu,
        "settings.group.system",
        Text(TextKind::Number { min: 0, max: 1024 }),
    )
    .tooltip("settings.field.shader_cache_size.tip")
    .keywords(&["shader", "cache", "stutter", "nvidia", "mesa", "gl"]),
];
