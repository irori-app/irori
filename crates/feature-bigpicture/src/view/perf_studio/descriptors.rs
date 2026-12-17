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

const fn bool_row(
    row: PerfRow,
    label: fn() -> SharedString,
    sync_opti: bool,
    get: fn(&PerfSnapshot) -> bool,
    toggle: fn(&mut GameSettings),
) -> BoolRowSpec {
    BoolRowSpec {
        row,
        label,
        sync_opti,
        get,
        toggle,
    }
}

pub(crate) const BOOL_ROWS: &[BoolRowSpec] = &[
    bool_row(
        PerfRow::LsfgPerfMode,
        || t("bigpicture.perf.perf_mode"),
        false,
        |s| s.lsfg.performance_mode,
        |g| g.lsfg.performance_mode = !g.lsfg.performance_mode,
    ),
    bool_row(
        PerfRow::MakoAdaptive,
        || t("bigpicture.perf.adaptive"),
        false,
        |s| s.lsfg.adaptive_mode,
        |g| {
            g.lsfg.adaptive_mode = !g.lsfg.adaptive_mode;
            if g.lsfg.adaptive_mode && g.lsfg.target_fps == 0 {
                g.lsfg.target_fps = 120;
            }
        },
    ),
    bool_row(
        PerfRow::MakoUltraPerf,
        || t("bigpicture.perf.ultra_perf"),
        false,
        |s| s.lsfg.ultra_performance,
        |g| g.lsfg.ultra_performance = !g.lsfg.ultra_performance,
    ),
    bool_row(
        PerfRow::AfmfPacing,
        || t("bigpicture.perf.frame_pacing"),
        false,
        |s| s.afmf.frame_pacing,
        |g| g.afmf.frame_pacing = !g.afmf.frame_pacing,
    ),
    bool_row(
        PerfRow::AfmfHudDetect,
        || t("bigpicture.perf.hud_detect"),
        false,
        |s| s.afmf.hud_detect,
        |g| g.afmf.hud_detect = !g.afmf.hud_detect,
    ),
    bool_row(
        PerfRow::GamescopeHdr,
        || SharedString::new_static("HDR"),
        false,
        |s| s.gamescope.enable_hdr,
        |g| g.gamescope.enable_hdr = !g.gamescope.enable_hdr,
    ),
    bool_row(
        PerfRow::OptiPatcher,
        || t("bigpicture.perf.opti_patcher"),
        true,
        |s| s.optiscaler.enable_optipatcher,
        |g| g.optiscaler.enable_optipatcher = !g.optiscaler.enable_optipatcher,
    ),
    bool_row(
        PerfRow::XessUpgrade,
        || t("bigpicture.perf.xess_upgrade"),
        false,
        |s| s.xess_upgrade,
        |g| g.xess_upgrade = !g.xess_upgrade,
    ),
    bool_row(
        PerfRow::OptiMlfgRdna3,
        || t("bigpicture.perf.opti_mlfg_rdna3"),
        true,
        |s| s.optiscaler.force_mlfg_rdna3,
        |g| g.optiscaler.force_mlfg_rdna3 = !g.optiscaler.force_mlfg_rdna3,
    ),
    bool_row(
        PerfRow::MesaGlthread,
        || t("bigpicture.perf.mesa_glthread"),
        false,
        |s| s.mesa_glthread,
        |g| g.mesa_glthread = !g.mesa_glthread,
    ),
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

const fn hud_metric(
    row: PerfRow,
    label: fn() -> SharedString,
    get: fn(&MangoHudProfile) -> bool,
    toggle: fn(&mut MangoHudProfile),
) -> HudMetricRowSpec {
    HudMetricRowSpec {
        row,
        label,
        get,
        toggle,
    }
}

pub(crate) const HUD_METRIC_ROWS: &[HudMetricRowSpec] = &[
    hud_metric(
        PerfRow::MetricFps,
        || t("bigpicture.perf.metric.fps_counter"),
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
    hud_metric(
        PerfRow::MetricFrametimeGraph,
        || t("bigpicture.perf.metric.frametime_graph"),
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
    hud_metric(
        PerfRow::MetricFps1Low,
        || t("bigpicture.perf.metric.fps_low"),
        |p| p.fps_1_low,
        |p| {
            p.fps_1_low = !p.fps_1_low;
            mark_custom_preset(p);
        },
    ),
    hud_metric(
        PerfRow::MetricGpu,
        || t("bigpicture.perf.metric.gpu"),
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
    hud_metric(
        PerfRow::MetricCpu,
        || t("bigpicture.perf.metric.cpu"),
        |p| p.cpu_stats || p.cpu_temp,
        |p| {
            let on = !p.cpu_stats;
            p.cpu_stats = on;
            p.cpu_temp = on;
            mark_custom_preset(p);
        },
    ),
    hud_metric(
        PerfRow::MetricRam,
        || SharedString::new_static("RAM"),
        |p| p.ram,
        |p| {
            p.ram = !p.ram;
            mark_custom_preset(p);
        },
    ),
    hud_metric(
        PerfRow::MetricBattery,
        || t("bigpicture.perf.metric.battery"),
        |p| p.device_battery || p.gamepad_battery,
        |p| {
            let on = !(p.device_battery || p.gamepad_battery);
            p.device_battery = on;
            p.gamepad_battery = on;
            mark_custom_preset(p);
        },
    ),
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

const fn pct_row(
    row: PerfRow,
    slider: PerfSliderRow,
    label: fn() -> SharedString,
    cfg: (u8, i32, bool),
    get: fn(&PerfSnapshot) -> u8,
    set: fn(&mut GameSettings, u8),
) -> PercentRowSpec {
    PercentRowSpec {
        row,
        slider,
        label,
        min: cfg.0,
        step: cfg.1,
        sync_vkbasalt: cfg.2,
        get,
        set,
    }
}

pub(crate) const PERCENT_ROWS: &[PercentRowSpec] = &[
    pct_row(
        PerfRow::LsfgFlowScale,
        PerfSliderRow::LsfgFlowScale,
        || t("bigpicture.perf.flow_scale"),
        (25, 5, false),
        |s| {
            if s.lsfg.flow_scale == 0 {
                100
            } else {
                s.lsfg.flow_scale
            }
        },
        |g, v| g.lsfg.flow_scale = v,
    ),
    pct_row(
        PerfRow::MakoScalingSharpness,
        PerfSliderRow::MakoScalingSharpness,
        || t("bigpicture.perf.sharpness"),
        (0, 10, false),
        |s| s.lsfg.scaling_sharpness,
        |g, v| g.lsfg.scaling_sharpness = v,
    ),
    pct_row(
        PerfRow::VkCas,
        PerfSliderRow::VkCas,
        || t("bigpicture.perf.vk_cas"),
        (0, 5, true),
        |s| s.vkbasalt.cas,
        |g, v| g.vkbasalt.cas = v,
    ),
    pct_row(
        PerfRow::VkFxaa,
        PerfSliderRow::VkFxaa,
        || t("bigpicture.perf.vk_fxaa"),
        (0, 10, true),
        |s| s.vkbasalt.fxaa,
        |g, v| g.vkbasalt.fxaa = v,
    ),
    pct_row(
        PerfRow::VkSmaa,
        PerfSliderRow::VkSmaa,
        || t("bigpicture.perf.vk_smaa"),
        (0, 10, true),
        |s| s.vkbasalt.smaa,
        |g, v| g.vkbasalt.smaa = v,
    ),
    pct_row(
        PerfRow::VkDls,
        PerfSliderRow::VkDls,
        || t("bigpicture.perf.vk_dls"),
        (0, 10, true),
        |s| s.vkbasalt.dls,
        |g, v| g.vkbasalt.dls = v,
    ),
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

type StrAccess = (
    fn(&PerfSnapshot) -> &str,
    fn(&mut GameSettings, &'static str),
);

const fn str_choice(
    row: PerfRow,
    choice: PerfChoiceRow,
    label: fn() -> SharedString,
    options: &'static [&'static str],
    sync_opti: bool,
    access: StrAccess,
    format: fn(&str) -> SharedString,
) -> StrChoiceSpec {
    StrChoiceSpec {
        row,
        choice,
        label,
        options,
        sync_opti,
        get: access.0,
        set: access.1,
        format,
    }
}

pub(crate) const STR_CHOICES: &[StrChoiceSpec] = &[
    str_choice(
        PerfRow::MakoScalingMethod,
        PerfChoiceRow::MakoScalingMethod,
        || t("bigpicture.perf.spatial_scaling"),
        &MAKO_SCALERS,
        false,
        (
            |s| s.lsfg.scaling_method.as_str(),
            |g, v| g.lsfg.scaling_method = v.into(),
        ),
        mako_scaler_label,
    ),
    str_choice(
        PerfRow::AfmfMode,
        PerfChoiceRow::AfmfMode,
        || t("bigpicture.perf.mode"),
        &AFMF_MODES,
        false,
        (
            |s| s.afmf.performance_mode.as_str(),
            |g, v| g.afmf.performance_mode = v.into(),
        ),
        afmf_mode_label,
    ),
    str_choice(
        PerfRow::AfmfSearch,
        PerfChoiceRow::AfmfSearch,
        || t("bigpicture.perf.motion_search"),
        &AFMF_SEARCH,
        false,
        (
            |s| s.afmf.search_mode.as_str(),
            |g, v| g.afmf.search_mode = v.into(),
        ),
        afmf_search_label,
    ),
    str_choice(
        PerfRow::GamescopeWindow,
        PerfChoiceRow::GamescopeWindow,
        || t("bigpicture.perf.window"),
        &GAMESCOPE_WINDOWS,
        false,
        (
            |s| s.gamescope.window_type.as_str(),
            |g, v| g.gamescope.window_type = v.into(),
        ),
        gamescope_window_label,
    ),
    str_choice(
        PerfRow::OptiProxyDll,
        PerfChoiceRow::OptiProxyDll,
        || t("bigpicture.perf.opti_proxy_dll"),
        &OPTI_PROXY_DLLS,
        true,
        (
            |s| s.optiscaler.proxy_dll.as_str(),
            |g, v| g.optiscaler.proxy_dll = v.into(),
        ),
        proxy_dll_label,
    ),
    str_choice(
        PerfRow::OptiDx12Upscaler,
        PerfChoiceRow::OptiDx12Upscaler,
        || t("bigpicture.perf.opti_dx12"),
        &OPTI_DX12_UPSCALERS,
        true,
        (
            |s| s.optiscaler.dx12_upscaler.as_str(),
            |g, v| g.optiscaler.dx12_upscaler = v.into(),
        ),
        upscaler_label,
    ),
    str_choice(
        PerfRow::OptiDx11Upscaler,
        PerfChoiceRow::OptiDx11Upscaler,
        || t("bigpicture.perf.opti_dx11"),
        &OPTI_DX11_UPSCALERS,
        true,
        (
            |s| s.optiscaler.dx11_upscaler.as_str(),
            |g, v| g.optiscaler.dx11_upscaler = v.into(),
        ),
        upscaler_label,
    ),
    str_choice(
        PerfRow::OptiLowLatency,
        PerfChoiceRow::OptiLowLatency,
        || t("bigpicture.perf.opti_low_latency"),
        &OPTI_LOW_LATENCY,
        true,
        (
            |s| {
                let raw = s.optiscaler.low_latency_output.trim();
                if raw.is_empty() { "auto" } else { raw }
            },
            |g, v| {
                g.optiscaler.low_latency_output =
                    if v == "auto" { String::new() } else { v.into() };
            },
        ),
        low_latency_label,
    ),
    str_choice(
        PerfRow::OptiFgInput,
        PerfChoiceRow::OptiFgInput,
        || t("bigpicture.perf.opti_fg_input"),
        &OPTI_FG_INPUTS,
        true,
        (
            |s| s.optiscaler.fg_input.as_str(),
            |g, v| g.optiscaler.fg_input = v.into(),
        ),
        fg_input_label,
    ),
    str_choice(
        PerfRow::OptiFgOutput,
        PerfChoiceRow::OptiFgOutput,
        || t("bigpicture.perf.opti_fg_output"),
        &OPTI_FG_OUTPUTS,
        true,
        (
            |s| s.optiscaler.fg_output.as_str(),
            |g, v| g.optiscaler.fg_output = v.into(),
        ),
        fg_output_label,
    ),
];

pub(crate) fn find_str_choice_by_row(row: &PerfRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| &spec.row == row)
}

pub(crate) fn find_str_choice(choice: PerfChoiceRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| spec.choice == choice)
}
