//! Performance choice picker definitions (`PerfChoiceRow`).

use gpui_kit::SharedString;
use irori_core::{FpsLimitMethod, HudOrientation, HudVsync};
use irori_ui::i18n::t;
use irori_ui::perf::perf_domain::str_slice_index;

use super::super::perf_studio::actions::PerfSnapshot;
use super::super::perf_studio::descriptors::{find_str_choice, find_str_choice_by_row};
use super::super::perf_studio::rows::{
    gamescope_resolution_label, hud_position_label, spoof_label, vsync_label,
};
use super::super::perf_studio::{
    AFMF_MIN_FPS, FrameGenMethod, GAMESCOPE_RESOLUTIONS, GAMESCOPE_SCALERS, LSFG_MULTIPLIERS,
    MAKO_TARGET_FPS, OPTI_SPOOF_STATES, OptiFsr4Mode, PerfRow, STUDIO_HUD_POSITIONS,
    STUDIO_HUD_PRESETS, active_frame_gen_method, active_opti_fsr4, fps_cap_options,
    frame_gen_method_label, hud_preset_label,
};
use crate::quick_access::BG_FPS_CAPS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PerfChoiceRow {
    FpsLimit,
    Vsync,
    FpsLimitMethod,
    HudPreset,
    HudPosition,
    HudOrientation,
    FgMethod,
    LsfgMultiplier,
    MakoTargetFps,
    MakoScalingMethod,
    AfmfMode,
    AfmfSearch,
    AfmfMinFps,
    GamescopeUpscale,
    GamescopeResolution,
    GamescopeWindow,
    OptiProxyDll,
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiFsr4Mode,
    OptiChannel,
    OptiReflex,
    OptiLowLatency,
    OptiLatencyFlex,
    OptiSpoofDxgi,
    OptiSpoofStreamline,
    OptiFgInput,
    OptiFgOutput,
    BgFpsCap,
}

impl PerfChoiceRow {
    pub(crate) fn from_perf_row(row: &PerfRow) -> Option<Self> {
        if let Some(spec) = find_str_choice_by_row(row) {
            return Some(spec.choice);
        }
        Some(match row {
            PerfRow::FpsLimit => Self::FpsLimit,
            PerfRow::Vsync => Self::Vsync,
            PerfRow::FpsLimitMethod => Self::FpsLimitMethod,
            PerfRow::HudPreset => Self::HudPreset,
            PerfRow::HudPosition => Self::HudPosition,
            PerfRow::HudOrientation => Self::HudOrientation,
            PerfRow::FgMethod => Self::FgMethod,
            PerfRow::LsfgMultiplier => Self::LsfgMultiplier,
            PerfRow::MakoTargetFps => Self::MakoTargetFps,
            PerfRow::AfmfMinFps => Self::AfmfMinFps,
            PerfRow::GamescopeUpscale => Self::GamescopeUpscale,
            PerfRow::GamescopeResolution => Self::GamescopeResolution,
            PerfRow::OptiFsr4Mode => Self::OptiFsr4Mode,
            PerfRow::OptiChannel => Self::OptiChannel,
            PerfRow::OptiReflex => Self::OptiReflex,
            PerfRow::OptiLatencyFlex => Self::OptiLatencyFlex,
            PerfRow::OptiSpoofDxgi => Self::OptiSpoofDxgi,
            PerfRow::OptiSpoofStreamline => Self::OptiSpoofStreamline,
            PerfRow::BgFpsCap => Self::BgFpsCap,
            _ => return None,
        })
    }

    pub(crate) fn title(self) -> SharedString {
        if let Some(spec) = find_str_choice(self) {
            return (spec.label)();
        }
        match self {
            Self::FpsLimit => t("bigpicture.perf.fps_limit"),
            Self::Vsync => SharedString::new_static("VSync"),
            Self::FpsLimitMethod => t("bigpicture.perf.fps_method"),
            Self::HudPreset => t("bigpicture.perf.preset"),
            Self::HudPosition => t("bigpicture.perf.position"),
            Self::HudOrientation => t("bigpicture.perf.orientation"),
            Self::FgMethod => t("bigpicture.perf.method"),
            Self::LsfgMultiplier => t("bigpicture.perf.multiplier"),
            Self::MakoTargetFps => t("bigpicture.perf.target_fps"),
            Self::AfmfMinFps => t("bigpicture.perf.min_fps"),
            Self::GamescopeUpscale => t("bigpicture.perf.upscaling"),
            Self::GamescopeResolution => t("bigpicture.perf.gs_resolution"),
            Self::OptiFsr4Mode => SharedString::new_static("FSR 4"),
            Self::OptiChannel => t("bigpicture.perf.opti_channel"),
            Self::OptiReflex => SharedString::new_static("NVIDIA Reflex"),
            Self::OptiLatencyFlex => SharedString::new_static("LatencyFlex"),
            Self::OptiSpoofDxgi => t("bigpicture.perf.opti_spoof_dxgi"),
            Self::OptiSpoofStreamline => t("bigpicture.perf.opti_spoof_streamline"),
            Self::BgFpsCap => t("bigpicture.perf.bg_fps"),
            Self::MakoScalingMethod
            | Self::AfmfMode
            | Self::AfmfSearch
            | Self::GamescopeWindow
            | Self::OptiProxyDll
            | Self::OptiDx12Upscaler
            | Self::OptiDx11Upscaler
            | Self::OptiLowLatency
            | Self::OptiFgInput
            | Self::OptiFgOutput => SharedString::default(),
        }
    }

    pub(crate) fn option_count(self) -> usize {
        if let Some(spec) = find_str_choice(self) {
            return spec.options.len();
        }
        match self {
            Self::FpsLimit => fps_cap_options(None).len(),
            Self::Vsync => HudVsync::ALL.len(),
            Self::HudPreset => STUDIO_HUD_PRESETS.len(),
            Self::HudPosition => STUDIO_HUD_POSITIONS.len(),
            Self::HudOrientation | Self::OptiChannel | Self::FpsLimitMethod => 2,
            Self::FgMethod => FrameGenMethod::LINUX_STUDIO.len(),
            Self::LsfgMultiplier
            | Self::OptiReflex
            | Self::OptiLatencyFlex
            | Self::OptiSpoofDxgi
            | Self::OptiSpoofStreamline => 3,
            Self::OptiFsr4Mode => OptiFsr4Mode::ALL.len(),
            Self::MakoTargetFps => MAKO_TARGET_FPS.len(),
            Self::AfmfMinFps => AFMF_MIN_FPS.len(),
            Self::GamescopeUpscale => GAMESCOPE_SCALERS.len(),
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS.len(),
            Self::BgFpsCap => BG_FPS_CAPS.len(),
            Self::MakoScalingMethod
            | Self::AfmfMode
            | Self::AfmfSearch
            | Self::GamescopeWindow
            | Self::OptiProxyDll
            | Self::OptiDx12Upscaler
            | Self::OptiDx11Upscaler
            | Self::OptiLowLatency
            | Self::OptiFgInput
            | Self::OptiFgOutput => 0,
        }
    }

    pub(crate) fn current_index(self, snap: &PerfSnapshot) -> usize {
        if let Some(spec) = find_str_choice(self) {
            return str_slice_index(spec.options, (spec.get)(snap));
        }
        match self {
            Self::FpsLimit => {
                let cur = snap.hud_profile.fps_limit;
                fps_cap_options(cur)
                    .iter()
                    .position(|c| *c == cur)
                    .unwrap_or(0)
            }
            Self::Vsync => HudVsync::ALL
                .iter()
                .position(|v| *v == snap.hud_profile.vsync)
                .unwrap_or(0),
            Self::FpsLimitMethod => {
                usize::from(snap.hud_profile.fps_limit_method == FpsLimitMethod::Late)
            }
            Self::HudPreset => STUDIO_HUD_PRESETS
                .iter()
                .position(|p| *p == snap.hud_profile.preset)
                .unwrap_or(0),
            Self::HudPosition => STUDIO_HUD_POSITIONS
                .iter()
                .position(|p| *p == snap.hud_profile.position)
                .unwrap_or(0),
            Self::HudOrientation => {
                usize::from(snap.hud_profile.orientation == HudOrientation::Horizontal)
            }
            Self::FgMethod => {
                let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                FrameGenMethod::LINUX_STUDIO
                    .iter()
                    .position(|m| *m == cur)
                    .unwrap_or(0)
            }
            Self::LsfgMultiplier => LSFG_MULTIPLIERS
                .iter()
                .position(|&m| m == snap.lsfg.multiplier.clamp(2, 4))
                .unwrap_or(0),
            Self::MakoTargetFps => MAKO_TARGET_FPS
                .iter()
                .position(|&f| f == snap.lsfg.target_fps.max(60))
                .unwrap_or(0),
            Self::AfmfMinFps => AFMF_MIN_FPS
                .iter()
                .position(|&f| f == snap.afmf.min_fps)
                .unwrap_or(0),
            Self::GamescopeUpscale => {
                let cur = if snap.gamescope.enable_upscaling {
                    snap.gamescope.upscale_method.as_str()
                } else {
                    ""
                };
                str_slice_index(&GAMESCOPE_SCALERS, cur)
            }
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS
                .iter()
                .position(|&(w, h)| {
                    w == snap.gamescope.game_width.trim() && h == snap.gamescope.game_height.trim()
                })
                .unwrap_or(0),
            Self::OptiFsr4Mode => {
                let cur = active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    snap.optiscaler.force_fsr4_i8,
                    snap.optiscaler.fsr4_gpu_mode,
                );
                OptiFsr4Mode::ALL
                    .iter()
                    .position(|m| *m == cur)
                    .unwrap_or(0)
            }
            Self::OptiChannel => {
                usize::from(snap.optiscaler.channel.eq_ignore_ascii_case("nightly"))
            }
            Self::OptiReflex => usize::from(snap.optiscaler.force_reflex.min(2)),
            Self::OptiLatencyFlex => {
                if !snap.optiscaler.force_latency_flex {
                    0
                } else if snap.optiscaler.latency_flex_mode == 1 {
                    2
                } else {
                    1
                }
            }
            Self::OptiSpoofDxgi => OPTI_SPOOF_STATES
                .iter()
                .position(|v| *v == snap.optiscaler.spoof_dxgi)
                .unwrap_or(0),
            Self::OptiSpoofStreamline => OPTI_SPOOF_STATES
                .iter()
                .position(|v| *v == snap.optiscaler.streamline_spoofing)
                .unwrap_or(0),
            Self::BgFpsCap => BG_FPS_CAPS
                .iter()
                .position(|&c| c == snap.bg_fps_cap)
                .unwrap_or(0),
            Self::MakoScalingMethod
            | Self::AfmfMode
            | Self::AfmfSearch
            | Self::GamescopeWindow
            | Self::OptiProxyDll
            | Self::OptiDx12Upscaler
            | Self::OptiDx11Upscaler
            | Self::OptiLowLatency
            | Self::OptiFgInput
            | Self::OptiFgOutput => 0,
        }
    }

    pub(crate) fn option_labels(self) -> Vec<SharedString> {
        if let Some(spec) = find_str_choice(self) {
            return spec.options.iter().map(|&v| (spec.format)(v)).collect();
        }
        match self {
            Self::FpsLimit => fps_cap_options(None)
                .into_iter()
                .map(|cap| match cap {
                    None => t("bigpicture.quick.fps_uncapped"),
                    Some(v) => SharedString::from(format!("{v} FPS")),
                })
                .collect(),
            Self::Vsync => HudVsync::ALL.into_iter().map(vsync_label).collect(),
            Self::FpsLimitMethod => vec![
                t("bigpicture.perf.fps_method_early"),
                t("bigpicture.perf.fps_method_late"),
            ],
            Self::HudPreset => STUDIO_HUD_PRESETS
                .into_iter()
                .map(hud_preset_label)
                .collect(),
            Self::HudPosition => STUDIO_HUD_POSITIONS
                .into_iter()
                .map(hud_position_label)
                .collect(),
            Self::HudOrientation => vec![
                t("bigpicture.perf.vertical"),
                t("bigpicture.perf.horizontal"),
            ],
            Self::FgMethod => FrameGenMethod::LINUX_STUDIO
                .into_iter()
                .map(frame_gen_method_label)
                .collect(),
            Self::LsfgMultiplier => vec!["2x".into(), "3x".into(), "4x".into()],
            Self::MakoTargetFps => MAKO_TARGET_FPS
                .into_iter()
                .map(|f| SharedString::from(format!("{f} FPS")))
                .collect(),
            Self::AfmfMinFps => AFMF_MIN_FPS
                .into_iter()
                .map(|f| {
                    if f == 0 {
                        t("bigpicture.toggle.off")
                    } else {
                        SharedString::from(format!("{f} FPS"))
                    }
                })
                .collect(),
            Self::GamescopeUpscale => GAMESCOPE_SCALERS
                .into_iter()
                .map(|s| {
                    if s.is_empty() {
                        t("bigpicture.toggle.off")
                    } else {
                        SharedString::from(s.to_uppercase())
                    }
                })
                .collect(),
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS
                .into_iter()
                .map(|(w, h)| gamescope_resolution_label(w, h))
                .collect(),
            Self::OptiFsr4Mode => OptiFsr4Mode::ALL
                .into_iter()
                .map(|mode| match mode.brand_name() {
                    Some(brand) => SharedString::new_static(brand),
                    None => t("bigpicture.toggle.off"),
                })
                .collect(),
            Self::OptiChannel => vec![
                SharedString::new_static("Stable"),
                SharedString::new_static("Nightly"),
            ],
            Self::OptiReflex => vec![
                t("bigpicture.perf.auto"),
                t("bigpicture.toggle.off"),
                t("bigpicture.toggle.on"),
            ],
            Self::OptiLatencyFlex => vec![
                t("bigpicture.toggle.off"),
                t("bigpicture.perf.conservative"),
                t("bigpicture.perf.aggressive"),
            ],
            Self::OptiSpoofDxgi | Self::OptiSpoofStreamline => {
                OPTI_SPOOF_STATES.into_iter().map(spoof_label).collect()
            }
            Self::BgFpsCap => BG_FPS_CAPS
                .into_iter()
                .map(|cap| {
                    if cap == 0 {
                        t("bigpicture.quick.fps_uncapped")
                    } else {
                        SharedString::from(format!("{cap} FPS"))
                    }
                })
                .collect(),
            Self::MakoScalingMethod
            | Self::AfmfMode
            | Self::AfmfSearch
            | Self::GamescopeWindow
            | Self::OptiProxyDll
            | Self::OptiDx12Upscaler
            | Self::OptiDx11Upscaler
            | Self::OptiLowLatency
            | Self::OptiFgInput
            | Self::OptiFgOutput => Vec::new(),
        }
    }
}
