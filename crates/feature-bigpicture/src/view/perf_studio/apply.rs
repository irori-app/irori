//! Row value mutations for `Overlay::PerfStudio`.

mod choices;
mod install;

use gpui_kit::Context;
use irori_core::{HudOrientation, HudPreset, MangoHudProfile};

use super::{
    AFMF_MIN_FPS, AFMF_MODES, AFMF_SEARCH, GAMESCOPE_SCALERS, GAMESCOPE_WINDOWS, MAKO_SCALERS,
    MAKO_TARGET_FPS, OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS, OPTI_FG_INPUTS, OPTI_FG_OUTPUTS,
    OPTI_LOW_LATENCY, OPTI_PROXY_DLLS, OPTI_SPOOF_STATES, PerfRow, active_frame_gen_method,
    active_opti_fsr4, apply_frame_gen_method, apply_opti_fsr4, has_gamescope_bin, has_mangohud_bin,
    step_bg_alpha, step_flow_scale, step_font_scale, step_gamescope_resolution,
    step_hud_orientation, step_hud_position_six, step_hud_preset_all, step_lsfg_multiplier,
    step_opti_latency_flex, step_percent_clamped, step_slice, step_str_slice,
    step_studio_fps_limit, step_vsync, visible_frame_gen_methods,
};
use crate::quick_access::step_bg_fps_cap;
use crate::view::BigPictureView;

pub(crate) fn mark_custom_preset(p: &mut MangoHudProfile) {
    if p.orientation == HudOrientation::Horizontal {
        p.preset = HudPreset::CustomHorizontal;
        p.saved_custom_horizontal = Some(p.custom_snapshot());
    } else {
        p.preset = HudPreset::Custom;
        p.saved_custom = Some(p.custom_snapshot());
    }
}

impl BigPictureView {
    pub(crate) fn perf_studio_apply_row(
        &mut self,
        row: PerfRow,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        match row {
            PerfRow::SteamApply => self.trigger_perf_steam_apply(false, cx),
            PerfRow::RtssInstall => self.install_perf_rtss(cx),
            PerfRow::HudEnabled => {
                let currently_on = self.perf_snapshot(cx).hud_enabled;
                if cfg!(target_os = "linux") && !has_mangohud_bin() && !currently_on {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.pending_toast =
                            Some((irori_ui::i18n::t("bigpicture.perf.mangohud_missing"), true));
                    }
                    cx.notify();
                } else if cfg!(target_os = "windows")
                    && !currently_on
                    && self.perf_studio.as_ref().is_some_and(|s| {
                        s.rtss_status.elevation_blocked || !s.rtss_status.installed
                    })
                {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        let key = if st.rtss_status.elevation_blocked {
                            "bigpicture.perf.rtss_uac_conflict"
                        } else {
                            "bigpicture.perf.rtss_missing"
                        };
                        st.pending_toast = Some((irori_ui::i18n::t(key), true));
                    }
                    cx.notify();
                } else {
                    self.mutate_hud_enabled(!currently_on, cx);
                }
            }
            PerfRow::HudCustomize => {
                self.open_hud_customizer(cx);
            }
            PerfRow::HudPreset => {
                self.mutate_hud_profile(
                    false,
                    Some(false),
                    move |p| {
                        let next = step_hud_preset_all(p.preset, step);
                        p.apply_preset(next);
                    },
                    true,
                    cx,
                );
            }
            PerfRow::HudPosition => {
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| p.position = step_hud_position_six(p.position, step),
                    false,
                    cx,
                );
            }
            PerfRow::HudOrientation => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let next = step_hud_orientation(p.orientation);
                        if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                            p.set_orientation(next);
                        } else {
                            p.orientation = next;
                        }
                    },
                    false,
                    cx,
                );
            }
            PerfRow::FpsLimit => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                let next = step_studio_fps_limit(cur, step);
                self.set_unified_fps_limit(next, cx);
            }
            PerfRow::FpsLimitMethod => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit_method;
                let next = match cur {
                    irori_core::FpsLimitMethod::Early => irori_core::FpsLimitMethod::Late,
                    irori_core::FpsLimitMethod::Late => irori_core::FpsLimitMethod::Early,
                };
                self.set_unified_fps_limit_method(next, cx);
            }
            PerfRow::RtssFramePacing => {
                let snap = self.perf_snapshot(cx);
                let has_nv = self.perf_studio.as_ref().is_some_and(|s| s.has_nvidia_gpu);
                let next = snap.rtss_frame_pacing.step(step, has_nv);
                self.set_rtss_limiter(
                    irori_core::RtssLimiterOptions {
                        pacing: next,
                        max_precision: snap.rtss_max_precision,
                    },
                    cx,
                );
            }
            PerfRow::RtssMaxPrecision => {
                let snap = self.perf_snapshot(cx);
                self.set_rtss_limiter(
                    irori_core::RtssLimiterOptions {
                        pacing: snap.rtss_frame_pacing,
                        max_precision: !snap.rtss_max_precision,
                    },
                    cx,
                );
            }
            PerfRow::Vsync => {
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| p.vsync = step_vsync(p.vsync, step),
                    false,
                    cx,
                );
            }
            PerfRow::FontScale => {
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| p.font_scale = step_font_scale(p.font_scale, step),
                    false,
                    cx,
                );
            }
            PerfRow::BgAlpha => {
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| p.background_alpha = step_bg_alpha(p.background_alpha, step),
                    false,
                    cx,
                );
            }
            PerfRow::MetricFps => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let on = !p.fps;
                        p.fps = on;
                        if !on {
                            p.frametime = false;
                            p.frame_timing = false;
                        }
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricFrametimeGraph => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let on = !p.frame_timing;
                        p.frame_timing = on;
                        p.frametime = on;
                        if on {
                            p.fps = true;
                        }
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricFps1Low => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        p.fps_1_low = !p.fps_1_low;
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricGpu => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let any_on = p.gpu_stats || p.gpu_temp || p.gpu_junction_temp || p.vram;
                        let on = !any_on;
                        p.gpu_stats = on;
                        p.gpu_junction_temp = on;
                        p.gpu_temp = false;
                        p.vram = on;
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricCpu => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let on = !p.cpu_stats;
                        p.cpu_stats = on;
                        p.cpu_temp = on;
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricRam => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        p.ram = !p.ram;
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::MetricBattery => {
                self.mutate_hud_profile(
                    false,
                    None,
                    |p| {
                        let on = !(p.device_battery || p.gamepad_battery);
                        p.device_battery = on;
                        p.gamepad_battery = on;
                        mark_custom_preset(p);
                    },
                    false,
                    cx,
                );
            }
            PerfRow::FgMethod => {
                let fg_status = self
                    .perf_studio
                    .as_ref()
                    .map(|s| s.frame_gen_status.clone())
                    .unwrap_or_default();
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        let cur = active_frame_gen_method(&g.lsfg, &g.afmf);
                        let methods = visible_frame_gen_methods(&fg_status, cur);
                        let next = step_slice(&methods, cur, step);
                        apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, next);
                    },
                    cx,
                );
            }
            PerfRow::FgInstall(kind) => self.install_perf_fg_tool(kind, cx),
            PerfRow::LsfgMultiplier => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| g.lsfg.multiplier = step_lsfg_multiplier(g.lsfg.multiplier, step),
                    cx,
                );
            }
            PerfRow::LsfgFlowScale => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| g.lsfg.flow_scale = step_flow_scale(g.lsfg.flow_scale, step),
                    cx,
                );
            }
            PerfRow::LsfgPerfMode => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| g.lsfg.performance_mode = !g.lsfg.performance_mode,
                    cx,
                );
            }
            PerfRow::MakoAdaptive => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| {
                        g.lsfg.adaptive_mode = !g.lsfg.adaptive_mode;
                        if g.lsfg.adaptive_mode && g.lsfg.target_fps == 0 {
                            g.lsfg.target_fps = 120;
                        }
                    },
                    cx,
                );
            }
            PerfRow::MakoTargetFps => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.lsfg.target_fps = step_slice(&MAKO_TARGET_FPS, g.lsfg.target_fps, step);
                    },
                    cx,
                );
            }
            PerfRow::MakoScalingMethod => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.lsfg.scaling_method =
                            step_str_slice(&MAKO_SCALERS, &g.lsfg.scaling_method, step).into();
                    },
                    cx,
                );
            }
            PerfRow::MakoScalingSharpness => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.lsfg.scaling_sharpness =
                            step_percent_clamped(g.lsfg.scaling_sharpness, 10, step);
                    },
                    cx,
                );
            }
            PerfRow::MakoUltraPerf => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| g.lsfg.ultra_performance = !g.lsfg.ultra_performance,
                    cx,
                );
            }
            PerfRow::AfmfMode => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.afmf.performance_mode =
                            step_str_slice(&AFMF_MODES, &g.afmf.performance_mode, step).into();
                    },
                    cx,
                );
            }
            PerfRow::AfmfSearch => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.afmf.search_mode =
                            step_str_slice(&AFMF_SEARCH, &g.afmf.search_mode, step).into();
                    },
                    cx,
                );
            }
            PerfRow::AfmfPacing => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| g.afmf.frame_pacing = !g.afmf.frame_pacing,
                    cx,
                );
            }
            PerfRow::AfmfMinFps => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| g.afmf.min_fps = step_slice(&AFMF_MIN_FPS, g.afmf.min_fps, step),
                    cx,
                );
            }
            PerfRow::AfmfHudDetect => {
                self.mutate_game_perf(true, false, |g| g.afmf.hud_detect = !g.afmf.hud_detect, cx);
            }
            PerfRow::VkBasaltEnabled => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.availability.available);
                let currently_on = self.perf_snapshot(cx).vkbasalt.enabled;
                if !available && !currently_on {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.pending_toast =
                            Some((irori_ui::i18n::t("bigpicture.perf.vkbasalt_missing"), true));
                    }
                    cx.notify();
                } else {
                    self.mutate_game_perf(
                        true,
                        true,
                        |g| g.vkbasalt.enabled = !g.vkbasalt.enabled,
                        cx,
                    );
                }
            }
            PerfRow::VkCas => {
                self.mutate_game_perf(
                    true,
                    true,
                    move |g| g.vkbasalt.cas = step_percent_clamped(g.vkbasalt.cas, 5, step),
                    cx,
                );
            }
            PerfRow::VkFxaa => {
                self.mutate_game_perf(
                    true,
                    true,
                    move |g| g.vkbasalt.fxaa = step_percent_clamped(g.vkbasalt.fxaa, 10, step),
                    cx,
                );
            }
            PerfRow::VkSmaa => {
                self.mutate_game_perf(
                    true,
                    true,
                    move |g| g.vkbasalt.smaa = step_percent_clamped(g.vkbasalt.smaa, 10, step),
                    cx,
                );
            }
            PerfRow::VkDls => {
                self.mutate_game_perf(
                    true,
                    true,
                    move |g| g.vkbasalt.dls = step_percent_clamped(g.vkbasalt.dls, 10, step),
                    cx,
                );
            }
            PerfRow::ShaderPack(pack) => self.install_perf_shader_pack(pack, cx),
            PerfRow::FxShader(name) => {
                self.mutate_game_perf(
                    true,
                    true,
                    move |g| {
                        if let Some(pos) = g.vkbasalt.effects.iter().position(|e| e == &name) {
                            g.vkbasalt.effects.remove(pos);
                        } else {
                            g.vkbasalt.effects.push(name);
                        }
                    },
                    cx,
                );
            }
            PerfRow::GamescopeEnabled => {
                let currently_on = self.perf_snapshot(cx).gamescope.is_enabled();
                if cfg!(target_os = "linux") && !has_gamescope_bin() && !currently_on {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.pending_toast =
                            Some((irori_ui::i18n::t("bigpicture.perf.gamescope_missing"), true));
                    }
                    cx.notify();
                } else {
                    self.mutate_game_perf(
                        true,
                        false,
                        |g| g.gamescope.enabled = Some(!g.gamescope.is_enabled()),
                        cx,
                    );
                }
            }
            PerfRow::OptiInstall => {
                self.install_perf_optiscaler(false, cx);
            }
            PerfRow::GamescopeUpscale => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        let cur = if g.gamescope.enable_upscaling {
                            g.gamescope.upscale_method.as_str()
                        } else {
                            ""
                        };
                        let next = step_str_slice(&GAMESCOPE_SCALERS, cur, step);
                        if next.is_empty() {
                            g.gamescope.enable_upscaling = false;
                        } else {
                            g.gamescope.enable_upscaling = true;
                            g.gamescope.upscale_method = next.into();
                        }
                    },
                    cx,
                );
            }
            PerfRow::GamescopeResolution => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        let (w, h) = step_gamescope_resolution(
                            &g.gamescope.game_width,
                            &g.gamescope.game_height,
                            step,
                        );
                        g.gamescope.game_width = w.into();
                        g.gamescope.game_height = h.into();
                    },
                    cx,
                );
            }
            PerfRow::GamescopeHdr => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| g.gamescope.enable_hdr = !g.gamescope.enable_hdr,
                    cx,
                );
            }
            PerfRow::GamescopeWindow => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| {
                        g.gamescope.window_type =
                            step_str_slice(&GAMESCOPE_WINDOWS, &g.gamescope.window_type, step)
                                .into();
                    },
                    cx,
                );
            }
            PerfRow::OptiProxyDll => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.proxy_dll =
                            step_str_slice(&OPTI_PROXY_DLLS, &g.optiscaler.proxy_dll, step).into();
                    },
                    cx,
                );
            }
            PerfRow::OptiPatcher => {
                self.mutate_optiscaler_game(
                    |g| g.optiscaler.enable_optipatcher = !g.optiscaler.enable_optipatcher,
                    cx,
                );
            }
            PerfRow::OptiDx12Upscaler => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.dx12_upscaler =
                            step_str_slice(&OPTI_DX12_UPSCALERS, &g.optiscaler.dx12_upscaler, step)
                                .into();
                    },
                    cx,
                );
            }
            PerfRow::OptiDx11Upscaler => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.dx11_upscaler =
                            step_str_slice(&OPTI_DX11_UPSCALERS, &g.optiscaler.dx11_upscaler, step)
                                .into();
                    },
                    cx,
                );
            }
            PerfRow::OptiFsr4Mode => {
                self.mutate_optiscaler_game(
                    move |g| {
                        let next = active_opti_fsr4(
                            g.fsr4_upgrade,
                            g.fsr4_rdna3_upgrade,
                            g.optiscaler.force_fsr4_i8,
                            g.optiscaler.fsr4_gpu_mode,
                        )
                        .step(step);
                        let (rdna4, rdna23_env, opti_i8, gpu_mode) = apply_opti_fsr4(next);
                        g.fsr4_upgrade = rdna4;
                        g.fsr4_rdna3_upgrade = rdna23_env;
                        g.optiscaler.force_fsr4_i8 = opti_i8;
                        g.optiscaler.fsr4_gpu_mode = gpu_mode;
                    },
                    cx,
                );
            }
            PerfRow::XessUpgrade => {
                self.mutate_game_perf(true, false, |g| g.xess_upgrade = !g.xess_upgrade, cx);
            }
            PerfRow::OptiChannel => {
                self.mutate_optiscaler_game(
                    |g| {
                        g.optiscaler.channel =
                            if g.optiscaler.channel.eq_ignore_ascii_case("nightly") {
                                "stable".into()
                            } else {
                                "nightly".into()
                            };
                    },
                    cx,
                );
            }
            PerfRow::OptiReflex => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.force_reflex =
                            step_slice(&[0u8, 1, 2], g.optiscaler.force_reflex, step);
                    },
                    cx,
                );
            }
            PerfRow::OptiLowLatency => {
                self.mutate_optiscaler_game(
                    move |g| {
                        let cur = if g.optiscaler.low_latency_output.trim().is_empty() {
                            "auto"
                        } else {
                            g.optiscaler.low_latency_output.as_str()
                        };
                        let next = step_str_slice(&OPTI_LOW_LATENCY, cur, step);
                        g.optiscaler.low_latency_output = if next == "auto" {
                            String::new()
                        } else {
                            next.into()
                        };
                    },
                    cx,
                );
            }
            PerfRow::OptiLatencyFlex => {
                self.mutate_optiscaler_game(
                    move |g| {
                        let (en, mode) = step_opti_latency_flex(
                            g.optiscaler.force_latency_flex,
                            g.optiscaler.latency_flex_mode,
                            step,
                        );
                        g.optiscaler.force_latency_flex = en;
                        g.optiscaler.latency_flex_mode = mode;
                    },
                    cx,
                );
            }
            PerfRow::OptiSpoofDxgi => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.spoof_dxgi =
                            step_slice(&OPTI_SPOOF_STATES, g.optiscaler.spoof_dxgi, step);
                    },
                    cx,
                );
            }
            PerfRow::OptiSpoofStreamline => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.streamline_spoofing =
                            step_slice(&OPTI_SPOOF_STATES, g.optiscaler.streamline_spoofing, step);
                    },
                    cx,
                );
            }
            PerfRow::OptiFgInput => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.fg_input =
                            step_str_slice(&OPTI_FG_INPUTS, &g.optiscaler.fg_input, step).into();
                    },
                    cx,
                );
            }
            PerfRow::OptiFgOutput => {
                self.mutate_optiscaler_game(
                    move |g| {
                        g.optiscaler.fg_output =
                            step_str_slice(&OPTI_FG_OUTPUTS, &g.optiscaler.fg_output, step).into();
                    },
                    cx,
                );
            }
            PerfRow::OptiMlfgRdna3 => {
                self.mutate_optiscaler_game(
                    |g| g.optiscaler.force_mlfg_rdna3 = !g.optiscaler.force_mlfg_rdna3,
                    cx,
                );
            }
            PerfRow::GameMode => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.gamemode_available);
                let currently_on = self.perf_snapshot(cx).game_mode;
                if cfg!(target_os = "linux") && !available && !currently_on {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.pending_toast =
                            Some((irori_ui::i18n::t("bigpicture.perf.gamemode_missing"), true));
                    }
                    cx.notify();
                } else {
                    self.mutate_game_perf(false, false, |g| g.use_game_mode = !g.use_game_mode, cx);
                }
            }
            PerfRow::AmdAntiLag => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.mesa_anti_lag_available);
                let currently_on = self.perf_snapshot(cx).amd_anti_lag;
                if !available && !currently_on {
                    self.emit_cue(crate::nav_sound::Cue::Bump, cx);
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.pending_toast = Some((
                            irori_ui::i18n::t("bigpicture.perf.amd_anti_lag_missing"),
                            true,
                        ));
                    }
                    cx.notify();
                } else {
                    self.mutate_game_perf(true, false, |g| g.amd_anti_lag = !g.amd_anti_lag, cx);
                }
            }
            PerfRow::MesaGlthread => {
                self.mutate_game_perf(true, false, |g| g.mesa_glthread = !g.mesa_glthread, cx);
            }
            PerfRow::BgMute => {
                self.update_app_settings(
                    |app| {
                        app.big_picture.mute_background_game = !app.big_picture.mute_background_game
                    },
                    cx,
                );
            }
            PerfRow::BgFpsCap => {
                self.update_app_settings(
                    move |app| {
                        app.big_picture.background_fps_cap =
                            step_bg_fps_cap(app.big_picture.background_fps_cap, step);
                    },
                    cx,
                );
            }
            PerfRow::BgPausePlaytime => {
                self.update_app_settings(
                    |app| {
                        app.big_picture.pause_playtime_when_minimized =
                            !app.big_picture.pause_playtime_when_minimized
                    },
                    cx,
                );
            }
        }
    }
}
