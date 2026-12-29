//! Big Picture row bindings over `irori_runtime::perf_domain` descriptor
//! tables for Performance Studio toggles, HUD metrics, percentage sliders,
//! and string-slice discrete choices.

use gpui_kit::SharedString;
use irori_settings_schema::{GameSettings, MangoHudProfile};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::{
    BOOL_ROW_SPECS, BoolRowSpec as DomainBoolSpec, HUD_METRIC_ROW_SPECS,
    HudMetricRowSpec as DomainHudMetricSpec, PERCENT_ROW_SPECS,
    PercentRowSpec as DomainPercentSpec, STR_CHOICE_SPECS, StrChoiceSpec as DomainStrChoiceSpec,
};

use super::actions::PerfSnapshot;
use super::rows::{
    afmf_mode_label, afmf_search_label, fg_input_label, fg_output_label, gamescope_window_label,
    low_latency_label, lsfg_hdr_label, lsfg_model_label, mako_scaler_label, proxy_dll_label,
    upscaler_label,
};
use super::{LSFG_COLOR_SPACES, LSFG_MODELS, PerfRow};
use crate::picker::{PerfChoiceRow, PerfSliderRow};

/// Pure `GameSettings` boolean toggle row backed by `perf_domain::BOOL_ROW_SPECS`.
pub(crate) struct BoolRowSpec {
    pub(crate) row: PerfRow,
    domain: &'static DomainBoolSpec,
    pub(crate) sync_opti: bool,
    pub(crate) toggle: fn(&mut GameSettings),
}

impl BoolRowSpec {
    pub(crate) fn label(&self) -> SharedString {
        if self.domain.raw_label {
            SharedString::new_static(self.domain.label_key)
        } else {
            t(self.domain.label_key)
        }
    }

    pub(crate) fn get(&self, snap: &PerfSnapshot) -> bool {
        snap.bool_value(self.domain.id)
    }
}

const fn bool_row(row: PerfRow, idx: usize) -> BoolRowSpec {
    let domain = &BOOL_ROW_SPECS[idx];
    BoolRowSpec {
        row,
        domain,
        sync_opti: domain.sync_opti,
        toggle: domain.toggle,
    }
}

pub(crate) const BOOL_ROWS: &[BoolRowSpec] = &[
    bool_row(PerfRow::LsfgPerfMode, 0),
    bool_row(PerfRow::MakoAdaptive, 1),
    bool_row(PerfRow::MakoUltraPerf, 2),
    bool_row(PerfRow::AfmfPacing, 3),
    bool_row(PerfRow::AfmfHudDetect, 4),
    bool_row(PerfRow::GamescopeHdr, 5),
    bool_row(PerfRow::OptiPatcher, 6),
    bool_row(PerfRow::XessUpgrade, 7),
    bool_row(PerfRow::OptiMlfgRdna3, 8),
    bool_row(PerfRow::MesaGlthread, 9),
];

pub(crate) fn find_bool_row(row: &PerfRow) -> Option<&'static BoolRowSpec> {
    BOOL_ROWS.iter().find(|spec| &spec.row == row)
}

/// HUD metric toggle row backed by `perf_domain::HUD_METRIC_ROW_SPECS`.
pub(crate) struct HudMetricRowSpec {
    pub(crate) row: PerfRow,
    domain: &'static DomainHudMetricSpec,
    pub(crate) get: fn(&MangoHudProfile) -> bool,
    pub(crate) toggle: fn(&mut MangoHudProfile),
}

impl HudMetricRowSpec {
    pub(crate) fn label(&self) -> SharedString {
        if self.domain.raw_label {
            SharedString::new_static(self.domain.label_key)
        } else {
            t(self.domain.label_key)
        }
    }
}

const fn hud_metric(row: PerfRow, idx: usize) -> HudMetricRowSpec {
    let domain = &HUD_METRIC_ROW_SPECS[idx];
    HudMetricRowSpec {
        row,
        domain,
        get: domain.get,
        toggle: domain.toggle,
    }
}

pub(crate) const HUD_METRIC_ROWS: &[HudMetricRowSpec] = &[
    hud_metric(PerfRow::MetricFps, 0),
    hud_metric(PerfRow::MetricFrametimeGraph, 1),
    hud_metric(PerfRow::MetricFps1Low, 2),
    hud_metric(PerfRow::MetricGpu, 3),
    hud_metric(PerfRow::MetricCpu, 4),
    hud_metric(PerfRow::MetricRam, 5),
    hud_metric(PerfRow::MetricBattery, 6),
];

pub(crate) fn find_hud_metric_row(row: &PerfRow) -> Option<&'static HudMetricRowSpec> {
    HUD_METRIC_ROWS.iter().find(|spec| &spec.row == row)
}

/// GameSettings percentage slider row backed by `perf_domain::PERCENT_ROW_SPECS`.
pub(crate) struct PercentRowSpec {
    pub(crate) row: PerfRow,
    pub(crate) slider: PerfSliderRow,
    domain: &'static DomainPercentSpec,
    pub(crate) min: u8,
    pub(crate) step: i32,
    pub(crate) sync_vkbasalt: bool,
    pub(crate) set: fn(&mut GameSettings, u8),
}

impl PercentRowSpec {
    pub(crate) fn label(&self) -> SharedString {
        t(self.domain.label_key)
    }

    pub(crate) fn get(&self, snap: &PerfSnapshot) -> u8 {
        snap.percent_value(self.domain.id)
    }
}

const fn pct_row(row: PerfRow, slider: PerfSliderRow, idx: usize) -> PercentRowSpec {
    let domain = &PERCENT_ROW_SPECS[idx];
    PercentRowSpec {
        row,
        slider,
        domain,
        min: domain.min,
        step: domain.step,
        sync_vkbasalt: domain.sync_vkbasalt,
        set: domain.set,
    }
}

pub(crate) const PERCENT_ROWS: &[PercentRowSpec] = &[
    pct_row(PerfRow::LsfgFlowScale, PerfSliderRow::LsfgFlowScale, 0),
    pct_row(
        PerfRow::MakoScalingSharpness,
        PerfSliderRow::MakoScalingSharpness,
        1,
    ),
    pct_row(PerfRow::VkCas, PerfSliderRow::VkCas, 2),
    pct_row(PerfRow::VkFxaa, PerfSliderRow::VkFxaa, 3),
    pct_row(PerfRow::VkSmaa, PerfSliderRow::VkSmaa, 4),
    pct_row(PerfRow::VkDls, PerfSliderRow::VkDls, 5),
];

pub(crate) fn find_percent_row(row: &PerfRow) -> Option<&'static PercentRowSpec> {
    PERCENT_ROWS.iter().find(|spec| &spec.row == row)
}

pub(crate) fn find_percent_slider(slider: PerfSliderRow) -> Option<&'static PercentRowSpec> {
    PERCENT_ROWS.iter().find(|spec| spec.slider == slider)
}

enum StrChoiceSource {
    Domain(&'static DomainStrChoiceSpec),
    Local {
        label_key: &'static str,
        get: fn(&PerfSnapshot) -> &str,
    },
}

/// String-slice discrete choice backed by `perf_domain::STR_CHOICE_SPECS` or
/// a local `LsfgSettings` accessor.
pub(crate) struct StrChoiceSpec {
    pub(crate) row: PerfRow,
    pub(crate) choice: PerfChoiceRow,
    source: StrChoiceSource,
    pub(crate) options: &'static [&'static str],
    pub(crate) sync_opti: bool,
    pub(crate) set: fn(&mut GameSettings, &'static str),
    pub(crate) format: fn(&str) -> SharedString,
}

impl StrChoiceSpec {
    pub(crate) fn label(&self) -> SharedString {
        match self.source {
            StrChoiceSource::Domain(d) => t(d.label_key),
            StrChoiceSource::Local { label_key, .. } => t(label_key),
        }
    }

    pub(crate) fn get<'a>(&self, snap: &'a PerfSnapshot) -> &'a str {
        match self.source {
            StrChoiceSource::Domain(d) => snap.str_choice_value(d.id),
            StrChoiceSource::Local { get, .. } => get(snap),
        }
    }
}

const fn str_choice(
    row: PerfRow,
    choice: PerfChoiceRow,
    idx: usize,
    format: fn(&str) -> SharedString,
) -> StrChoiceSpec {
    let domain = &STR_CHOICE_SPECS[idx];
    StrChoiceSpec {
        row,
        choice,
        source: StrChoiceSource::Domain(domain),
        options: domain.options,
        sync_opti: domain.sync_opti,
        set: domain.set,
        format,
    }
}

type StrChoiceGet = fn(&PerfSnapshot) -> &str;
type StrChoiceSet = fn(&mut GameSettings, &'static str);

const fn local_str_choice(
    row: PerfRow,
    choice: PerfChoiceRow,
    label_key: &'static str,
    options: &'static [&'static str],
    get_set: (StrChoiceGet, StrChoiceSet),
    format: fn(&str) -> SharedString,
) -> StrChoiceSpec {
    StrChoiceSpec {
        row,
        choice,
        source: StrChoiceSource::Local {
            label_key,
            get: get_set.0,
        },
        options,
        sync_opti: false,
        set: get_set.1,
        format,
    }
}

pub(crate) const STR_CHOICES: &[StrChoiceSpec] = &[
    local_str_choice(
        PerfRow::LsfgModel,
        PerfChoiceRow::LsfgModel,
        "bigpicture.perf.lsfg_model",
        &LSFG_MODELS,
        (
            |s| s.lsfg.normalized_lsfg_model(),
            |g, v| g.lsfg.lsfg_model = v.into(),
        ),
        lsfg_model_label,
    ),
    local_str_choice(
        PerfRow::LsfgHdr,
        PerfChoiceRow::LsfgHdr,
        "bigpicture.perf.lsfg_color",
        &LSFG_COLOR_SPACES,
        (
            |s| s.lsfg.normalized_color_space(),
            |g, v| {
                g.lsfg.color_space = v.into();
                g.lsfg.transfer_function =
                    irori_settings_schema::LsfgSettings::default_transfer_for_color_space(v).into();
            },
        ),
        lsfg_hdr_label,
    ),
    str_choice(
        PerfRow::MakoScalingMethod,
        PerfChoiceRow::MakoScalingMethod,
        0,
        mako_scaler_label,
    ),
    str_choice(
        PerfRow::AfmfMode,
        PerfChoiceRow::AfmfMode,
        1,
        afmf_mode_label,
    ),
    str_choice(
        PerfRow::AfmfSearch,
        PerfChoiceRow::AfmfSearch,
        2,
        afmf_search_label,
    ),
    str_choice(
        PerfRow::GamescopeWindow,
        PerfChoiceRow::GamescopeWindow,
        3,
        gamescope_window_label,
    ),
    str_choice(
        PerfRow::OptiProxyDll,
        PerfChoiceRow::OptiProxyDll,
        4,
        proxy_dll_label,
    ),
    str_choice(
        PerfRow::OptiDx12Upscaler,
        PerfChoiceRow::OptiDx12Upscaler,
        5,
        upscaler_label,
    ),
    str_choice(
        PerfRow::OptiDx11Upscaler,
        PerfChoiceRow::OptiDx11Upscaler,
        6,
        upscaler_label,
    ),
    str_choice(
        PerfRow::OptiLowLatency,
        PerfChoiceRow::OptiLowLatency,
        7,
        low_latency_label,
    ),
    str_choice(
        PerfRow::OptiFgInput,
        PerfChoiceRow::OptiFgInput,
        8,
        fg_input_label,
    ),
    str_choice(
        PerfRow::OptiFgOutput,
        PerfChoiceRow::OptiFgOutput,
        9,
        fg_output_label,
    ),
];

pub(crate) fn find_str_choice_by_row(row: &PerfRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| &spec.row == row)
}

pub(crate) fn find_str_choice(choice: PerfChoiceRow) -> Option<&'static StrChoiceSpec> {
    STR_CHOICES.iter().find(|spec| spec.choice == choice)
}
