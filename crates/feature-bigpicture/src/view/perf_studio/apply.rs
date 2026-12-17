//! Row value mutations for `Overlay::PerfStudio`.

mod choices;
mod install;

use gpui_kit::Context;
use irori_core::HudPreset;
use irori_ui::i18n::t;
pub(crate) use irori_ui::perf::perf_domain::mark_custom_preset;

use super::descriptors::{
    find_bool_row, find_hud_metric_row, find_percent_row, find_str_choice_by_row,
};
use super::{
    AFMF_MIN_FPS, GAMESCOPE_SCALERS, MAKO_TARGET_FPS, OPTI_SPOOF_STATES, PerfRow,
    active_frame_gen_method, active_opti_fsr4, apply_frame_gen_method, apply_opti_fsr4,
    has_gamescope_bin, has_mangohud_bin, step_bg_alpha, step_flow_scale, step_font_scale,
    step_gamescope_resolution, step_hud_orientation, step_hud_position_six, step_hud_preset_all,
    step_lsfg_multiplier, step_opti_latency_flex, step_percent_clamped, step_slice, step_str_slice,
    step_studio_fps_limit, step_vsync, visible_frame_gen_methods,
};
use crate::quick_access::step_bg_fps_cap;
use crate::view::BigPictureView;

impl BigPictureView {
    /// Emit bump cue + toast and return `false` when a tool toggle is unavailable.
    fn require_available(
        &mut self,
        ok: bool,
        msg_key: &'static str,
        cx: &mut Context<Self>,
    ) -> bool {
        if ok {
            return true;
        }
        self.emit_cue(crate::nav_sound::Cue::Bump, cx);
        if let Some(st) = self.perf_studio.as_mut() {
            st.pending_toast = Some((t(msg_key), true));
        }
        cx.notify();
        false
    }

    pub(crate) fn perf_studio_apply_row(
        &mut self,
        row: PerfRow,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        if let Some(spec) = find_hud_metric_row(&row) {
            let toggle = spec.toggle;
            self.mutate_hud_profile(false, None, toggle, false, cx);
            return;
        }
        if let Some(spec) = find_bool_row(&row) {
            let toggle = spec.toggle;
            if spec.sync_opti {
                self.mutate_optiscaler_game(toggle, cx);
            } else {
                self.mutate_game_perf(true, false, toggle, cx);
            }
            return;
        }
        if let Some(spec) = find_percent_row(&row) {
            let cur = (spec.get)(&self.perf_snapshot(cx));
            let next = if spec.min == 25 {
                step_flow_scale(cur, step)
            } else {
                step_percent_clamped(cur, spec.step, step)
            };
            let set = spec.set;
            self.mutate_game_perf(true, spec.sync_vkbasalt, move |g| set(g, next), cx);
            return;
        }
        if let Some(spec) = find_str_choice_by_row(&row) {
            let snap = self.perf_snapshot(cx);
            let next = step_str_slice(spec.options, (spec.get)(&snap), step);
            let set = spec.set;
            if spec.sync_opti {
                self.mutate_optiscaler_game(move |g| set(g, next), cx);
            } else {
                self.mutate_game_perf(true, false, move |g| set(g, next), cx);
            }
            return;
        }

        match row {
            PerfRow::SteamApply => self.trigger_perf_steam_apply(false, cx),
            PerfRow::HudEnabled => {
                let on = self.perf_snapshot(cx).hud_enabled;
                if self.require_available(
                    !cfg!(target_os = "linux") || has_mangohud_bin() || on,
                    "bigpicture.perf.mangohud_missing",
                    cx,
                ) {
                    self.mutate_hud_enabled(!on, cx);
                }
            }
            PerfRow::HudCustomize => self.open_hud_customizer(cx),
            PerfRow::HudPreset => {
                self.mutate_hud_profile(
                    false,
                    Some(false),
                    move |p| p.apply_preset(step_hud_preset_all(p.preset, step)),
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
                self.set_unified_fps_limit(step_studio_fps_limit(cur, step), cx);
            }
            PerfRow::FpsLimitMethod => {
                let next = match self.perf_snapshot(cx).hud_profile.fps_limit_method {
                    irori_core::FpsLimitMethod::Early => irori_core::FpsLimitMethod::Late,
                    irori_core::FpsLimitMethod::Late => irori_core::FpsLimitMethod::Early,
                };
                self.set_unified_fps_limit_method(next, cx);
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
            PerfRow::AfmfMinFps => {
                self.mutate_game_perf(
                    true,
                    false,
                    move |g| g.afmf.min_fps = step_slice(&AFMF_MIN_FPS, g.afmf.min_fps, step),
                    cx,
                );
            }
            PerfRow::VkBasaltEnabled => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.availability.available);
                let on = self.perf_snapshot(cx).vkbasalt.enabled;
                if self.require_available(available || on, "bigpicture.perf.vkbasalt_missing", cx) {
                    self.mutate_game_perf(
                        true,
                        true,
                        |g| g.vkbasalt.enabled = !g.vkbasalt.enabled,
                        cx,
                    );
                }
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
                let on = self.perf_snapshot(cx).gamescope.is_enabled();
                if self.require_available(
                    !cfg!(target_os = "linux") || has_gamescope_bin() || on,
                    "bigpicture.perf.gamescope_missing",
                    cx,
                ) {
                    self.mutate_game_perf(
                        true,
                        false,
                        |g| g.gamescope.enabled = Some(!g.gamescope.is_enabled()),
                        cx,
                    );
                }
            }
            PerfRow::OptiInstall => self.install_perf_optiscaler(false, cx),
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
            PerfRow::GameMode => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.gamemode_available);
                let on = self.perf_snapshot(cx).game_mode;
                if self.require_available(
                    !cfg!(target_os = "linux") || available || on,
                    "bigpicture.perf.gamemode_missing",
                    cx,
                ) {
                    self.mutate_game_perf(false, false, |g| g.use_game_mode = !g.use_game_mode, cx);
                }
            }
            PerfRow::AmdAntiLag => {
                let available = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.mesa_anti_lag_available);
                let on = self.perf_snapshot(cx).amd_anti_lag;
                if self.require_available(
                    available || on,
                    "bigpicture.perf.amd_anti_lag_missing",
                    cx,
                ) {
                    self.mutate_game_perf(true, false, |g| g.amd_anti_lag = !g.amd_anti_lag, cx);
                }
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
            // Handled via descriptor tables above.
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
            | PerfRow::MesaGlthread => {}
        }
    }
}
