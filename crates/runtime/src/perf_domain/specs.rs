//! Pure domain row specifications for boolean toggles, HUD metrics,
//! percentage sliders, and string-slice discrete choices shared between
//! Desktop settings and Big Picture Performance Studio (zero GPUI/i18n).

use irori_settings_schema::{GameSettings, MangoHudProfile};

use super::{
    AFMF_MODES, AFMF_SEARCH, GAMESCOPE_WINDOWS, MAKO_SCALERS, OPTI_DX11_UPSCALERS,
    OPTI_DX12_UPSCALERS, OPTI_FG_INPUTS, OPTI_FG_OUTPUTS, OPTI_LOW_LATENCY, OPTI_PROXY_DLLS,
    mark_custom_preset,
};

/// Stable identifier for a pure [`GameSettings`] boolean toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerfBoolId {
    LsfgPerfMode,
    MakoAdaptive,
    MakoUltraPerf,
    AfmfPacing,
    AfmfHudDetect,
    GamescopeHdr,
    OptiPatcher,
    XessUpgrade,
    OptiMlfgRdna3,
    MesaGlthread,
}

/// Pure domain specification for a [`GameSettings`] boolean toggle.
pub struct BoolRowSpec {
    pub id: PerfBoolId,
    /// Localization key, or literal brand label when [`Self::raw_label`] is true.
    pub label_key: &'static str,
    pub raw_label: bool,
    pub sync_opti: bool,
    pub get: fn(&GameSettings) -> bool,
    pub toggle: fn(&mut GameSettings),
}

const fn bool_spec(
    id: PerfBoolId,
    label_key: &'static str,
    raw_label: bool,
    sync_opti: bool,
    get: fn(&GameSettings) -> bool,
    toggle: fn(&mut GameSettings),
) -> BoolRowSpec {
    BoolRowSpec {
        id,
        label_key,
        raw_label,
        sync_opti,
        get,
        toggle,
    }
}

pub const BOOL_ROW_SPECS: &[BoolRowSpec] = &[
    bool_spec(
        PerfBoolId::LsfgPerfMode,
        "bigpicture.perf.perf_mode",
        false,
        false,
        |g| g.lsfg.performance_mode,
        |g| g.lsfg.performance_mode = !g.lsfg.performance_mode,
    ),
    bool_spec(
        PerfBoolId::MakoAdaptive,
        "bigpicture.perf.adaptive",
        false,
        false,
        |g| g.lsfg.adaptive_mode,
        |g| {
            g.lsfg.adaptive_mode = !g.lsfg.adaptive_mode;
            if g.lsfg.adaptive_mode && g.lsfg.target_fps == 0 {
                g.lsfg.target_fps = 120;
            }
        },
    ),
    bool_spec(
        PerfBoolId::MakoUltraPerf,
        "bigpicture.perf.ultra_perf",
        false,
        false,
        |g| g.lsfg.ultra_performance,
        |g| g.lsfg.ultra_performance = !g.lsfg.ultra_performance,
    ),
    bool_spec(
        PerfBoolId::AfmfPacing,
        "bigpicture.perf.frame_pacing",
        false,
        false,
        |g| g.afmf.frame_pacing,
        |g| g.afmf.frame_pacing = !g.afmf.frame_pacing,
    ),
    bool_spec(
        PerfBoolId::AfmfHudDetect,
        "bigpicture.perf.hud_detect",
        false,
        false,
        |g| g.afmf.hud_detect,
        |g| g.afmf.hud_detect = !g.afmf.hud_detect,
    ),
    bool_spec(
        PerfBoolId::GamescopeHdr,
        "HDR",
        true,
        false,
        |g| g.gamescope.enable_hdr,
        |g| g.gamescope.enable_hdr = !g.gamescope.enable_hdr,
    ),
    bool_spec(
        PerfBoolId::OptiPatcher,
        "bigpicture.perf.opti_patcher",
        false,
        true,
        |g| g.optiscaler.enable_optipatcher,
        |g| g.optiscaler.enable_optipatcher = !g.optiscaler.enable_optipatcher,
    ),
    bool_spec(
        PerfBoolId::XessUpgrade,
        "bigpicture.perf.xess_upgrade",
        false,
        false,
        |g| g.xess_upgrade,
        |g| g.xess_upgrade = !g.xess_upgrade,
    ),
    bool_spec(
        PerfBoolId::OptiMlfgRdna3,
        "bigpicture.perf.opti_mlfg_rdna3",
        false,
        true,
        |g| g.optiscaler.force_mlfg_rdna3,
        |g| g.optiscaler.force_mlfg_rdna3 = !g.optiscaler.force_mlfg_rdna3,
    ),
    bool_spec(
        PerfBoolId::MesaGlthread,
        "bigpicture.perf.mesa_glthread",
        false,
        false,
        |g| g.mesa_glthread,
        |g| g.mesa_glthread = !g.mesa_glthread,
    ),
];

pub fn find_bool_spec(id: PerfBoolId) -> Option<&'static BoolRowSpec> {
    BOOL_ROW_SPECS.iter().find(|s| s.id == id)
}

/// Stable identifier for a HUD metric toggle backed by [`MangoHudProfile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HudMetricId {
    Fps,
    FrametimeGraph,
    Fps1Low,
    Gpu,
    Cpu,
    Ram,
    Battery,
}

/// Pure domain specification for a [`MangoHudProfile`] metric toggle.
pub struct HudMetricRowSpec {
    pub id: HudMetricId,
    pub label_key: &'static str,
    pub raw_label: bool,
    pub get: fn(&MangoHudProfile) -> bool,
    pub toggle: fn(&mut MangoHudProfile),
}

const fn hud_metric_spec(
    id: HudMetricId,
    label_key: &'static str,
    raw_label: bool,
    get: fn(&MangoHudProfile) -> bool,
    toggle: fn(&mut MangoHudProfile),
) -> HudMetricRowSpec {
    HudMetricRowSpec {
        id,
        label_key,
        raw_label,
        get,
        toggle,
    }
}

pub const HUD_METRIC_ROW_SPECS: &[HudMetricRowSpec] = &[
    hud_metric_spec(
        HudMetricId::Fps,
        "bigpicture.perf.metric.fps_counter",
        false,
        |p| p.fps || p.frametime,
        |p| {
            let on = !p.fps;
            p.fps = on;
            if !on {
                p.frametime = false;
                p.frame_timing = false;
            }
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::FrametimeGraph,
        "bigpicture.perf.metric.frametime_graph",
        false,
        |p| p.frame_timing,
        |p| {
            let on = !p.frame_timing;
            p.frame_timing = on;
            p.frametime = on;
            if on {
                p.fps = true;
            }
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::Fps1Low,
        "bigpicture.perf.metric.fps_low",
        false,
        |p| p.fps_1_low,
        |p| {
            p.fps_1_low = !p.fps_1_low;
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::Gpu,
        "bigpicture.perf.metric.gpu",
        false,
        |p| p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram,
        |p| {
            let on = !(p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram);
            p.gpu_stats = on;
            p.gpu_junction_temp = on;
            p.gpu_temp = false;
            p.vram = on;
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::Cpu,
        "bigpicture.perf.metric.cpu",
        false,
        |p| p.cpu_stats || p.cpu_temp,
        |p| {
            let on = !p.cpu_stats;
            p.cpu_stats = on;
            p.cpu_temp = on;
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::Ram,
        "RAM",
        true,
        |p| p.ram,
        |p| {
            p.ram = !p.ram;
            mark_custom_preset(p);
        },
    ),
    hud_metric_spec(
        HudMetricId::Battery,
        "bigpicture.perf.metric.battery",
        false,
        |p| p.device_battery || p.gamepad_battery,
        |p| {
            let on = !(p.device_battery || p.gamepad_battery);
            p.device_battery = on;
            p.gamepad_battery = on;
            mark_custom_preset(p);
        },
    ),
];

pub fn find_hud_metric_spec(id: HudMetricId) -> Option<&'static HudMetricRowSpec> {
    HUD_METRIC_ROW_SPECS.iter().find(|s| s.id == id)
}

/// Stable identifier for a percentage setting (`u8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerfPercentId {
    LsfgFlowScale,
    MakoScalingSharpness,
    VkCas,
    VkFxaa,
    VkSmaa,
    VkDls,
}

/// Pure domain specification for a [`GameSettings`] percentage slider (`u8`).
pub struct PercentRowSpec {
    pub id: PerfPercentId,
    pub label_key: &'static str,
    pub min: u8,
    pub step: i32,
    pub sync_vkbasalt: bool,
    pub get: fn(&GameSettings) -> u8,
    pub set: fn(&mut GameSettings, u8),
}

const fn percent_spec(
    id: PerfPercentId,
    label_key: &'static str,
    min: u8,
    step: i32,
    sync_vkbasalt: bool,
    get: fn(&GameSettings) -> u8,
    set: fn(&mut GameSettings, u8),
) -> PercentRowSpec {
    PercentRowSpec {
        id,
        label_key,
        min,
        step,
        sync_vkbasalt,
        get,
        set,
    }
}

pub const PERCENT_ROW_SPECS: &[PercentRowSpec] = &[
    percent_spec(
        PerfPercentId::LsfgFlowScale,
        "bigpicture.perf.flow_scale",
        25,
        5,
        false,
        |g| {
            if g.lsfg.flow_scale == 0 {
                100
            } else {
                g.lsfg.flow_scale
            }
        },
        |g, v| g.lsfg.flow_scale = v,
    ),
    percent_spec(
        PerfPercentId::MakoScalingSharpness,
        "bigpicture.perf.sharpness",
        0,
        10,
        false,
        |g| g.lsfg.scaling_sharpness,
        |g, v| g.lsfg.scaling_sharpness = v,
    ),
    percent_spec(
        PerfPercentId::VkCas,
        "bigpicture.perf.vk_cas",
        0,
        5,
        true,
        |g| g.vkbasalt.cas,
        |g, v| g.vkbasalt.cas = v,
    ),
    percent_spec(
        PerfPercentId::VkFxaa,
        "bigpicture.perf.vk_fxaa",
        0,
        10,
        true,
        |g| g.vkbasalt.fxaa,
        |g, v| g.vkbasalt.fxaa = v,
    ),
    percent_spec(
        PerfPercentId::VkSmaa,
        "bigpicture.perf.vk_smaa",
        0,
        10,
        true,
        |g| g.vkbasalt.smaa,
        |g, v| g.vkbasalt.smaa = v,
    ),
    percent_spec(
        PerfPercentId::VkDls,
        "bigpicture.perf.vk_dls",
        0,
        10,
        true,
        |g| g.vkbasalt.dls,
        |g, v| g.vkbasalt.dls = v,
    ),
];

pub fn find_percent_spec(id: PerfPercentId) -> Option<&'static PercentRowSpec> {
    PERCENT_ROW_SPECS.iter().find(|s| s.id == id)
}

/// Stable identifier for a string-slice discrete setting in [`GameSettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerfStrChoiceId {
    MakoScalingMethod,
    AfmfMode,
    AfmfSearch,
    GamescopeWindow,
    OptiProxyDll,
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiLowLatency,
    OptiFgInput,
    OptiFgOutput,
}

/// Pure domain specification for a string-slice discrete choice backed by [`GameSettings`].
pub struct StrChoiceSpec {
    pub id: PerfStrChoiceId,
    pub label_key: &'static str,
    pub options: &'static [&'static str],
    pub sync_opti: bool,
    pub get: fn(&GameSettings) -> &str,
    pub set: fn(&mut GameSettings, &'static str),
}

const fn str_choice_spec(
    id: PerfStrChoiceId,
    label_key: &'static str,
    options: &'static [&'static str],
    sync_opti: bool,
    get: fn(&GameSettings) -> &str,
    set: fn(&mut GameSettings, &'static str),
) -> StrChoiceSpec {
    StrChoiceSpec {
        id,
        label_key,
        options,
        sync_opti,
        get,
        set,
    }
}

pub const STR_CHOICE_SPECS: &[StrChoiceSpec] = &[
    str_choice_spec(
        PerfStrChoiceId::MakoScalingMethod,
        "bigpicture.perf.spatial_scaling",
        &MAKO_SCALERS,
        false,
        |g| g.lsfg.scaling_method.as_str(),
        |g, v| g.lsfg.scaling_method = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::AfmfMode,
        "bigpicture.perf.mode",
        &AFMF_MODES,
        false,
        |g| g.afmf.performance_mode.as_str(),
        |g, v| g.afmf.performance_mode = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::AfmfSearch,
        "bigpicture.perf.motion_search",
        &AFMF_SEARCH,
        false,
        |g| g.afmf.search_mode.as_str(),
        |g, v| g.afmf.search_mode = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::GamescopeWindow,
        "bigpicture.perf.window",
        &GAMESCOPE_WINDOWS,
        false,
        |g| g.gamescope.window_type.as_str(),
        |g, v| g.gamescope.window_type = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiProxyDll,
        "bigpicture.perf.opti_proxy_dll",
        &OPTI_PROXY_DLLS,
        true,
        |g| g.optiscaler.proxy_dll.as_str(),
        |g, v| g.optiscaler.proxy_dll = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiDx12Upscaler,
        "bigpicture.perf.opti_dx12",
        &OPTI_DX12_UPSCALERS,
        true,
        |g| g.optiscaler.dx12_upscaler.as_str(),
        |g, v| g.optiscaler.dx12_upscaler = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiDx11Upscaler,
        "bigpicture.perf.opti_dx11",
        &OPTI_DX11_UPSCALERS,
        true,
        |g| g.optiscaler.dx11_upscaler.as_str(),
        |g, v| g.optiscaler.dx11_upscaler = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiLowLatency,
        "bigpicture.perf.opti_low_latency",
        &OPTI_LOW_LATENCY,
        true,
        |g| {
            let raw = g.optiscaler.low_latency_output.trim();
            if raw.is_empty() { "auto" } else { raw }
        },
        |g, v| {
            g.optiscaler.low_latency_output = if v == "auto" { String::new() } else { v.into() };
        },
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiFgInput,
        "bigpicture.perf.opti_fg_input",
        &OPTI_FG_INPUTS,
        true,
        |g| g.optiscaler.fg_input.as_str(),
        |g, v| g.optiscaler.fg_input = v.into(),
    ),
    str_choice_spec(
        PerfStrChoiceId::OptiFgOutput,
        "bigpicture.perf.opti_fg_output",
        &OPTI_FG_OUTPUTS,
        true,
        |g| g.optiscaler.fg_output.as_str(),
        |g, v| g.optiscaler.fg_output = v.into(),
    ),
];

pub fn find_str_choice_spec(id: PerfStrChoiceId) -> Option<&'static StrChoiceSpec> {
    STR_CHOICE_SPECS.iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_and_percent_and_str_specs_round_trip() {
        let mut g = GameSettings::default();
        for spec in BOOL_ROW_SPECS {
            let before = (spec.get)(&g);
            (spec.toggle)(&mut g);
            assert_ne!((spec.get)(&g), before, "bool spec {:?} toggled", spec.id);
        }
        for spec in PERCENT_ROW_SPECS {
            (spec.set)(&mut g, 50);
            assert_eq!((spec.get)(&g), 50, "percent spec {:?}", spec.id);
        }
        for spec in STR_CHOICE_SPECS {
            let opt = spec.options[spec.options.len() - 1];
            (spec.set)(&mut g, opt);
            assert_eq!((spec.get)(&g), opt, "str choice spec {:?}", spec.id);
        }
    }

    #[test]
    fn hud_metric_specs_toggle_and_mark_custom() {
        for spec in HUD_METRIC_ROW_SPECS {
            let mut p = MangoHudProfile::default();
            let before = (spec.get)(&p);
            (spec.toggle)(&mut p);
            assert_ne!((spec.get)(&p), before, "hud metric {:?}", spec.id);
        }
    }
}
