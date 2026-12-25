use super::options::{
    LSFG_FLOW_SCALE, LSFG_LAYER, LSFG_MULTIPLIER, NEEDS_FSR, NEEDS_LSFG, NEEDS_NVAPI,
    NEEDS_WAYLAND, SHARPNESS, WINDOWS_GPU, WINE_DPI,
};
use super::types::{
    Condition, CustomKind,
    FieldKind::{self, Choice, Custom, Text, Toggle},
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
const G_DISP: &str = "settings.group.display";
const G_CARD: &str = "settings.group.graphics_card";
const G_FG: &str = "settings.group.frame_generation";
const G_UP: &str = "settings.group.upscalers";
const G_SYS: &str = "settings.group.system";

const fn gpu(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game(p, l, Gpu, g, k)
}

const fn lsfg(p: &'static str, l: &'static str, k: FieldKind) -> FieldSpec {
    gpu(p, l, G_FG, k)
        .needs(&[Need::Linux, Need::Lsfg])
        .requires(NEEDS_LSFG)
}

const fn upscaler(p: &'static str, l: &'static str, tip: &'static str) -> FieldSpec {
    gpu(p, l, G_UP, Toggle).tooltip(tip).tag(Verbatim("Proton"))
}

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- GPU ----
    gpu(
        "enableWineWayland",
        "settings.field.enable_wine_wayland.label",
        G_DISP,
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .tooltip("settings.field.enable_wine_wayland.tip")
    .keywords(&["wayland", "xwayland", "display"]),
    gpu(
        "enableHDR",
        "settings.field.enable_hdr.label",
        G_DISP,
        Toggle,
    )
    .tooltip("settings.field.enable_hdr.tip")
    .keywords(&["hdr", "high dynamic range", "wayland"])
    .requires(NEEDS_WAYLAND),
    gpu(
        "iroriWineDpi",
        "settings.field.wine_dpi.label",
        G_DISP,
        Choice(WINE_DPI),
    )
    .tooltip("settings.field.wine_dpi.tip")
    .keywords(&[
        "dpi",
        "scale",
        "scaling",
        "hidpi",
        "font",
        "text",
        "size",
        "small",
        "tiny",
        "logpixels",
        "winecfg",
        "wayland",
    ]),
    gpu(
        "enableFSR",
        "settings.field.enable_fsr.label",
        G_DISP,
        Toggle,
    )
    .tooltip("settings.field.enable_fsr.tip")
    .keywords(&["fsr", "upscale", "amd", "fidelityfx"]),
    gpu(
        "maxSharpness",
        "settings.field.max_sharpness.label",
        G_DISP,
        Choice(SHARPNESS),
    )
    .tooltip("settings.field.max_sharpness.tip")
    .keywords(&["fsr", "sharpness", "strength"])
    .requires(NEEDS_FSR),
    gpu(
        "iroriNvidiaReflex",
        "settings.field.nvidia_reflex.label",
        G_DISP,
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
    gpu(
        "iroriGpu",
        "settings.field.gpu.label",
        G_CARD,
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
        G_CARD,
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
        G_CARD,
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
    gpu(
        "nvidiaPrime",
        "settings.field.nvidia_prime.label",
        G_CARD,
        Toggle,
    )
    .tooltip("settings.field.nvidia_prime.tip")
    .keywords(&["prime", "optimus", "dgpu", "nvidia", "hybrid"])
    .needs(&[Need::SeveralGpus, Need::NoChosenGpu]),
    gpu(
        "iroriSmoothMotion",
        "settings.field.smooth_motion.label",
        G_FG,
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
    gpu(
        "iroriLsfg.enabled",
        "settings.field.lsfg_enabled.label",
        G_FG,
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
    lsfg(
        "iroriLsfg.layer",
        "settings.field.lsfg_layer.label",
        Choice(LSFG_LAYER),
    )
    .tooltip("settings.field.lsfg_layer.tip")
    .keywords(&["lsfg-vk", "mako", "frame generation", "layer"]),
    lsfg(
        "iroriLsfg.multiplier",
        "settings.field.lsfg_multiplier.label",
        Choice(LSFG_MULTIPLIER),
    )
    .tooltip("settings.field.lsfg_multiplier.tip")
    .keywords(&["lossless scaling", "lsfg", "multiplier", "frame generation"]),
    lsfg(
        "iroriLsfg.flowScale",
        "settings.field.lsfg_flow_scale.label",
        Choice(LSFG_FLOW_SCALE),
    )
    .tooltip("settings.field.lsfg_flow_scale.tip")
    .keywords(&["lossless scaling", "lsfg", "flow scale", "frame generation"]),
    lsfg(
        "iroriLsfg.performanceMode",
        "settings.field.lsfg_performance_mode.label",
        Toggle,
    )
    .tooltip("settings.field.lsfg_performance_mode.tip")
    .keywords(&[
        "lossless scaling",
        "lsfg",
        "performance",
        "frame generation",
    ]),
    upscaler(
        "iroriDlssUpgrade",
        "settings.field.dlss_upgrade.label",
        "settings.field.dlss_upgrade.tip",
    )
    .keywords(&["dlss", "proton_dlss_upgrade", "nvidia"])
    .needs(&[Need::NvidiaDriver]),
    upscaler(
        "iroriDlssIndicator",
        "settings.field.dlss_indicator.label",
        "settings.field.dlss_indicator.tip",
    )
    .keywords(&["dlss", "proton_dlss_indicator", "overlay"])
    .needs(&[Need::NvidiaDriver])
    .requires(NEEDS_DLSS_UPGRADE),
    upscaler(
        "iroriFsr4Upgrade",
        "settings.field.fsr4_upgrade.label",
        "settings.field.fsr4_upgrade.tip",
    )
    .keywords(&["fsr", "fsr4", "proton_fsr4_upgrade", "amd"]),
    upscaler(
        "iroriXessUpgrade",
        "settings.field.xess_upgrade.label",
        "settings.field.xess_upgrade.tip",
    )
    .keywords(&["xess", "proton_xess_upgrade", "intel"]),
    gpu(
        "iroriShaderCacheSize",
        "settings.field.shader_cache_size.label",
        G_SYS,
        Text(TextKind::Number { min: 0, max: 1024 }),
    )
    .tooltip("settings.field.shader_cache_size.tip")
    .keywords(&["shader", "cache", "stutter", "nvidia", "mesa", "gl"]),
];
