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

pub(super) fn on_off_label(on: bool) -> SharedString {
    t(if on {
        "bigpicture.toggle.on"
    } else {
        "bigpicture.toggle.off"
    })
}

pub(super) fn opti_reflex_label(val: u8) -> SharedString {
    t(match val {
        1 => "bigpicture.toggle.off",
        2 => "bigpicture.toggle.on",
        _ => "bigpicture.perf.auto",
    })
}

pub(super) fn opti_lflex_label(enabled: bool, mode: u8) -> SharedString {
    t(if !enabled {
        "bigpicture.toggle.off"
    } else if mode == 1 {
        "bigpicture.perf.aggressive"
    } else {
        "bigpicture.perf.conservative"
    })
}

pub(super) fn fps_or_uncapped(fps: u32) -> SharedString {
    if fps == 0 {
        t("bigpicture.quick.fps_uncapped")
    } else {
        format!("{fps} FPS").into()
    }
}

pub(crate) fn gamescope_resolution_label(width: &str, height: &str) -> SharedString {
    if let Some(preset) = gamescope_resolution_preset(width, height) {
        return SharedString::new_static(preset);
    }
    let (w, h) = (width.trim(), height.trim());
    if !w.is_empty() && !h.is_empty() {
        format!("{w}×{h}").into()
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
    t(match raw {
        "quality" => "bigpicture.perf.quality",
        "performance" => "bigpicture.perf.performance",
        _ => "bigpicture.perf.auto",
    })
}

pub(crate) fn afmf_search_label(raw: &str) -> SharedString {
    t(match raw {
        "standard" => "bigpicture.perf.standard",
        "high" => "bigpicture.perf.high",
        _ => "bigpicture.perf.auto",
    })
}

pub(crate) fn gamescope_window_label(raw: &str) -> SharedString {
    t(match raw {
        "borderless" => "bigpicture.perf.borderless",
        "windowed" => "bigpicture.perf.windowed",
        _ => "bigpicture.perf.fullscreen",
    })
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

fn pct_stepper(pct: u32, fill: f32) -> RowControl {
    RowControl::Stepper {
        label: format!("{pct}%").into(),
        fill: Some(fill),
    }
}

fn rtss_pacing_label(pacing: irori_core::RtssFramePacing) -> SharedString {
    t(match pacing {
        irori_core::RtssFramePacing::Async => "bigpicture.perf.rtss_pacing_default",
        irori_core::RtssFramePacing::FrontEdge => "bigpicture.perf.rtss_pacing_smoother",
        irori_core::RtssFramePacing::BackEdge => "bigpicture.perf.rtss_pacing_lower_latency",
        irori_core::RtssFramePacing::Reflex => "bigpicture.perf.rtss_pacing_reflex",
    })
}

impl BigPictureView {
    fn hud_enabled_row_control(&self, snap: &PerfSnapshot) -> RowControl {
        let rtss = self.perf_studio.as_ref().map(|s| &s.rtss_status);
        if cfg!(target_os = "windows")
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
            gated_toggle(
                !cfg!(target_os = "linux") || has_mangohud_bin(),
                snap.hud_enabled,
                "bigpicture.perf.mangohud_missing",
            )
        }
    }

    fn opti_install_row_meta(&self) -> (SharedString, RowControl) {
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
                pct_stepper(u32::from(v), f32::from(v.saturating_sub(spec.min)) / span),
            );
        }
        if let Some(spec) = find_str_choice_by_row(row) {
            return ((spec.label)(), stepper((spec.format)((spec.get)(snap))));
        }

        let st = self.perf_studio.as_ref();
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
                    installed: st.is_some_and(|s| s.rtss_status.installed),
                },
            ),
            PerfRow::HudEnabled => (t("bigpicture.perf.hud"), self.hud_enabled_row_control(snap)),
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
                stepper(fps_or_uncapped(p.fps_limit.unwrap_or(0))),
            ),
            PerfRow::FpsLimitMethod => (
                t("bigpicture.perf.fps_method"),
                stepper(t(match p.fps_limit_method {
                    irori_core::FpsLimitMethod::Early => "bigpicture.perf.fps_method_early",
                    irori_core::FpsLimitMethod::Late => "bigpicture.perf.fps_method_late",
                })),
            ),
            PerfRow::RtssFramePacing => (
                t("bigpicture.perf.fps_method"),
                stepper(rtss_pacing_label(snap.rtss_frame_pacing)),
            ),
            PerfRow::RtssMaxPrecision => (
                t("bigpicture.perf.rtss_max_precision"),
                RowControl::Toggle(snap.rtss_max_precision),
            ),
            PerfRow::Vsync => ("VSync".into(), stepper(vsync_label(p.vsync))),
            PerfRow::FontScale => (
                t("bigpicture.perf.font_size"),
                pct_stepper(
                    (p.font_scale * 100.0).round() as u32,
                    (p.font_scale - 0.75) / 0.75,
                ),
            ),
            PerfRow::BgAlpha => (
                t("bigpicture.perf.opacity"),
                pct_stepper(
                    (p.background_alpha * 100.0).round() as u32,
                    p.background_alpha,
                ),
            ),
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
            PerfRow::VkBasaltEnabled => (
                "vkBasalt".into(),
                gated_toggle(
                    st.is_some_and(|s| s.vkbasalt_status.availability.available),
                    snap.vkbasalt.enabled,
                    "bigpicture.perf.vkbasalt_missing",
                ),
            ),
            PerfRow::ShaderPack(pack) => {
                let installed =
                    st.is_some_and(|s| s.vkbasalt_status.installed_packs.contains(pack));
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
            PerfRow::FxShader(name) => (
                name.clone().into(),
                RowControl::Toggle(snap.vkbasalt.effects.iter().any(|e| e == name)),
            ),
            PerfRow::GamescopeEnabled => (
                "Gamescope".into(),
                gated_toggle(
                    !cfg!(target_os = "linux") || has_gamescope_bin(),
                    snap.gamescope.is_enabled(),
                    "bigpicture.perf.gamescope_missing",
                ),
            ),
            PerfRow::OptiInstall => self.opti_install_row_meta(),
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
                let label = mode
                    .brand_name()
                    .map(SharedString::new_static)
                    .unwrap_or_else(|| t("bigpicture.toggle.off"));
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
                stepper(opti_reflex_label(snap.optiscaler.force_reflex)),
            ),
            PerfRow::OptiLatencyFlex => (
                "LatencyFlex".into(),
                stepper(opti_lflex_label(
                    snap.optiscaler.force_latency_flex,
                    snap.optiscaler.latency_flex_mode,
                )),
            ),
            PerfRow::OptiSpoofDxgi => (
                t("bigpicture.perf.opti_spoof_dxgi"),
                stepper(spoof_label(snap.optiscaler.spoof_dxgi)),
            ),
            PerfRow::OptiSpoofStreamline => (
                t("bigpicture.perf.opti_spoof_streamline"),
                stepper(spoof_label(snap.optiscaler.streamline_spoofing)),
            ),
            PerfRow::GameMode => (
                "GameMode".into(),
                gated_toggle(
                    !cfg!(target_os = "linux") || st.is_some_and(|s| s.gamemode_available),
                    snap.game_mode,
                    "bigpicture.perf.gamemode_missing",
                ),
            ),
            PerfRow::AmdAntiLag => (
                t("bigpicture.perf.amd_anti_lag"),
                gated_toggle(
                    st.is_some_and(|s| s.mesa_anti_lag_available),
                    snap.amd_anti_lag,
                    "bigpicture.perf.amd_anti_lag_missing",
                ),
            ),
            PerfRow::BgMute => (
                t("bigpicture.perf.bg_mute"),
                RowControl::Toggle(snap.bg_mute),
            ),
            PerfRow::BgFpsCap => (
                t("bigpicture.perf.bg_fps"),
                stepper(fps_or_uncapped(snap.bg_fps_cap)),
            ),
            PerfRow::BgPausePlaytime => (
                t("bigpicture.perf.bg_pause"),
                RowControl::Toggle(snap.bg_pause_playtime),
            ),
            // Handled via descriptor tables above.
            _ => (SharedString::default(), RowControl::Toggle(false)),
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

fn brand_or_auto(raw: &str, lookup: fn(&str) -> Option<&'static str>) -> SharedString {
    lookup(raw)
        .map(SharedString::new_static)
        .unwrap_or_else(|| t("bigpicture.perf.auto"))
}

fn fg_brand_or_auto(raw: &str, lookup: fn(&str) -> Option<&'static str>) -> SharedString {
    if raw.trim().eq_ignore_ascii_case("nofg") {
        t("bigpicture.perf.opti_no_fg")
    } else {
        brand_or_auto(raw, lookup)
    }
}

pub(crate) fn upscaler_label(raw: &str) -> SharedString {
    brand_or_auto(raw, upscaler_brand)
}

pub(crate) fn low_latency_label(raw: &str) -> SharedString {
    brand_or_auto(raw, low_latency_brand)
}

pub(crate) fn spoof_label(val: Option<bool>) -> SharedString {
    match val {
        None => t("bigpicture.perf.auto"),
        Some(on) => on_off_label(on),
    }
}

pub(crate) fn fg_input_label(raw: &str) -> SharedString {
    fg_brand_or_auto(raw, fg_input_brand)
}

pub(crate) fn fg_output_label(raw: &str) -> SharedString {
    fg_brand_or_auto(raw, fg_output_brand)
}
