//! Static descriptor tables for Performance Studio toggles, HUD metrics,
//! percentage sliders, and string-slice discrete choices.
//!
//! Single source of truth shared by `rows.rs`, `apply.rs`, `apply/choices.rs`,
//! and `picker/perf_choice.rs`.

use gpui_kit::SharedString;
use irori_core::{GameSettings, MangoHudProfile};
use irori_ui::i18n::t;
use irori_ui::perf::perf_domain::mark_custom_preset;

use super::actions::PerfSnapshot;
use super::rows::{
    afmf_mode_label, afmf_search_label, fg_input_label, fg_output_label, gamescope_window_label,
    low_latency_label, mako_scaler_label, proxy_dll_label, upscaler_label,
};
use super::{
    AFMF_MODES, AFMF_SEARCH, GAMESCOPE_WINDOWS, MAKO_SCALERS, OPTI_DX11_UPSCALERS,
    OPTI_DX12_UPSCALERS, OPTI_FG_INPUTS, OPTI_FG_OUTPUTS, OPTI_LOW_LATENCY, OPTI_PROXY_DLLS,
    PerfRow,
};
use crate::view::picker::{PerfChoiceRow, PerfSliderRow};

/// Pure `GameSettings` boolean toggle row driven by table lookup.
pub(crate) struct BoolRowSpec {
    pub(crate) row: PerfRow,
    pub(crate) label: fn() -> SharedString,
    pub(crate) sync_opti: bool,
    pub(crate) get: fn(&PerfSnapshot) -> bool,
    pub(crate) toggle: fn(&mut GameSettings),
}

pub(crate) const BOOL_ROWS: &[BoolRowSpec] = &[
    BoolRowSpec {
        row: PerfRow::LsfgPerfMode,
        label: || t("bigpicture.perf.perf_mode"),
        sync_opti: false,
        get: |s| s.lsfg.performance_mode,
        toggle: |g| g.lsfg.performance_mode = !g.lsfg.performance_mode,
    },
    BoolRowSpec {
        row: PerfRow::MakoAdaptive,
        label: || t("bigpicture.perf.adaptive"),
        sync_opti: false,
        get: |s| s.lsfg.adaptive_mode,
        toggle: |g| {
            g.lsfg.adaptive_mode = !g.lsfg.adaptive_mode;
            if g.lsfg.adaptive_mode && g.lsfg.target_fps == 0 {
                g.lsfg.target_fps = 120;
            }
        },
    },
    BoolRowSpec {
        row: PerfRow::MakoUltraPerf,
        label: || t("bigpicture.perf.ultra_perf"),
        sync_opti: false,
        get: |s| s.lsfg.ultra_performance,
        toggle: |g| g.lsfg.ultra_performance = !g.lsfg.ultra_performance,
    },
    BoolRowSpec {
        row: PerfRow::AfmfPacing,
        label: || t("bigpicture.perf.frame_pacing"),
        sync_opti: false,
        get: |s| s.afmf.frame_pacing,
        toggle: |g| g.afmf.frame_pacing = !g.afmf.frame_pacing,
    },
    BoolRowSpec {
        row: PerfRow::AfmfHudDetect,
        label: || t("bigpicture.perf.hud_detect"),
        sync_opti: false,
        get: |s| s.afmf.hud_detect,
        toggle: |g| g.afmf.hud_detect = !g.afmf.hud_detect,
    },
    BoolRowSpec {
        row: PerfRow::GamescopeHdr,
        label: || SharedString::new_static("HDR"),
        sync_opti: false,
        get: |s| s.gamescope.enable_hdr,
        toggle: |g| g.gamescope.enable_hdr = !g.gamescope.enable_hdr,
    },
    BoolRowSpec {
        row: PerfRow::OptiPatcher,
        label: || t("bigpicture.perf.opti_patcher"),
        sync_opti: true,
        get: |s| s.optiscaler.enable_optipatcher,
        toggle: |g| g.optiscaler.enable_optipatcher = !g.optiscaler.enable_optipatcher,
    },
    BoolRowSpec {
        row: PerfRow::XessUpgrade,
        label: || t("bigpicture.perf.xess_upgrade"),
        sync_opti: false,
        get: |s| s.xess_upgrade,
        toggle: |g| g.xess_upgrade = !g.xess_upgrade,
    },
    BoolRowSpec {
        row: PerfRow::OptiMlfgRdna3,
        label: || t("bigpicture.perf.opti_mlfg_rdna3"),
        sync_opti: true,
        get: |s| s.optiscaler.force_mlfg_rdna3,
        toggle: |g| g.optiscaler.force_mlfg_rdna3 = !g.optiscaler.force_mlfg_rdna3,
    },
    BoolRowSpec {
        row: PerfRow::MesaGlthread,
        label: || t("bigpicture.perf.mesa_glthread"),
        sync_opti: false,
        get: |s| s.mesa_glthread,
        toggle: |g| g.mesa_glthread = !g.mesa_glthread,
    },
];

pub(crate) fn find_bool_row(row: &PerfRow) -> Option<&'static BoolRowSpec> {
    BOOL_ROWS.iter().find(|spec| &spec.row == row)
}

/// HUD metric toggle row backed by [`MangoHudProfile`].
pub(crate) struct HudMetricRowSpec {
    pub(crate) row: PerfRow,
    pub(crate) label: fn() -> SharedString,
    pub(crate) get: fn(&MangoHudProfile) -> bool,
    pub(crate) toggle: fn(&mut MangoHudProfile),
}

pub(crate) const HUD_METRIC_ROWS: &[HudMetricRowSpec] = &[
    HudMetricRowSpec {
        row: PerfRow::MetricFps,
        label: || t("bigpicture.perf.metric.fps_counter"),
        get: |p| p.fps || p.frametime,
        toggle: |p| {
            let on = !p.fps;
            p.fps = on;
            if !on {
                p.frametime = false;
                p.frame_timing = false;
            }
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricFrametimeGraph,
        label: || t("bigpicture.perf.metric.frametime_graph"),
        get: |p| p.frame_timing,
        toggle: |p| {
            let on = !p.frame_timing;
            p.frame_timing = on;
            p.frametime = on;
            if on {
                p.fps = true;
            }
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricFps1Low,
        label: || t("bigpicture.perf.metric.fps_low"),
        get: |p| p.fps_1_low,
        toggle: |p| {
            p.fps_1_low = !p.fps_1_low;
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricGpu,
        label: || t("bigpicture.perf.metric.gpu"),
        get: |p| p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram,
        toggle: |p| {
            let any_on = p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram;
            let on = !any_on;
            p.gpu_stats = on;
            p.gpu_junction_temp = on;
            p.gpu_temp = false;
            p.vram = on;
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricCpu,
        label: || t("bigpicture.perf.metric.cpu"),
        get: |p| p.cpu_stats || p.cpu_temp,
        toggle: |p| {
            let on = !p.cpu_stats;
            p.cpu_stats = on;
            p.cpu_temp = on;
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricRam,
        label: || SharedString::new_static("RAM"),
        get: |p| p.ram,
        toggle: |p| {
            p.ram = !p.ram;
            mark_custom_preset(p);
        },
    },
    HudMetricRowSpec {
        row: PerfRow::MetricBattery,
        label: || t("bigpicture.perf.metric.battery"),
        get: |p| p.device_battery || p.gamepad_battery,
        toggle: |p| {
            let on = !(p.device_battery || p.gamepad_battery);
            p.device_battery = on;
            p.gamepad_battery = on;
            mark_custom_preset(p);
        },
    },
];

pub(crate) fn find_hud_metric_row(row: &PerfRow) -> Option<&'static HudMetricRowSpec> {
    HUD_METRIC_ROWS.iter().find(|spec| &spec.row == row)
}

/// GameSettings percentage slider row (`u8`, 0..=100 or 25..=100).
pub(crate) struct PercentRowSpec {
    pub(crate) row: PerfRow,
    pub(crate) slider: PerfSliderRow,
    pub(crate) label: fn() -> SharedString,
    pub(crate) min: u8,
    pub(crate) step: i32,
    pub(crate) sync_vkbasalt: bool,
    pub(crate) get: fn(&PerfSnapshot) -> u8,
    pub(crate) set: fn(&mut GameSettings, u8),
}

pub(crate) const PERCENT_ROWS: &[PercentRowSpec] = &[
    PercentRowSpec {
        row: PerfRow::LsfgFlowScale,
        slider: PerfSliderRow::LsfgFlowScale,
        label: || t("bigpicture.perf.flow_scale"),
        min: 25,
        step: 5,
        sync_vkbasalt: false,
        get: |s| {
            if s.lsfg.flow_scale == 0 {
                100
            } else {
                s.lsfg.flow_scale
            }
        },
        set: |g, v| g.lsfg.flow_scale = v,
    },
    PercentRowSpec {
        row: PerfRow::MakoScalingSharpness,
        slider: PerfSliderRow::MakoScalingSharpness,
        label: || t("bigpicture.perf.sharpness"),
        min: 0,
        step: 10,
        sync_vkbasalt: false,
        get: |s| s.lsfg.scaling_sharpness,
        set: |g, v| g.lsfg.scaling_sharpness = v,
    },
    PercentRowSpec {
        row: PerfRow::VkCas,
        slider: PerfSliderRow::VkCas,
        label: || t("bigpicture.perf.vk_cas"),
        min: 0,
        step: 5,
        sync_vkbasalt: true,
        get: |s| s.vkbasalt.cas,
        set: |g, v| g.vkbasalt.cas = v,
    },
    PercentRowSpec {
        row: PerfRow::VkFxaa,
        slider: PerfSliderRow::VkFxaa,
        label: || t("bigpicture.perf.vk_fxaa"),
        min: 0,
        step: 10,
        sync_vkbasalt: true,
        get: |s| s.vkbasalt.fxaa,
        set: |g, v| g.vkbasalt.fxaa = v,
    },
    PercentRowSpec {
        row: PerfRow::VkSmaa,
        slider: PerfSliderRow::VkSmaa,
        label: || t("bigpicture.perf.vk_smaa"),
        min: 0,
        step: 10,
        sync_vkbasalt: true,
        get: |s| s.vkbasalt.smaa,
        set: |g, v| g.vkbasalt.smaa = v,
    },
    PercentRowSpec {
        row: PerfRow::VkDls,
        slider: PerfSliderRow::VkDls,
        label: || t("bigpicture.perf.vk_dls"),
        min: 0,
        step: 10,
        sync_vkbasalt: true,
        get: |s| s.vkbasalt.dls,
        set: |g, v| g.vkbasalt.dls = v,
    },
];

pub(crate) fn find_percent_row(row: &PerfRow) -> Option<&'static PercentRowSpec> {
    PERCENT_ROWS.iter().find(|spec| &spec.row == row)
}

pub(crate) fn find_percent_slider(slider: PerfSliderRow) -> Option<&'static PercentRowSpec> {
    PERCENT_ROWS.iter().find(|spec| spec.slider == slider)
}

/// String-slice discrete choice backed by `GameSettings`.
pub(crate) struct StrChoiceSpec {
    pub(crate) row: PerfRow,
    pub(crate) choice: PerfChoiceRow,
    pub(crate) label: fn() -> SharedString,
    pub(crate) options: &'static [&'static str],
    pub(crate) sync_opti: bool,
    pub(crate) get: fn(&PerfSnapshot) -> &str,
    pub(crate) set: fn(&mut GameSettings, &'static str),
    pub(crate) format: fn(&str) -> SharedString,
}

pub(crate) const STR_CHOICES: &[StrChoiceSpec] = &[
    StrChoiceSpec {
        row: PerfRow::MakoScalingMethod,
        choice: PerfChoiceRow::MakoScalingMethod,
        label: || t("bigpicture.perf.spatial_scaling"),
        options: &MAKO_SCALERS,
        sync_opti: false,
        get: |s| s.lsfg.scaling_method.as_str(),
        set: |g, v| g.lsfg.scaling_method = v.into(),
        format: mako_scaler_label,
    },
    StrChoiceSpec {
        row: PerfRow::AfmfMode,
        choice: PerfChoiceRow::AfmfMode,
        label: || t("bigpicture.perf.mode"),
        options: &AFMF_MODES,
        sync_opti: false,
        get: |s| s.afmf.performance_mode.as_str(),
        set: |g, v| g.afmf.performance_mode = v.into(),
        format: afmf_mode_label,
    },
    StrChoiceSpec {
        row: PerfRow::AfmfSearch,
        choice: PerfChoiceRow::AfmfSearch,
        label: || t("bigpicture.perf.motion_search"),
        options: &AFMF_SEARCH,
        sync_opti: false,
        get: |s| s.afmf.search_mode.as_str(),
        set: |g, v| g.afmf.search_mode = v.into(),
        format: afmf_search_label,
    },
    StrChoiceSpec {
        row: PerfRow::GamescopeWindow,
        choice: PerfChoiceRow::GamescopeWindow,
        label: || t("bigpicture.perf.window"),
        options: &GAMESCOPE_WINDOWS,
        sync_opti: false,
        get: |s| s.gamescope.window_type.as_str(),
        set: |g, v| g.gamescope.window_type = v.into(),
        format: gamescope_window_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiProxyDll,
        choice: PerfChoiceRow::OptiProxyDll,
        label: || t("bigpicture.perf.opti_proxy_dll"),
        options: &OPTI_PROXY_DLLS,
        sync_opti: true,
        get: |s| s.optiscaler.proxy_dll.as_str(),
        set: |g, v| g.optiscaler.proxy_dll = v.into(),
        format: proxy_dll_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiDx12Upscaler,
        choice: PerfChoiceRow::OptiDx12Upscaler,
        label: || t("bigpicture.perf.opti_dx12"),
        options: &OPTI_DX12_UPSCALERS,
        sync_opti: true,
        get: |s| s.optiscaler.dx12_upscaler.as_str(),
        set: |g, v| g.optiscaler.dx12_upscaler = v.into(),
        format: upscaler_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiDx11Upscaler,
        choice: PerfChoiceRow::OptiDx11Upscaler,
        label: || t("bigpicture.perf.opti_dx11"),
        options: &OPTI_DX11_UPSCALERS,
        sync_opti: true,
        get: |s| s.optiscaler.dx11_upscaler.as_str(),
        set: |g, v| g.optiscaler.dx11_upscaler = v.into(),
        format: upscaler_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiLowLatency,
        choice: PerfChoiceRow::OptiLowLatency,
        label: || t("bigpicture.perf.opti_low_latency"),
        options: &OPTI_LOW_LATENCY,
        sync_opti: true,
        get: |s| {
            let raw = s.optiscaler.low_latency_output.trim();
            if raw.is_empty() { "auto" } else { raw }
        },
        set: |g, v| {
            g.optiscaler.low_latency_output = if v == "auto" { String::new() } else { v.into() };
        },
        format: low_latency_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiFgInput,
        choice: PerfChoiceRow::OptiFgInput,
        label: || t("bigpicture.perf.opti_fg_input"),
        options: &OPTI_FG_INPUTS,
        sync_opti: true,
        get: |s| s.optiscaler.fg_input.as_str(),
        set: |g, v| g.optiscaler.fg_input = v.into(),
        format: fg_input_label,
    },
    StrChoiceSpec {
        row: PerfRow::OptiFgOutput,
        choice: PerfChoiceRow::OptiFgOutput,
        label: || t("bigpicture.perf.opti_fg_output"),
        options: &OPTI_FG_OUTPUTS,
        sync_opti: true,
        get: |s| s.optiscaler.fg_output.as_str(),
        set: |g, v| g.optiscaler.fg_output = v.into(),
        format: fg_output_label,
    },
];

pub(crate) fn find_str_choice_by_row(row: &PerfRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| &spec.row == row)
}

pub(crate) fn find_str_choice(choice: PerfChoiceRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| spec.choice == choice)
}
