//! Performance choice picker definitions (`PerfChoiceRow`).

use gpui_kit::SharedString;
use irori_core::{FpsLimitMethod, HudOrientation, HudPosition, HudPreset, HudVsync};
use irori_ui::i18n::t;

use super::super::perf_studio::actions::PerfSnapshot;
use super::super::perf_studio::rows::{
    fg_input_label, fg_output_label, gamescope_resolution_label, low_latency_label, spoof_label,
    upscaler_label, vsync_label,
};
use super::super::perf_studio::{
    AFMF_MIN_FPS, AFMF_MODES, AFMF_SEARCH, FrameGenMethod, GAMESCOPE_RESOLUTIONS,
    GAMESCOPE_SCALERS, GAMESCOPE_WINDOWS, MAKO_SCALERS, MAKO_TARGET_FPS, OPTI_DX11_UPSCALERS,
    OPTI_DX12_UPSCALERS, OPTI_FG_INPUTS, OPTI_FG_OUTPUTS, OPTI_LOW_LATENCY, OPTI_PROXY_DLLS,
    OPTI_SPOOF_STATES, OptiFsr4Mode, PerfRow, STUDIO_HUD_POSITIONS, STUDIO_HUD_PRESETS,
    active_frame_gen_method, active_opti_fsr4, fps_cap_options,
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
            PerfRow::MakoScalingMethod => Self::MakoScalingMethod,
            PerfRow::AfmfMode => Self::AfmfMode,
            PerfRow::AfmfSearch => Self::AfmfSearch,
            PerfRow::AfmfMinFps => Self::AfmfMinFps,
            PerfRow::GamescopeUpscale => Self::GamescopeUpscale,
            PerfRow::GamescopeResolution => Self::GamescopeResolution,
            PerfRow::GamescopeWindow => Self::GamescopeWindow,
            PerfRow::OptiProxyDll => Self::OptiProxyDll,
            PerfRow::OptiDx12Upscaler => Self::OptiDx12Upscaler,
            PerfRow::OptiDx11Upscaler => Self::OptiDx11Upscaler,
            PerfRow::OptiFsr4Mode => Self::OptiFsr4Mode,
            PerfRow::OptiChannel => Self::OptiChannel,
            PerfRow::OptiReflex => Self::OptiReflex,
            PerfRow::OptiLowLatency => Self::OptiLowLatency,
            PerfRow::OptiLatencyFlex => Self::OptiLatencyFlex,
            PerfRow::OptiSpoofDxgi => Self::OptiSpoofDxgi,
            PerfRow::OptiSpoofStreamline => Self::OptiSpoofStreamline,
            PerfRow::OptiFgInput => Self::OptiFgInput,
            PerfRow::OptiFgOutput => Self::OptiFgOutput,
            PerfRow::BgFpsCap => Self::BgFpsCap,
            _ => return None,
        })
    }

    pub(crate) fn title(self) -> SharedString {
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
            Self::MakoScalingMethod => t("bigpicture.perf.spatial_scaling"),
            Self::AfmfMode => t("bigpicture.perf.mode"),
            Self::AfmfSearch => t("bigpicture.perf.motion_search"),
            Self::AfmfMinFps => t("bigpicture.perf.min_fps"),
            Self::GamescopeUpscale => t("bigpicture.perf.upscaling"),
            Self::GamescopeResolution => t("bigpicture.perf.gs_resolution"),
            Self::GamescopeWindow => t("bigpicture.perf.window"),
            Self::OptiProxyDll => t("bigpicture.perf.opti_proxy_dll"),
            Self::OptiDx12Upscaler => t("bigpicture.perf.opti_dx12"),
            Self::OptiDx11Upscaler => t("bigpicture.perf.opti_dx11"),
            Self::OptiFsr4Mode => SharedString::new_static("FSR 4"),
            Self::OptiChannel => t("bigpicture.perf.opti_channel"),
            Self::OptiReflex => SharedString::new_static("NVIDIA Reflex"),
            Self::OptiLowLatency => t("bigpicture.perf.opti_low_latency"),
            Self::OptiLatencyFlex => SharedString::new_static("LatencyFlex"),
            Self::OptiSpoofDxgi => t("bigpicture.perf.opti_spoof_dxgi"),
            Self::OptiSpoofStreamline => t("bigpicture.perf.opti_spoof_streamline"),
            Self::OptiFgInput => t("bigpicture.perf.opti_fg_input"),
            Self::OptiFgOutput => t("bigpicture.perf.opti_fg_output"),
            Self::BgFpsCap => t("bigpicture.perf.bg_fps"),
        }
    }

    pub(crate) fn option_count(self) -> usize {
        match self {
            Self::FpsLimit => fps_cap_options(None).len(),
            Self::Vsync => HudVsync::ALL.len(),
            Self::HudPreset => STUDIO_HUD_PRESETS.len(),
            Self::HudPosition => STUDIO_HUD_POSITIONS.len(),
            Self::HudOrientation | Self::OptiChannel | Self::FpsLimitMethod => 2,
            Self::FgMethod => FrameGenMethod::ALL.len(),
            Self::LsfgMultiplier
            | Self::AfmfMode
            | Self::AfmfSearch
            | Self::GamescopeWindow
            | Self::OptiReflex
            | Self::OptiLatencyFlex
            | Self::OptiSpoofDxgi
            | Self::OptiSpoofStreamline => 3,
            Self::OptiFsr4Mode => OptiFsr4Mode::ALL.len(),
            Self::MakoTargetFps => MAKO_TARGET_FPS.len(),
            Self::MakoScalingMethod => MAKO_SCALERS.len(),
            Self::AfmfMinFps => AFMF_MIN_FPS.len(),
            Self::GamescopeUpscale => GAMESCOPE_SCALERS.len(),
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS.len(),
            Self::OptiProxyDll => OPTI_PROXY_DLLS.len(),
            Self::OptiDx12Upscaler => OPTI_DX12_UPSCALERS.len(),
            Self::OptiDx11Upscaler => OPTI_DX11_UPSCALERS.len(),
            Self::OptiLowLatency => OPTI_LOW_LATENCY.len(),
            Self::OptiFgInput => OPTI_FG_INPUTS.len(),
            Self::OptiFgOutput => OPTI_FG_OUTPUTS.len(),
            Self::BgFpsCap => BG_FPS_CAPS.len(),
        }
    }

    pub(crate) fn current_index(self, snap: &PerfSnapshot) -> usize {
        let str_ix = |slice: &[&str], cur: &str| {
            let trimmed = cur.trim();
            slice
                .iter()
                .position(|v| v.eq_ignore_ascii_case(trimmed))
                .unwrap_or(0)
        };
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
                FrameGenMethod::ALL
                    .iter()
                    .position(|m| *m == cur)
                    .unwrap_or(0)
            }
            Self::LsfgMultiplier => [2u8, 3, 4]
                .iter()
                .position(|&m| m == snap.lsfg.multiplier.clamp(2, 4))
                .unwrap_or(0),
            Self::MakoTargetFps => MAKO_TARGET_FPS
                .iter()
                .position(|&f| f == snap.lsfg.target_fps.max(60))
                .unwrap_or(0),
            Self::MakoScalingMethod => str_ix(&MAKO_SCALERS, &snap.lsfg.scaling_method),
            Self::AfmfMode => str_ix(&AFMF_MODES, &snap.afmf.performance_mode),
            Self::AfmfSearch => str_ix(&AFMF_SEARCH, &snap.afmf.search_mode),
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
                str_ix(&GAMESCOPE_SCALERS, cur)
            }
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS
                .iter()
                .position(|&(w, h)| {
                    w == snap.gamescope.game_width.trim() && h == snap.gamescope.game_height.trim()
                })
                .unwrap_or(0),
            Self::GamescopeWindow => str_ix(&GAMESCOPE_WINDOWS, &snap.gamescope.window_type),
            Self::OptiProxyDll => str_ix(&OPTI_PROXY_DLLS, &snap.optiscaler.proxy_dll),
            Self::OptiDx12Upscaler => str_ix(&OPTI_DX12_UPSCALERS, &snap.optiscaler.dx12_upscaler),
            Self::OptiDx11Upscaler => str_ix(&OPTI_DX11_UPSCALERS, &snap.optiscaler.dx11_upscaler),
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
            Self::OptiLowLatency => {
                let raw = snap.optiscaler.low_latency_output.trim();
                let key = if raw.is_empty() { "auto" } else { raw };
                str_ix(&OPTI_LOW_LATENCY, key)
            }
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
            Self::OptiFgInput => str_ix(&OPTI_FG_INPUTS, &snap.optiscaler.fg_input),
            Self::OptiFgOutput => str_ix(&OPTI_FG_OUTPUTS, &snap.optiscaler.fg_output),
            Self::BgFpsCap => BG_FPS_CAPS
                .iter()
                .position(|&c| c == snap.bg_fps_cap)
                .unwrap_or(0),
        }
    }

    pub(crate) fn option_labels(self) -> Vec<SharedString> {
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
                .map(|p| {
                    t(match p {
                        HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
                        HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
                        HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
                        HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
                        HudPreset::Custom => "bigpicture.perf.preset_custom_v",
                        HudPreset::CustomHorizontal => "bigpicture.perf.preset_custom_h",
                    })
                })
                .collect(),
            Self::HudPosition => STUDIO_HUD_POSITIONS
                .into_iter()
                .map(|p| {
                    t(match p {
                        HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
                        HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
                        HudPosition::TopRight => "bigpicture.perf.pos.top_right",
                        HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
                        HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
                        HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
                        HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
                        HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
                    })
                })
                .collect(),
            Self::HudOrientation => vec![
                t("bigpicture.perf.vertical"),
                t("bigpicture.perf.horizontal"),
            ],
            Self::FgMethod => FrameGenMethod::ALL
                .into_iter()
                .map(FrameGenMethod::label)
                .collect(),
            Self::LsfgMultiplier => vec!["2x".into(), "3x".into(), "4x".into()],
            Self::MakoTargetFps => MAKO_TARGET_FPS
                .into_iter()
                .map(|f| SharedString::from(format!("{f} FPS")))
                .collect(),
            Self::MakoScalingMethod => MAKO_SCALERS
                .into_iter()
                .map(|s| {
                    if s.is_empty() {
                        t("bigpicture.toggle.off")
                    } else {
                        SharedString::from(s.to_uppercase())
                    }
                })
                .collect(),
            Self::AfmfMode => vec![
                t("bigpicture.perf.auto"),
                t("bigpicture.perf.quality"),
                t("bigpicture.perf.performance"),
            ],
            Self::AfmfSearch => vec![
                t("bigpicture.perf.auto"),
                t("bigpicture.perf.standard"),
                t("bigpicture.perf.high"),
            ],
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
            Self::GamescopeWindow => vec![
                t("bigpicture.perf.fullscreen"),
                t("bigpicture.perf.borderless"),
                t("bigpicture.perf.windowed"),
            ],
            Self::OptiProxyDll => OPTI_PROXY_DLLS
                .into_iter()
                .map(SharedString::new_static)
                .collect(),
            Self::OptiDx12Upscaler => OPTI_DX12_UPSCALERS
                .into_iter()
                .map(upscaler_label)
                .collect(),
            Self::OptiDx11Upscaler => OPTI_DX11_UPSCALERS
                .into_iter()
                .map(upscaler_label)
                .collect(),
            Self::OptiFsr4Mode => vec![
                t("bigpicture.toggle.off"),
                SharedString::new_static("RDNA 4 (FP8)"),
                SharedString::new_static("RDNA 2/3 (INT8)"),
                SharedString::new_static("INT8 Lite"),
            ],
            Self::OptiChannel => vec![
                SharedString::new_static("Stable"),
                SharedString::new_static("Nightly"),
            ],
            Self::OptiReflex => vec![
                t("bigpicture.perf.auto"),
                t("bigpicture.toggle.off"),
                t("bigpicture.toggle.on"),
            ],
            Self::OptiLowLatency => OPTI_LOW_LATENCY
                .into_iter()
                .map(low_latency_label)
                .collect(),
            Self::OptiLatencyFlex => vec![
                t("bigpicture.toggle.off"),
                t("bigpicture.perf.conservative"),
                t("bigpicture.perf.aggressive"),
            ],
            Self::OptiSpoofDxgi | Self::OptiSpoofStreamline => {
                OPTI_SPOOF_STATES.into_iter().map(spoof_label).collect()
            }
            Self::OptiFgInput => OPTI_FG_INPUTS.into_iter().map(fg_input_label).collect(),
            Self::OptiFgOutput => OPTI_FG_OUTPUTS.into_iter().map(fg_output_label).collect(),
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
        }
    }
}
