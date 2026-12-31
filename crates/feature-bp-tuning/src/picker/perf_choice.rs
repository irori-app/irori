//! Performance choice picker definitions (`PerfChoiceRow`).

use gpui_kit::SharedString;
use irori_settings_schema::{FpsLimitMethod, HudOrientation, HudVsync};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::str_slice_index;

use crate::perf_studio::actions::PerfSnapshot;
use crate::perf_studio::descriptors::{find_str_choice, find_str_choice_by_row};
use crate::perf_studio::rows::{
    gamescope_resolution_label, hud_position_label, spoof_label, vsync_label,
};
use crate::perf_studio::{
    AFMF_MIN_FPS, FrameGenMethod, GAMESCOPE_REFRESH_RATES, GAMESCOPE_RESOLUTIONS,
    GAMESCOPE_SCALERS, LSFG_MULTIPLIERS, MAKO_TARGET_FPS, OPTI_SPOOF_STATES, OptiFsr4Mode, PerfRow,
    STUDIO_HUD_POSITIONS, STUDIO_HUD_PRESETS, active_frame_gen_method, active_opti_fsr4,
    fps_cap_options, frame_gen_method_label, hud_preset_label,
};
use irori_ui_bigpicture::quick_types::BG_FPS_CAPS;
use irori_ui_bigpicture::row_helpers::slice_index;
use irori_ui_bigpicture::types::{PerfChoiceRow, fps_cap_label};

fn t_list(keys: &[&str]) -> Vec<SharedString> {
    keys.iter().map(|k| t(k)).collect()
}

fn map_opts<T: Copy>(items: &[T], f: impl Fn(T) -> SharedString) -> Vec<SharedString> {
    items.iter().copied().map(f).collect()
}

pub(crate) trait PerfChoiceRowExt: Sized {
    fn from_perf_row(row: &PerfRow) -> Option<Self>;
    fn title(self) -> SharedString;
    fn current_index(self, snap: &PerfSnapshot) -> usize;
    fn option_labels(self) -> Vec<SharedString>;
}

impl PerfChoiceRowExt for PerfChoiceRow {
    fn from_perf_row(row: &PerfRow) -> Option<Self> {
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
            PerfRow::GamescopeSharpness => Self::GamescopeSharpness,
            PerfRow::GamescopeRefreshRate => Self::GamescopeRefreshRate,
            PerfRow::GamescopeFrameGenQuality => Self::GamescopeFrameGenQuality,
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

    fn title(self) -> SharedString {
        if let Some(spec) = find_str_choice(self) {
            return spec.label();
        }
        let key = match self {
            Self::FpsLimit => "bigpicture.perf.fps_limit",
            Self::FpsLimitMethod => "bigpicture.perf.fps_method",
            Self::HudPreset => "bigpicture.perf.preset",
            Self::HudPosition => "bigpicture.perf.position",
            Self::HudOrientation => "bigpicture.perf.orientation",
            Self::FgMethod => "bigpicture.perf.method",
            Self::LsfgMultiplier => "bigpicture.perf.multiplier",
            Self::MakoTargetFps => "bigpicture.perf.target_fps",
            Self::AfmfMinFps => "bigpicture.perf.min_fps",
            Self::GamescopeUpscale => "bigpicture.perf.upscaling",
            Self::GamescopeResolution => "bigpicture.perf.gs_resolution",
            Self::GamescopeSharpness => "bigpicture.perf.sharpness",
            Self::GamescopeRefreshRate => "bigpicture.perf.gs_refresh_rate",
            Self::GamescopeFrameGenQuality => "bigpicture.perf.gs_frame_gen_quality",
            Self::OptiChannel => "bigpicture.perf.opti_channel",
            Self::OptiSpoofDxgi => "bigpicture.perf.opti_spoof_dxgi",
            Self::OptiSpoofStreamline => "bigpicture.perf.opti_spoof_streamline",
            Self::BgFpsCap => "bigpicture.perf.bg_fps",
            Self::Vsync => return SharedString::new_static("VSync"),
            Self::OptiFsr4Mode => return SharedString::new_static("FSR 4"),
            Self::OptiReflex => return SharedString::new_static("NVIDIA Reflex"),
            Self::OptiLatencyFlex => return SharedString::new_static("LatencyFlex"),
            _ => return SharedString::default(),
        };
        t(key)
    }

    fn current_index(self, snap: &PerfSnapshot) -> usize {
        if let Some(spec) = find_str_choice(self) {
            return str_slice_index(spec.options, spec.get(snap));
        }
        let (hud, lsfg, gs, opti) = (
            &snap.hud_profile,
            &snap.lsfg,
            &snap.gamescope,
            &snap.optiscaler,
        );
        match self {
            Self::FpsLimit => slice_index(&fps_cap_options(hud.fps_limit), &hud.fps_limit),
            Self::Vsync => slice_index(&HudVsync::ALL, &hud.vsync),
            Self::FpsLimitMethod => usize::from(hud.fps_limit_method == FpsLimitMethod::Late),
            Self::HudPreset => slice_index(&STUDIO_HUD_PRESETS, &hud.preset),
            Self::HudPosition => slice_index(&STUDIO_HUD_POSITIONS, &hud.position),
            Self::HudOrientation => usize::from(hud.orientation == HudOrientation::Horizontal),
            Self::FgMethod => slice_index(
                &FrameGenMethod::LINUX_STUDIO,
                &active_frame_gen_method(lsfg, &snap.afmf),
            ),
            Self::LsfgMultiplier => slice_index(&LSFG_MULTIPLIERS, &lsfg.multiplier.clamp(2, 4)),
            Self::MakoTargetFps => slice_index(&MAKO_TARGET_FPS, &lsfg.target_fps.max(60)),
            Self::AfmfMinFps => slice_index(&AFMF_MIN_FPS, &snap.afmf.min_fps),
            Self::GamescopeUpscale => str_slice_index(
                &GAMESCOPE_SCALERS,
                if gs.enable_upscaling {
                    gs.upscale_method.as_str()
                } else {
                    ""
                },
            ),
            Self::GamescopeResolution => GAMESCOPE_RESOLUTIONS
                .iter()
                .position(|&(w, h)| w == gs.game_width.trim() && h == gs.game_height.trim())
                .unwrap_or(0),
            Self::GamescopeSharpness => gs.sharpness.trim().parse::<usize>().unwrap_or(5).min(20),
            Self::GamescopeRefreshRate => {
                slice_index(&GAMESCOPE_REFRESH_RATES, &gs.parsed_refresh_rate())
            }
            Self::GamescopeFrameGenQuality => {
                usize::from(gs.effective_frame_gen_quality().saturating_sub(1))
            }
            Self::OptiFsr4Mode => slice_index(
                &OptiFsr4Mode::ALL,
                &active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    opti.force_fsr4_i8,
                    opti.fsr4_gpu_mode,
                ),
            ),
            Self::OptiChannel => usize::from(opti.channel.eq_ignore_ascii_case("nightly")),
            Self::OptiReflex => usize::from(opti.force_reflex.min(2)),
            Self::OptiLatencyFlex => match (opti.force_latency_flex, opti.latency_flex_mode) {
                (false, _) => 0,
                (true, 1) => 2,
                (true, _) => 1,
            },
            Self::OptiSpoofDxgi => slice_index(&OPTI_SPOOF_STATES, &opti.spoof_dxgi),
            Self::OptiSpoofStreamline => slice_index(&OPTI_SPOOF_STATES, &opti.streamline_spoofing),
            Self::BgFpsCap => slice_index(&BG_FPS_CAPS, &snap.bg_fps_cap),
            _ => 0,
        }
    }

    fn option_labels(self) -> Vec<SharedString> {
        if let Some(spec) = find_str_choice(self) {
            return map_opts(spec.options, spec.format);
        }
        let off = || t("bigpicture.toggle.off");
        match self {
            Self::FpsLimit => map_opts(&fps_cap_options(None), fps_cap_label),
            Self::Vsync => map_opts(&HudVsync::ALL, vsync_label),
            Self::FpsLimitMethod => t_list(&[
                "bigpicture.perf.fps_method_early",
                "bigpicture.perf.fps_method_late",
            ]),
            Self::HudPreset => map_opts(&STUDIO_HUD_PRESETS, hud_preset_label),
            Self::HudPosition => map_opts(&STUDIO_HUD_POSITIONS, hud_position_label),
            Self::HudOrientation => {
                t_list(&["bigpicture.perf.vertical", "bigpicture.perf.horizontal"])
            }
            Self::FgMethod => map_opts(&FrameGenMethod::LINUX_STUDIO, frame_gen_method_label),
            Self::LsfgMultiplier => vec!["2x".into(), "3x".into(), "4x".into()],
            Self::MakoTargetFps => map_opts(&MAKO_TARGET_FPS, |f| format!("{f} FPS").into()),
            Self::AfmfMinFps => map_opts(&AFMF_MIN_FPS, |f| {
                if f == 0 {
                    off()
                } else {
                    format!("{f} FPS").into()
                }
            }),
            Self::GamescopeUpscale => map_opts(&GAMESCOPE_SCALERS, |s| {
                if s.is_empty() {
                    off()
                } else {
                    s.to_uppercase().into()
                }
            }),
            Self::GamescopeResolution => map_opts(&GAMESCOPE_RESOLUTIONS, |(w, h)| {
                gamescope_resolution_label(w, h)
            }),
            Self::GamescopeSharpness => (0u8..=20)
                .map(|v| SharedString::from(format!("{v}")))
                .collect(),
            Self::GamescopeRefreshRate => map_opts(&GAMESCOPE_REFRESH_RATES, |hz| match hz {
                Some(v) => SharedString::from(format!("{v} Hz")),
                None => t("bigpicture.perf.auto"),
            }),
            Self::GamescopeFrameGenQuality => (1u8..=10)
                .map(irori_ui_dialogs::gamescope_cards::format_frame_gen_quality)
                .collect(),
            Self::OptiFsr4Mode => map_opts(&OptiFsr4Mode::ALL, |m| {
                m.brand_name().map_or_else(off, SharedString::new_static)
            }),
            Self::OptiChannel => vec!["Stable".into(), "Nightly".into()],
            Self::OptiReflex => t_list(&[
                "bigpicture.perf.auto",
                "bigpicture.toggle.off",
                "bigpicture.toggle.on",
            ]),
            Self::OptiLatencyFlex => t_list(&[
                "bigpicture.toggle.off",
                "bigpicture.perf.conservative",
                "bigpicture.perf.aggressive",
            ]),
            Self::OptiSpoofDxgi | Self::OptiSpoofStreamline => {
                map_opts(&OPTI_SPOOF_STATES, spoof_label)
            }
            Self::BgFpsCap => map_opts(&BG_FPS_CAPS, |cap| fps_cap_label((cap > 0).then_some(cap))),
            _ => Vec::new(),
        }
    }
}
