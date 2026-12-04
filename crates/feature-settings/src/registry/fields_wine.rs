use super::options::{NEEDS_DXVK, NEEDS_VKD3D};
use super::types::{
    CustomKind,
    FieldKind::{Custom, Panel, Text, Toggle},
    FieldSection::Wine,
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
        "iroriPrefixProfile",
        "settings.field.prefix_profile.label",
        Wine,
        "settings.group.compatibility_layer",
        Custom(CustomKind::PrefixProfile),
    )
    .help("settings.field.prefix_profile.help")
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
    .tag(Verbatim("Proton"))
    .help("settings.field.disable_umu.help")
    .tooltip("settings.field.disable_umu.tip")
    .keywords(&["umu", "proton"]),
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
];
