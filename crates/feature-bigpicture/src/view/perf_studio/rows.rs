//! Row label, value formatting, and section headings for `Overlay::PerfStudio`.

use gpui_kit::SharedString;
use irori_core::{HudOrientation, HudPosition, HudPreset, HudVsync};
use irori_ui::i18n::{t, t_args};

use super::actions::PerfSnapshot;
use super::{
    OptiFsr4Mode, PerfRow, PerfScope, PerfTab, active_frame_gen_method, active_opti_fsr4,
    has_gamescope_bin, has_mangohud_bin,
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
    let w = width.trim();
    let h = height.trim();
    match (w, h) {
        ("", "") => t("bigpicture.perf.auto"),
        ("1280", "720") => SharedString::from("720p (1280×720)"),
        ("1600", "900") => SharedString::from("900p (1600×900)"),
        ("1920", "1080") => SharedString::from("1080p (1920×1080)"),
        ("2560", "1440") => SharedString::from("1440p (2560×1440)"),
        (w, h) if !w.is_empty() && !h.is_empty() => SharedString::from(format!("{w}×{h}")),
        _ => t("bigpicture.perf.auto"),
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

impl BigPictureView {
    pub(crate) fn perf_row_meta(
        &self,
        row: &PerfRow,
        snap: &PerfSnapshot,
    ) -> (SharedString, RowControl) {
        let p = &snap.hud_profile;
        match row {
            PerfRow::SteamApply => (
                t("bigpicture.perf.steam_apply"),
                RowControl::Action {
                    label: t("bigpicture.perf.steam_apply_btn"),
                    installed: false,
                },
            ),
            PerfRow::RtssInstall => (
                t("bigpicture.perf.rtss_install"),
                RowControl::Action {
                    label: t("bigpicture.perf.install"),
                    installed: self
                        .perf_studio
                        .as_ref()
                        .is_some_and(|s| s.rtss_status.installed),
                },
            ),
            PerfRow::HudEnabled => {
                let rtss = self.perf_studio.as_ref().map(|s| &s.rtss_status);
                let ctrl = if cfg!(target_os = "linux") && !has_mangohud_bin() && !snap.hud_enabled
                {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.mangohud_missing"),
                    }
                } else if cfg!(target_os = "windows")
                    && !snap.hud_enabled
                    && rtss.is_some_and(|r| r.elevation_blocked)
                {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.rtss_uac_conflict"),
                    }
                } else if cfg!(target_os = "windows")
                    && !snap.hud_enabled
                    && rtss.is_some_and(|r| !r.installed)
                {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.rtss_missing"),
                    }
                } else {
                    RowControl::Toggle(snap.hud_enabled)
                };
                (t("bigpicture.perf.hud"), ctrl)
            }
            PerfRow::HudCustomize => {
                let count = super::hud_customizer::active_hud_metric_count(p);
                (
                    t("bigpicture.perf.customize_hud"),
                    RowControl::Action {
                        label: irori_ui::i18n::t_args(
                            "bigpicture.perf.hud_metric_count",
                            &[("count", &count.to_string())],
                        ),
                        installed: false,
                    },
                )
            }
            PerfRow::HudPreset => {
                let name = t(match p.preset {
                    HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
                    HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
                    HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
                    HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
                    HudPreset::Custom => "bigpicture.perf.preset_custom_v",
                    HudPreset::CustomHorizontal => "bigpicture.perf.preset_custom_h",
                });
                (
                    t("bigpicture.perf.preset"),
                    RowControl::Stepper {
                        label: name,
                        fill: None,
                    },
                )
            }
            PerfRow::HudPosition => {
                let pos = t(match p.position {
                    HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
                    HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
                    HudPosition::TopRight => "bigpicture.perf.pos.top_right",
                    HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
                    HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
                    HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
                    HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
                    HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
                });
                (
                    t("bigpicture.perf.position"),
                    RowControl::Stepper {
                        label: pos,
                        fill: None,
                    },
                )
            }
            PerfRow::HudOrientation => (
                t("bigpicture.perf.orientation"),
                RowControl::Stepper {
                    label: t(match p.orientation {
                        HudOrientation::Vertical => "bigpicture.perf.vertical",
                        HudOrientation::Horizontal => "bigpicture.perf.horizontal",
                    }),
                    fill: None,
                },
            ),
            PerfRow::FpsLimit => (
                t("bigpicture.perf.fps_limit"),
                RowControl::Stepper {
                    label: match p.fps_limit {
                        Some(fps) => format!("{fps} FPS").into(),
                        None => t("bigpicture.quick.fps_uncapped"),
                    },
                    fill: None,
                },
            ),
            PerfRow::FpsLimitMethod => (
                t("bigpicture.perf.fps_method"),
                RowControl::Stepper {
                    label: t(match p.fps_limit_method {
                        irori_core::FpsLimitMethod::Early => "bigpicture.perf.fps_method_early",
                        irori_core::FpsLimitMethod::Late => "bigpicture.perf.fps_method_late",
                    }),
                    fill: None,
                },
            ),
            PerfRow::RtssFramePacing => (
                t("bigpicture.perf.fps_method"),
                RowControl::Stepper {
                    label: t(match snap.rtss_frame_pacing {
                        irori_core::RtssFramePacing::Async => "bigpicture.perf.rtss_pacing_default",
                        irori_core::RtssFramePacing::FrontEdge => {
                            "bigpicture.perf.rtss_pacing_smoother"
                        }
                        irori_core::RtssFramePacing::BackEdge => {
                            "bigpicture.perf.rtss_pacing_lower_latency"
                        }
                        irori_core::RtssFramePacing::Reflex => "bigpicture.perf.rtss_pacing_reflex",
                    }),
                    fill: None,
                },
            ),
            PerfRow::RtssMaxPrecision => (
                t("bigpicture.perf.rtss_max_precision"),
                RowControl::Toggle(snap.rtss_max_precision),
            ),
            PerfRow::Vsync => (
                "VSync".into(),
                RowControl::Stepper {
                    label: vsync_label(p.vsync),
                    fill: None,
                },
            ),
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
            PerfRow::MetricFps => (
                t("bigpicture.perf.metric.fps_counter"),
                RowControl::Toggle(p.fps || p.frametime),
            ),
            PerfRow::MetricFrametimeGraph => (
                t("bigpicture.perf.metric.frametime_graph"),
                RowControl::Toggle(p.frame_timing),
            ),
            PerfRow::MetricFps1Low => (
                t("bigpicture.perf.metric.fps_low"),
                RowControl::Toggle(p.fps_1_low),
            ),
            PerfRow::MetricGpu => (
                t("bigpicture.perf.metric.gpu"),
                RowControl::Toggle(p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram),
            ),
            PerfRow::MetricCpu => (
                t("bigpicture.perf.metric.cpu"),
                RowControl::Toggle(p.cpu_stats || p.cpu_temp),
            ),
            PerfRow::MetricRam => ("RAM".into(), RowControl::Toggle(p.ram)),
            PerfRow::MetricBattery => (
                t("bigpicture.perf.metric.battery"),
                RowControl::Toggle(p.device_battery || p.gamepad_battery),
            ),
            PerfRow::FgMethod => (
                t("bigpicture.perf.method"),
                RowControl::Stepper {
                    label: active_frame_gen_method(&snap.lsfg, &snap.afmf).label(),
                    fill: None,
                },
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
                RowControl::Stepper {
                    label: format!("{}x", snap.lsfg.multiplier.clamp(2, 4)).into(),
                    fill: None,
                },
            ),
            PerfRow::LsfgFlowScale => {
                let v = if snap.lsfg.flow_scale == 0 {
                    100
                } else {
                    snap.lsfg.flow_scale
                };
                (
                    t("bigpicture.perf.flow_scale"),
                    RowControl::Stepper {
                        label: format!("{v}%").into(),
                        fill: Some(f32::from(v.saturating_sub(25)) / 75.0),
                    },
                )
            }
            PerfRow::LsfgPerfMode => (
                t("bigpicture.perf.perf_mode"),
                RowControl::Toggle(snap.lsfg.performance_mode),
            ),
            PerfRow::MakoAdaptive => (
                t("bigpicture.perf.adaptive"),
                RowControl::Toggle(snap.lsfg.adaptive_mode),
            ),
            PerfRow::MakoTargetFps => (
                t("bigpicture.perf.target_fps"),
                RowControl::Stepper {
                    label: format!("{} FPS", snap.lsfg.target_fps.max(60)).into(),
                    fill: None,
                },
            ),
            PerfRow::MakoScalingMethod => {
                let label = if snap.lsfg.scaling_method.trim().is_empty() {
                    t("bigpicture.toggle.off")
                } else {
                    snap.lsfg.scaling_method.to_uppercase().into()
                };
                (
                    t("bigpicture.perf.spatial_scaling"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::MakoScalingSharpness => (
                t("bigpicture.perf.sharpness"),
                RowControl::Stepper {
                    label: format!("{}%", snap.lsfg.scaling_sharpness).into(),
                    fill: Some(f32::from(snap.lsfg.scaling_sharpness) / 100.0),
                },
            ),
            PerfRow::MakoUltraPerf => (
                t("bigpicture.perf.ultra_perf"),
                RowControl::Toggle(snap.lsfg.ultra_performance),
            ),
            PerfRow::AfmfMode => {
                let label = match snap.afmf.performance_mode.as_str() {
                    "quality" => t("bigpicture.perf.quality"),
                    "performance" => t("bigpicture.perf.performance"),
                    _ => t("bigpicture.perf.auto"),
                };
                (
                    t("bigpicture.perf.mode"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::AfmfSearch => {
                let label = match snap.afmf.search_mode.as_str() {
                    "standard" => t("bigpicture.perf.standard"),
                    "high" => t("bigpicture.perf.high"),
                    _ => t("bigpicture.perf.auto"),
                };
                (
                    t("bigpicture.perf.motion_search"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::AfmfPacing => (
                t("bigpicture.perf.frame_pacing"),
                RowControl::Toggle(snap.afmf.frame_pacing),
            ),
            PerfRow::AfmfMinFps => (
                t("bigpicture.perf.min_fps"),
                RowControl::Stepper {
                    label: if snap.afmf.min_fps == 0 {
                        t("bigpicture.toggle.off")
                    } else {
                        format!("{} FPS", snap.afmf.min_fps).into()
                    },
                    fill: None,
                },
            ),
            PerfRow::AfmfHudDetect => (
                t("bigpicture.perf.hud_detect"),
                RowControl::Toggle(snap.afmf.hud_detect),
            ),
            PerfRow::VkBasaltEnabled => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.availability.available);
                let ctrl = if available || snap.vkbasalt.enabled {
                    RowControl::Toggle(snap.vkbasalt.enabled)
                } else {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.vkbasalt_missing"),
                    }
                };
                ("vkBasalt".into(), ctrl)
            }
            PerfRow::VkCas => (
                t("bigpicture.perf.vk_cas"),
                RowControl::Stepper {
                    label: format!("{}%", snap.vkbasalt.cas).into(),
                    fill: Some(f32::from(snap.vkbasalt.cas) / 100.0),
                },
            ),
            PerfRow::VkFxaa => (
                t("bigpicture.perf.vk_fxaa"),
                RowControl::Stepper {
                    label: format!("{}%", snap.vkbasalt.fxaa).into(),
                    fill: Some(f32::from(snap.vkbasalt.fxaa) / 100.0),
                },
            ),
            PerfRow::VkSmaa => (
                t("bigpicture.perf.vk_smaa"),
                RowControl::Stepper {
                    label: format!("{}%", snap.vkbasalt.smaa).into(),
                    fill: Some(f32::from(snap.vkbasalt.smaa) / 100.0),
                },
            ),
            PerfRow::VkDls => (
                t("bigpicture.perf.vk_dls"),
                RowControl::Stepper {
                    label: format!("{}%", snap.vkbasalt.dls).into(),
                    fill: Some(f32::from(snap.vkbasalt.dls) / 100.0),
                },
            ),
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
            PerfRow::GamescopeEnabled => {
                let on = snap.gamescope.is_enabled();
                let ctrl = if !cfg!(target_os = "linux") || has_gamescope_bin() || on {
                    RowControl::Toggle(on)
                } else {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.gamescope_missing"),
                    }
                };
                ("Gamescope".into(), ctrl)
            }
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
                (
                    t("bigpicture.perf.upscaling"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::GamescopeResolution => (
                t("bigpicture.perf.gs_resolution"),
                RowControl::Stepper {
                    label: gamescope_resolution_label(
                        &snap.gamescope.game_width,
                        &snap.gamescope.game_height,
                    ),
                    fill: None,
                },
            ),
            PerfRow::GamescopeHdr => ("HDR".into(), RowControl::Toggle(snap.gamescope.enable_hdr)),
            PerfRow::GamescopeWindow => {
                let label = match snap.gamescope.window_type.as_str() {
                    "borderless" => t("bigpicture.perf.borderless"),
                    "windowed" => t("bigpicture.perf.windowed"),
                    _ => t("bigpicture.perf.fullscreen"),
                };
                (
                    t("bigpicture.perf.window"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::OptiProxyDll => {
                let label = if snap.optiscaler.proxy_dll.trim().is_empty() {
                    SharedString::new_static("dxgi.dll")
                } else {
                    SharedString::from(snap.optiscaler.proxy_dll.clone())
                };
                (
                    t("bigpicture.perf.opti_proxy_dll"),
                    RowControl::Stepper { label, fill: None },
                )
            }
            PerfRow::OptiPatcher => (
                t("bigpicture.perf.opti_patcher"),
                RowControl::Toggle(snap.optiscaler.enable_optipatcher),
            ),
            PerfRow::OptiDx12Upscaler => (
                t("bigpicture.perf.opti_dx12"),
                RowControl::Stepper {
                    label: upscaler_label(&snap.optiscaler.dx12_upscaler),
                    fill: None,
                },
            ),
            PerfRow::OptiDx11Upscaler => (
                t("bigpicture.perf.opti_dx11"),
                RowControl::Stepper {
                    label: upscaler_label(&snap.optiscaler.dx11_upscaler),
                    fill: None,
                },
            ),
            PerfRow::OptiFsr4Mode => {
                let mode = active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    snap.optiscaler.force_fsr4_i8,
                    snap.optiscaler.fsr4_gpu_mode,
                );
                let label = match mode {
                    OptiFsr4Mode::Off => t("bigpicture.toggle.off"),
                    OptiFsr4Mode::Rdna4 => SharedString::from("RDNA 4 (FP8)"),
                    OptiFsr4Mode::Rdna23 => SharedString::from("RDNA 2/3 (INT8)"),
                    OptiFsr4Mode::Int8Lite => SharedString::from("INT8 Lite"),
                };
                ("FSR 4".into(), RowControl::Stepper { label, fill: None })
            }
            PerfRow::XessUpgrade => (
                t("bigpicture.perf.xess_upgrade"),
                RowControl::Toggle(snap.xess_upgrade),
            ),
            PerfRow::OptiChannel => (
                t("bigpicture.perf.opti_channel"),
                RowControl::Stepper {
                    label: if snap.optiscaler.channel.eq_ignore_ascii_case("nightly") {
                        "Nightly".into()
                    } else {
                        "Stable".into()
                    },
                    fill: None,
                },
            ),
            PerfRow::OptiReflex => (
                "NVIDIA Reflex".into(),
                RowControl::Stepper {
                    label: match snap.optiscaler.force_reflex {
                        1 => t("bigpicture.toggle.off"),
                        2 => t("bigpicture.toggle.on"),
                        _ => t("bigpicture.perf.auto"),
                    },
                    fill: None,
                },
            ),
            PerfRow::OptiLowLatency => (
                t("bigpicture.perf.opti_low_latency"),
                RowControl::Stepper {
                    label: low_latency_label(&snap.optiscaler.low_latency_output),
                    fill: None,
                },
            ),
            PerfRow::OptiLatencyFlex => (
                "LatencyFlex".into(),
                RowControl::Stepper {
                    label: if !snap.optiscaler.force_latency_flex {
                        t("bigpicture.toggle.off")
                    } else if snap.optiscaler.latency_flex_mode == 1 {
                        t("bigpicture.perf.aggressive")
                    } else {
                        t("bigpicture.perf.conservative")
                    },
                    fill: None,
                },
            ),
            PerfRow::OptiSpoofDxgi => (
                t("bigpicture.perf.opti_spoof_dxgi"),
                RowControl::Stepper {
                    label: spoof_label(snap.optiscaler.spoof_dxgi),
                    fill: None,
                },
            ),
            PerfRow::OptiSpoofStreamline => (
                t("bigpicture.perf.opti_spoof_streamline"),
                RowControl::Stepper {
                    label: spoof_label(snap.optiscaler.streamline_spoofing),
                    fill: None,
                },
            ),
            PerfRow::OptiFgInput => (
                t("bigpicture.perf.opti_fg_input"),
                RowControl::Stepper {
                    label: fg_input_label(&snap.optiscaler.fg_input),
                    fill: None,
                },
            ),
            PerfRow::OptiFgOutput => (
                t("bigpicture.perf.opti_fg_output"),
                RowControl::Stepper {
                    label: fg_output_label(&snap.optiscaler.fg_output),
                    fill: None,
                },
            ),
            PerfRow::OptiMlfgRdna3 => (
                t("bigpicture.perf.opti_mlfg_rdna3"),
                RowControl::Toggle(snap.optiscaler.force_mlfg_rdna3),
            ),
            PerfRow::GameMode => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.gamemode_available);
                let ctrl = if !cfg!(target_os = "linux") || available || snap.game_mode {
                    RowControl::Toggle(snap.game_mode)
                } else {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.gamemode_missing"),
                    }
                };
                ("GameMode".into(), ctrl)
            }
            PerfRow::AmdAntiLag => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.mesa_anti_lag_available);
                let ctrl = if available || snap.amd_anti_lag {
                    RowControl::Toggle(snap.amd_anti_lag)
                } else {
                    RowControl::DisabledToggle {
                        on: false,
                        reason: t("bigpicture.perf.amd_anti_lag_missing"),
                    }
                };
                (t("bigpicture.perf.amd_anti_lag"), ctrl)
            }
            PerfRow::MesaGlthread => (
                t("bigpicture.perf.mesa_glthread"),
                RowControl::Toggle(snap.mesa_glthread),
            ),
            PerfRow::BgMute => (
                t("bigpicture.perf.bg_mute"),
                RowControl::Toggle(snap.bg_mute),
            ),
            PerfRow::BgFpsCap => (
                t("bigpicture.perf.bg_fps"),
                RowControl::Stepper {
                    label: if snap.bg_fps_cap == 0 {
                        t("bigpicture.quick.fps_uncapped")
                    } else {
                        format!("{} FPS", snap.bg_fps_cap).into()
                    },
                    fill: None,
                },
            ),
            PerfRow::BgPausePlaytime => (
                t("bigpicture.perf.bg_pause"),
                RowControl::Toggle(snap.bg_pause_playtime),
            ),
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
    match raw.trim().to_ascii_lowercase().as_str() {
        "xess" => SharedString::from("XeSS"),
        "fsr21" => SharedString::from("FSR 2.1"),
        "fsr22" => SharedString::from("FSR 2.2"),
        "fsr31" => SharedString::from("FSR 3.1"),
        "dlss" => SharedString::from("DLSS"),
        _ => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn low_latency_label(raw: &str) -> SharedString {
    match raw.trim().to_ascii_lowercase().as_str() {
        "antilagvk" | "anti_lag_vk" | "5" => SharedString::from("Anti-Lag Vk"),
        "antilag2" | "anti_lag_2" | "3" => SharedString::from("Anti-Lag 2"),
        "latencyflex" | "lfx" | "2" => SharedString::from("LatencyFlex"),
        "xell" | "4" => SharedString::from("XeLL"),
        _ => t("bigpicture.perf.auto"),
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
    match raw.trim().to_ascii_lowercase().as_str() {
        "nofg" => t("bigpicture.perf.opti_no_fg"),
        "dlssg" => SharedString::from("DLSS-G"),
        "fsrfg" => SharedString::from("FSR FG"),
        "xefg" => SharedString::from("XeFG"),
        "nukems" => SharedString::from("Nukems"),
        _ => t("bigpicture.perf.auto"),
    }
}

pub(crate) fn fg_output_label(raw: &str) -> SharedString {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nofg" => t("bigpicture.perf.opti_no_fg"),
        "optifg" => SharedString::from("OptiFG"),
        "fsrfg" => SharedString::from("FSR FG"),
        "nukems" => SharedString::from("Nukems"),
        _ => t("bigpicture.perf.auto"),
    }
}
