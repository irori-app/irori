use super::options::{NEEDS_DXMT, NEEDS_DXVK, NEEDS_VKD3D};
use super::types::{
    CustomKind,
    FieldKind::{self, Custom, Panel, Text, Toggle},
    FieldSection::Wine,
    FieldSpec,
    Label::{Key, Verbatim},
    PanelKind, TextKind, game, game_only,
};
use irori_runtime::DxTool;

const G_COMPAT: &str = "settings.group.compatibility_layer";
const G_SYNC: &str = "settings.group.wine_sync";
const G_DISP: &str = "settings.group.display";
const G_GFX: &str = "settings.group.graphics_translation";
const G_AC: &str = "settings.group.anti_cheat";
const G_ADV: &str = "settings.page.advanced";

const fn wine(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game(p, l, Wine, g, k)
}

const fn wine_game(p: &'static str, l: &'static str, g: &'static str, k: FieldKind) -> FieldSpec {
    game_only(p, l, Wine, g, k)
}

pub(super) const FIELDS: &[FieldSpec] = &[
    // ---- Wine & Proton (core runtime & prefix) ----
    wine(
        "wineVersion",
        "settings.field.wine_version.label",
        G_COMPAT,
        Custom(CustomKind::WineVersion),
    )
    .tooltip("settings.field.wine_version.tip")
    .keywords(&["wine", "proton", "ge", "version", "runner"]),
    wine(
        "winePrefix",
        "settings.field.wine_prefix.label",
        G_COMPAT,
        Text(TextKind::Directory),
    )
    .tooltip("settings.field.wine_prefix.tip")
    .placeholder(Key("settings.field.wine_prefix.placeholder"))
    .keywords(&["prefix", "wineprefix", "path", "bottle"]),
    wine(
        "iroriPrefixProfile",
        "settings.field.prefix_profile.label",
        G_COMPAT,
        Custom(CustomKind::PrefixProfile),
    )
    .tooltip("settings.field.prefix_profile.tip")
    .keywords(&[
        "prefix",
        "profile",
        "winetricks",
        "gaming",
        "preset",
        "vcrun",
        "d3dx9",
        "d3dcompiler",
        "xact",
        "corefonts",
        "runtimes",
        "redistributables",
    ]),
    wine(
        "wineCrossoverBottle",
        "settings.field.wine_crossover_bottle.label",
        G_COMPAT,
        Text(TextKind::Plain),
    )
    .tooltip("settings.field.wine_crossover_bottle.tip")
    .keywords(&["crossover", "bottle", "prefix", "mac"]),
    wine(
        "enableEsync",
        "settings.field.enable_esync.label",
        G_SYNC,
        Toggle,
    )
    .tooltip("settings.field.enable_esync.tip")
    .keywords(&["esync", "eventfd", "sync", "performance"]),
    wine(
        "enableFsync",
        "settings.field.enable_fsync.label",
        G_SYNC,
        Toggle,
    )
    .tooltip("settings.field.enable_fsync.tip")
    .keywords(&["fsync", "futex", "sync", "performance"]),
    wine("iroriNtsync", "settings.field.ntsync.label", G_SYNC, Toggle)
        .tooltip("settings.field.ntsync.tip")
        .keywords(&["ntsync", "kernel", "sync", "performance"]),
    wine(
        "enableMsync",
        "settings.field.enable_msync.label",
        G_SYNC,
        Toggle,
    )
    .tooltip("settings.field.enable_msync.tip")
    .tag(Verbatim("macOS"))
    .keywords(&["msync", "sync", "mac"]),
    wine(
        "iroriRetinaMode",
        "settings.field.retina_mode.label",
        G_DISP,
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .tooltip("settings.field.retina_mode.tip")
    .keywords(&["retina", "hidpi", "resolution", "scaling", "mac"]),
    wine(
        "iroriMetalFxDlss",
        "settings.field.metal_fx_dlss.label",
        G_DISP,
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .tooltip("settings.field.metal_fx_dlss.help")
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
    wine(
        "autoInstallDxvk",
        "settings.field.auto_install_dxvk.label",
        G_GFX,
        Toggle,
    )
    .tooltip("settings.field.auto_install_dxvk.tip")
    .keywords(&["dxvk", "directx", "d3d11", "vulkan"]),
    wine(
        "autoInstallVkd3d",
        "settings.field.auto_install_vkd3d.label",
        G_GFX,
        Toggle,
    )
    .tooltip("settings.field.auto_install_vkd3d.tip")
    .keywords(&["vkd3d", "directx 12", "d3d12", "vulkan"])
    .requires(NEEDS_DXVK),
    wine(
        "autoInstallDxvkNvapi",
        "settings.field.auto_install_dxvk_nvapi.label",
        G_GFX,
        Toggle,
    )
    .tooltip("settings.field.auto_install_dxvk_nvapi.tip")
    .keywords(&["nvapi", "dlss", "nvidia"])
    .requires(NEEDS_DXVK),
    wine(
        "iroriDxvkVersion",
        "settings.field.dxvk_version.label",
        G_GFX,
        Custom(CustomKind::ToolVersion(DxTool::Dxvk)),
    )
    .tooltip("settings.field.dxvk_version.tip")
    .keywords(&["dxvk", "version", "release"])
    .requires(NEEDS_DXVK),
    wine(
        "iroriVkd3dVersion",
        "settings.field.vkd3d_version.label",
        G_GFX,
        Custom(CustomKind::ToolVersion(DxTool::Vkd3d)),
    )
    .tooltip("settings.field.vkd3d_version.tip")
    .keywords(&["vkd3d", "version", "release"])
    .requires(NEEDS_VKD3D),
    wine(
        "iroriDescriptorHeap",
        "settings.field.descriptor_heap.label",
        G_GFX,
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .tooltip("settings.field.descriptor_heap.tip")
    .keywords(&[
        "descriptor heap",
        "descriptor_heap",
        "vkd3d_config",
        "proton_vkd3d_heap",
        "d3d12",
    ]),
    wine(
        "iroriCncDdraw",
        "settings.field.cnc_ddraw.label",
        G_GFX,
        Toggle,
    )
    .tooltip("settings.field.cnc_ddraw.tip")
    .keywords(&[
        "cnc-ddraw",
        "ddraw",
        "directdraw",
        "classic",
        "retro",
        "2d",
        "opengl",
        "gdi",
    ]),
    wine(
        "preferSystemLibs",
        "settings.field.prefer_system_libs.label",
        G_GFX,
        Toggle,
    )
    .tooltip("settings.field.prefer_system_libs.tip")
    .keywords(&["libraries", "ld_library_path", "system"]),
    wine(
        "iroriUseDxmt",
        "settings.field.use_dxmt.label",
        G_GFX,
        Toggle,
    )
    .tag(Verbatim("macOS"))
    .tooltip("settings.field.use_dxmt.tip")
    .keywords(&["dxmt", "d3d10", "d3d11", "metal", "winemetal", "sikarugir"]),
    wine(
        "iroriDxmtVersion",
        "settings.field.dxmt_version.label",
        G_GFX,
        Custom(CustomKind::DxmtVersion),
    )
    .tag(Verbatim("macOS"))
    .tooltip("settings.field.dxmt_version.tip")
    .keywords(&["dxmt", "version", "release", "metal", "mac"])
    .requires(NEEDS_DXMT),
    wine(
        "eacRuntime",
        "settings.field.eac_runtime.label",
        G_AC,
        Toggle,
    )
    .tooltip("settings.field.eac_runtime.tip")
    .keywords(&["eac", "easyanticheat", "anticheat", "runtime"]),
    wine(
        "battlEyeRuntime",
        "settings.field.battleye_runtime.label",
        G_AC,
        Toggle,
    )
    .tooltip("settings.field.battleye_runtime.tip")
    .keywords(&["battleye", "anticheat", "runtime"]),
    // ---- Wine & Proton (advanced / troubleshooting disclosure) ----
    wine(
        "disableUMU",
        "settings.field.disable_umu.label",
        G_ADV,
        Toggle,
    )
    .inverted()
    .tooltip("settings.field.disable_umu.tip")
    .keywords(&["umu", "proton", "protonfixes", "fixes"]),
    wine_game(
        "iroriUmuId",
        "settings.field.umu_id.label",
        G_ADV,
        Text(TextKind::Plain),
    )
    .tag(Verbatim("umu"))
    .tooltip("settings.field.umu_id.tip")
    .placeholder(Verbatim("umu-1091500"))
    .keywords(&["umu", "gameid", "protonfixes", "proton", "fixes"]),
    wine_game(
        "panel.umu",
        "settings.field.panel_umu.label",
        G_ADV,
        Panel(PanelKind::Umu),
    )
    .tooltip("settings.field.panel_umu.tip")
    .keywords(&["umu", "gameid", "protonfixes", "database"]),
    wine(
        "iroriDllOverrides",
        "settings.field.dll_overrides.label",
        G_ADV,
        Custom(CustomKind::DllOverrides),
    )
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
    wine(
        "iroriAutoProxyDlls",
        "settings.field.auto_proxy_dlls.label",
        G_ADV,
        Toggle,
    )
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
    wine(
        "iroriProtonPreferSdl",
        "settings.field.proton_prefer_sdl.label",
        G_ADV,
        Toggle,
    )
    .tag(Verbatim("Proton"))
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
    wine(
        "enableWoW64",
        "settings.field.enable_wow64.label",
        G_ADV,
        Toggle,
    )
    .tag(Key("settings.tag.experimental"))
    .tooltip("settings.field.enable_wow64.tip")
    .keywords(&["wow64", "32-bit", "multilib"]),
    wine_game("iroriNoWine", "settings.field.no_wine.label", G_ADV, Toggle)
        .tooltip("settings.field.no_wine.help")
        .keywords(&["wine", "proton", "native", "openjk", "port", "replacement"]),
];
