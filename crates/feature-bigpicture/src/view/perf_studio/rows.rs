//! Row label, value formatting, and section headings for `Overlay::PerfStudio`.

use gpui_kit::SharedString;
use irori_core::{HudOrientation, HudPosition, HudVsync};
use irori_ui::i18n::{t, t_args};
use irori_ui::perf::perf_domain::{
    fg_input_brand, fg_output_brand, gamescope_resolution_preset, low_latency_brand, upscaler_brand,
};

use super::actions::PerfSnapshot;
use super::descriptors::{
    find_bool_row, find_hud_metric_row, find_percent_row, find_str_choice_by_row,
};
use super::{
    PerfRow, PerfScope, PerfTab, active_frame_gen_method, active_opti_fsr4, frame_gen_method_label,
    has_gamescope_bin, has_mangohud_bin, hud_preset_label,
};
use crate::view::BigPictureView;

/// Value presentation of a single row in the Studio's left control list.
pub(crate) enum RowControl {
    Toggle(bool),
    DisabledToggle {
        on: bool,
        reason: SharedString,
    },
    Stepper {
        label: SharedString,
        /// Optional `0.0..=1.0` fill bar for numeric percentage controls.
        fill: Option<f32>,
    },
    Action {
        label: SharedString,
        installed: bool,
    },
}

pub(crate) fn gamescope_resolution_label(width: &str, height: &str) -> SharedString {
    if let Some(preset) = gamescope_resolution_preset(width, height) {
        return SharedString::new_static(preset);
    }
    let w = width.trim();
    let h = height.trim();
    if !w.is_empty() && !h.is_empty() {
        SharedString::from(format!("{w}×{h}"))
    } else {
        t("bigpicture.perf.auto")
    }
}

pub(crate) fn vsync_label(vsync: HudVsync) -> SharedString {
    t(match vsync {
        HudVsync::Default => "bigpicture.perf.vsync_default",
        HudVsync::Off => "bigpicture.toggle.off",
        HudVsync::On => "bigpicture.toggle.on",
        HudVsync::Adaptive => "bigpicture.perf.vsync_adaptive",
        HudVsync::Mailbox => "bigpicture.perf.vsync_mailbox",
    })
}

pub(crate) fn hud_position_label(pos: HudPosition) -> SharedString {
    t(match pos {
        HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
        HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
        HudPosition::TopRight => "bigpicture.perf.pos.top_right",
        HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
        HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
        HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
        HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
        HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
    })
}

pub(crate) fn mako_scaler_label(raw: &str) -> SharedString {
    if raw.trim().is_empty() {
        t("bigpicture.toggle.off")
    } else {
        raw.to_uppercase().into()
    }
}

pub(crate) fn afmf_mode_label(raw: &str) -> SharedString {
    match raw {
        "quality" => t("bigpicture.perf.quality"),
        "performance" => t("bigpicture.perf.performance"),
        _ => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn afmf_search_label(raw: &str) -> SharedString {
    match raw {
        "standard" => t("bigpicture.perf.standard"),
        "high" => t("bigpicture.perf.high"),
        _ => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn gamescope_window_label(raw: &str) -> SharedString {
    match raw {
        "borderless" => t("bigpicture.perf.borderless"),
        "windowed" => t("bigpicture.perf.windowed"),
        _ => t("bigpicture.perf.fullscreen"),
    }
}

pub(crate) fn proxy_dll_label(raw: &str) -> SharedString {
    if raw.trim().is_empty() {
        SharedString::new_static("dxgi.dll")
    } else {
        SharedString::from(raw.to_owned())
    }
}

fn gated_toggle(available: bool, on: bool, missing_key: &'static str) -> RowControl {
    if available || on {
        RowControl::Toggle(on)
    } else {
        RowControl::DisabledToggle {
            on: false,
            reason: t(missing_key),
        }
    }
}

fn stepper(label: SharedString) -> RowControl {
    RowControl::Stepper { label, fill: None }
}

impl BigPictureView {
    pub(crate) fn perf_row_meta(
        &self,
        row: &PerfRow,
        snap: &PerfSnapshot,
    ) -> (SharedString, RowControl) {
        let p = &snap.hud_profile;
        if let Some(spec) = find_hud_metric_row(row) {
            return ((spec.label)(), RowControl::Toggle((spec.get)(p)));
        }
        if let Some(spec) = find_bool_row(row) {
            return ((spec.label)(), RowControl::Toggle((spec.get)(snap)));
        }
        if let Some(spec) = find_percent_row(row) {
            let v = (spec.get)(snap);
            let span = f32::from(100u8.saturating_sub(spec.min).max(1));
            return (
                (spec.label)(),
                RowControl::Stepper {
                    label: format!("{v}%").into(),
                    fill: Some(f32::from(v.saturating_sub(spec.min)) / span),
                },
            );
        }
        if let Some(spec) = find_str_choice_by_row(row) {
            return ((spec.label)(), stepper((spec.format)((spec.get)(snap))));
        }

        match row {
            PerfRow::SteamApply => (
                t("bigpicture.perf.steam_apply"),
                RowControl::Action {
                    label: t("bigpicture.perf.steam_apply_btn"),
                    installed: false,
                },
            ),
            PerfRow::HudEnabled => (
                t("bigpicture.perf.hud"),
                gated_toggle(
                    !cfg!(target_os = "linux") || has_mangohud_bin(),
                    snap.hud_enabled,
                    "bigpicture.perf.mangohud_missing",
                ),
            ),
            PerfRow::HudCustomize => {
                let count = super::hud_customizer::active_hud_metric_count(p);
                (
                    t("bigpicture.perf.customize_hud"),
                    RowControl::Action {
                        label: t_args(
                            "bigpicture.perf.hud_metric_count",
                            &[("count", &count.to_string())],
                        ),
                        installed: false,
                    },
                )
            }
            PerfRow::HudPreset => (
                t("bigpicture.perf.preset"),
                stepper(hud_preset_label(p.preset)),
            ),
            PerfRow::HudPosition => (
                t("bigpicture.perf.position"),
                stepper(hud_position_label(p.position)),
            ),
            PerfRow::HudOrientation => (
                t("bigpicture.perf.orientation"),
                stepper(t(match p.orientation {
                    HudOrientation::Vertical => "bigpicture.perf.vertical",
                    HudOrientation::Horizontal => "bigpicture.perf.horizontal",
                })),
            ),
            PerfRow::FpsLimit => (
                t("bigpicture.perf.fps_limit"),
                stepper(match p.fps_limit {
                    Some(fps) => format!("{fps} FPS").into(),
                    None => t("bigpicture.quick.fps_uncapped"),
                }),
            ),
            PerfRow::FpsLimitMethod => (
                t("bigpicture.perf.fps_method"),
                stepper(t(match p.fps_limit_method {
                    irori_core::FpsLimitMethod::Early => "bigpicture.perf.fps_method_early",
                    irori_core::FpsLimitMethod::Late => "bigpicture.perf.fps_method_late",
                })),
            ),
            PerfRow::Vsync => ("VSync".into(), stepper(vsync_label(p.vsync))),
            PerfRow::FontScale => {
                let pct = (p.font_scale * 100.0).round() as u32;
                (
                    t("bigpicture.perf.font_size"),
                    RowControl::Stepper {
                        label: format!("{pct}%").into(),
                        fill: Some((p.font_scale - 0.75) / 0.75),
                    },
                )
            }
            PerfRow::BgAlpha => {
                let pct = (p.background_alpha * 100.0).round() as u32;
                (
                    t("bigpicture.perf.opacity"),
                    RowControl::Stepper {
                        label: format!("{pct}%").into(),
                        fill: Some(p.background_alpha),
                    },
                )
            }
            PerfRow::FgMethod => (
                t("bigpicture.perf.method"),
                stepper(frame_gen_method_label(active_frame_gen_method(
                    &snap.lsfg, &snap.afmf,
                ))),
            ),
            PerfRow::FgInstall(kind) => (
                t_args("bigpicture.perf.install_tool", &[("name", kind.label())]),
                RowControl::Action {
                    label: t("bigpicture.perf.install"),
                    installed: false,
                },
            ),
            PerfRow::LsfgMultiplier => (
                t("bigpicture.perf.multiplier"),
                stepper(format!("{}x", snap.lsfg.multiplier.clamp(2, 4)).into()),
            ),
            PerfRow::MakoTargetFps => (
                t("bigpicture.perf.target_fps"),
                stepper(format!("{} FPS", snap.lsfg.target_fps.max(60)).into()),
            ),
            PerfRow::AfmfMinFps => (
                t("bigpicture.perf.min_fps"),
                stepper(if snap.afmf.min_fps == 0 {
                    t("bigpicture.toggle.off")
                } else {
                    format!("{} FPS", snap.afmf.min_fps).into()
                }),
            ),
            PerfRow::VkBasaltEnabled => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.availability.available);
                (
                    "vkBasalt".into(),
                    gated_toggle(
                        available,
                        snap.vkbasalt.enabled,
                        "bigpicture.perf.vkbasalt_missing",
                    ),
                )
            }
            PerfRow::ShaderPack(pack) => {
                let installed = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.installed_packs.contains(pack));
                (
                    pack.spec().name.into(),
                    RowControl::Action {
                        label: t(if installed {
                            "bigpicture.perf.installed"
                        } else {
                            "bigpicture.perf.install"
                        }),
                        installed,
                    },
                )
            }
            PerfRow::FxShader(name) => {
                let active = snap.vkbasalt.effects.iter().any(|e| e == name);
                (name.clone().into(), RowControl::Toggle(active))
            }
            PerfRow::GamescopeEnabled => (
                "Gamescope".into(),
                gated_toggle(
                    !cfg!(target_os = "linux") || has_gamescope_bin(),
                    snap.gamescope.is_enabled(),
                    "bigpicture.perf.gamescope_missing",
                ),
            ),
            PerfRow::OptiInstall => {
                let st = self.perf_studio.as_ref();
                let installed = st.is_some_and(|s| s.optiscaler_installed == Some(true));
                let enabled = st.is_some_and(|s| s.optiscaler_enabled == Some(true));
                let version = st.and_then(|s| s.optiscaler_version.clone());
                let manual = st.is_some_and(|s| {
                    s.optiscaler_unmanaged == Some(irori_services::ExistingDllKind::Optiscaler)
                });
                let label = if installed {
                    if enabled {
                        version.unwrap_or_else(|| t("bigpicture.perf.installed"))
                    } else {
                        t("bigpicture.toggle.off")
                    }
                } else if manual {
                    t("bigpicture.perf.opti_manual")
                } else {
                    t("bigpicture.perf.install")
                };
                (
                    "OptiScaler".into(),
                    RowControl::Action {
                        label,
                        installed: installed && enabled,
                    },
                )
            }
            PerfRow::GamescopeUpscale => {
                let label = if !snap.gamescope.enable_upscaling
                    || snap.gamescope.upscale_method.trim().is_empty()
                {
                    t("bigpicture.toggle.off")
                } else {
                    snap.gamescope.upscale_method.to_uppercase().into()
                };
                (t("bigpicture.perf.upscaling"), stepper(label))
            }
            PerfRow::GamescopeResolution => (
                t("bigpicture.perf.gs_resolution"),
                stepper(gamescope_resolution_label(
                    &snap.gamescope.game_width,
                    &snap.gamescope.game_height,
                )),
            ),
            PerfRow::OptiFsr4Mode => {
                let mode = active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    snap.optiscaler.force_fsr4_i8,
                    snap.optiscaler.fsr4_gpu_mode,
                );
                let label = match mode.brand_name() {
                    Some(brand) => SharedString::new_static(brand),
                    None => t("bigpicture.toggle.off"),
                };
                ("FSR 4".into(), stepper(label))
            }
            PerfRow::OptiChannel => (
                t("bigpicture.perf.opti_channel"),
                stepper(if snap.optiscaler.channel.eq_ignore_ascii_case("nightly") {
                    "Nightly".into()
                } else {
                    "Stable".into()
                }),
            ),
            PerfRow::OptiReflex => (
                "NVIDIA Reflex".into(),
                stepper(match snap.optiscaler.force_reflex {
                    1 => t("bigpicture.toggle.off"),
                    2 => t("bigpicture.toggle.on"),
                    _ => t("bigpicture.perf.auto"),
                }),
            ),
            PerfRow::OptiLatencyFlex => (
                "LatencyFlex".into(),
                stepper(if !snap.optiscaler.force_latency_flex {
                    t("bigpicture.toggle.off")
                } else if snap.optiscaler.latency_flex_mode == 1 {
                    t("bigpicture.perf.aggressive")
                } else {
                    t("bigpicture.perf.conservative")
                }),
            ),
            PerfRow::OptiSpoofDxgi => (
                t("bigpicture.perf.opti_spoof_dxgi"),
                stepper(spoof_label(snap.optiscaler.spoof_dxgi)),
            ),
            PerfRow::OptiSpoofStreamline => (
                t("bigpicture.perf.opti_spoof_streamline"),
                stepper(spoof_label(snap.optiscaler.streamline_spoofing)),
            ),
            PerfRow::GameMode => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.gamemode_available);
                (
                    "GameMode".into(),
                    gated_toggle(
                        !cfg!(target_os = "linux") || available,
                        snap.game_mode,
                        "bigpicture.perf.gamemode_missing",
                    ),
                )
            }
            PerfRow::AmdAntiLag => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.mesa_anti_lag_available);
                (
                    t("bigpicture.perf.amd_anti_lag"),
                    gated_toggle(
                        available,
                        snap.amd_anti_lag,
                        "bigpicture.perf.amd_anti_lag_missing",
                    ),
                )
            }
            PerfRow::BgMute => (
                t("bigpicture.perf.bg_mute"),
                RowControl::Toggle(snap.bg_mute),
            ),
            PerfRow::BgFpsCap => (
                t("bigpicture.perf.bg_fps"),
                stepper(if snap.bg_fps_cap == 0 {
                    t("bigpicture.quick.fps_uncapped")
                } else {
                    format!("{} FPS", snap.bg_fps_cap).into()
                }),
            ),
            PerfRow::BgPausePlaytime => (
                t("bigpicture.perf.bg_pause"),
                RowControl::Toggle(snap.bg_pause_playtime),
            ),
            // Covered by descriptor tables above.
            PerfRow::MetricFps
            | PerfRow::MetricFrametimeGraph
            | PerfRow::MetricFps1Low
            | PerfRow::MetricGpu
            | PerfRow::MetricCpu
            | PerfRow::MetricRam
            | PerfRow::MetricBattery
            | PerfRow::LsfgFlowScale
            | PerfRow::LsfgPerfMode
            | PerfRow::MakoAdaptive
            | PerfRow::MakoScalingMethod
            | PerfRow::MakoScalingSharpness
            | PerfRow::MakoUltraPerf
            | PerfRow::AfmfMode
            | PerfRow::AfmfSearch
            | PerfRow::AfmfPacing
            | PerfRow::AfmfHudDetect
            | PerfRow::VkCas
            | PerfRow::VkFxaa
            | PerfRow::VkSmaa
            | PerfRow::VkDls
            | PerfRow::GamescopeHdr
            | PerfRow::GamescopeWindow
            | PerfRow::OptiProxyDll
            | PerfRow::OptiPatcher
            | PerfRow::OptiDx12Upscaler
            | PerfRow::OptiDx11Upscaler
            | PerfRow::OptiLowLatency
            | PerfRow::OptiFgInput
            | PerfRow::OptiFgOutput
            | PerfRow::OptiMlfgRdna3
            | PerfRow::XessUpgrade
            | PerfRow::MesaGlthread => (SharedString::default(), RowControl::Toggle(false)),
        }
    }
}

pub(crate) fn section_heading_before(
    tab: PerfTab,
    scope: &PerfScope,
    row: &PerfRow,
    prev: Option<&PerfRow>,
) -> Option<SharedString> {
    match (tab, row, prev) {
        (PerfTab::Hud, PerfRow::MetricFps, _) => Some(t("bigpicture.perf.section.metrics")),
        (PerfTab::PostFx, PerfRow::ShaderPack(_), Some(PerfRow::VkDls)) => {
            Some(t("bigpicture.perf.section.packs"))
        }
        (PerfTab::PostFx, PerfRow::FxShader(_), Some(PerfRow::ShaderPack(_))) => {
            Some(t("bigpicture.perf.section.shaders"))
        }
        (PerfTab::Upscaling, PerfRow::GamescopeEnabled, _) => Some("Gamescope".into()),
        (PerfTab::Upscaling, PerfRow::OptiDx12Upscaler, _) => Some("OptiScaler".into()),
        (PerfTab::System, PerfRow::BgMute, _) => Some(t(match scope {
            PerfScope::Global => "bigpicture.perf.section.background",
            PerfScope::Game(_, _) => "bigpicture.perf.section.background_global",
        })),
        _ => None,
    }
}

pub(crate) fn upscaler_label(raw: &str) -> SharedString {
    match upscaler_brand(raw) {
        Some(brand) => SharedString::new_static(brand),
        None => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn low_latency_label(raw: &str) -> SharedString {
    match low_latency_brand(raw) {
        Some(brand) => SharedString::new_static(brand),
        None => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn spoof_label(val: Option<bool>) -> SharedString {
    match val {
        None => t("bigpicture.perf.auto"),
        Some(true) => t("bigpicture.toggle.on"),
        Some(false) => t("bigpicture.toggle.off"),
    }
}

pub(crate) fn fg_input_label(raw: &str) -> SharedString {
    if raw.trim().eq_ignore_ascii_case("nofg") {
        t("bigpicture.perf.opti_no_fg")
    } else if let Some(brand) = fg_input_brand(raw) {
        SharedString::new_static(brand)
    } else {
        t("bigpicture.perf.auto")
    }
}

pub(crate) fn fg_output_label(raw: &str) -> SharedString {
    if raw.trim().eq_ignore_ascii_case("nofg") {
        t("bigpicture.perf.opti_no_fg")
    } else if let Some(brand) = fg_output_brand(raw) {
        SharedString::new_static(brand)
    } else {
        t("bigpicture.perf.auto")
    }
}
