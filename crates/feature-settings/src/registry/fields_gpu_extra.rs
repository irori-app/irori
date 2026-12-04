//! GPU upscaler overrides and shader cache settings (tail of the GPU section).

use super::types::{
    FieldKind::{Text, Toggle},
    FieldSection::Gpu,
    FieldSpec,
    Label::Verbatim,
    TextKind, game,
};

pub(super) const FIELDS: &[FieldSpec] = &[
    game(
        "iroriDlssUpgrade",
        "settings.field.dlss_upgrade.label",
        Gpu,
        "settings.group.upscalers",
        Toggle,
    )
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
        "settings.group.shader_cache",
        Text(TextKind::Number { min: 0, max: 1024 }),
    )
    .help("settings.field.shader_cache_size.help")
    .tooltip("settings.field.shader_cache_size.tip")
    .keywords(&["shader", "cache", "stutter", "nvidia", "mesa", "gl"]),
];
