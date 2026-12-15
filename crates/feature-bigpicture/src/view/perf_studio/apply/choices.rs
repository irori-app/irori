//! Direct slider and choice-picker setters for Performance Studio.

use gpui_kit::Context;
use irori_core::{HudOrientation, HudPreset};

use super::super::{
    AFMF_MIN_FPS, AFMF_MODES, AFMF_SEARCH, GAMESCOPE_RESOLUTIONS, GAMESCOPE_SCALERS,
    GAMESCOPE_WINDOWS, MAKO_SCALERS, MAKO_TARGET_FPS, OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS,
    OPTI_FG_INPUTS, OPTI_FG_OUTPUTS, OPTI_LOW_LATENCY, OPTI_PROXY_DLLS, OPTI_SPOOF_STATES,
    OptiFsr4Mode, STUDIO_HUD_POSITIONS, STUDIO_HUD_PRESETS, active_frame_gen_method,
    apply_frame_gen_method, apply_opti_fsr4, visible_frame_gen_methods,
};
use crate::quick_access::BG_FPS_CAPS;
use crate::view::BigPictureView;
use crate::view::picker::{PerfChoiceRow, PerfSliderRow};

use super::mark_custom_preset;

impl BigPictureView {
    /// Apply an exact percentage value selected via the centered Slider modal.
    pub(crate) fn perf_studio_set_percent(
        &mut self,
        row: PerfSliderRow,
        pct: u32,
        cx: &mut Context<Self>,
    ) {
        let (min, max) = row.bounds();
        let clamped = pct.clamp(min, max);
        match row {
            PerfSliderRow::VkCas => {
                let v = clamped as u8;
                self.mutate_game_perf(true, true, move |g| g.vkbasalt.cas = v, cx);
            }
            PerfSliderRow::VkFxaa => {
                let v = clamped as u8;
                self.mutate_game_perf(true, true, move |g| g.vkbasalt.fxaa = v, cx);
            }
            PerfSliderRow::VkSmaa => {
                let v = clamped as u8;
                self.mutate_game_perf(true, true, move |g| g.vkbasalt.smaa = v, cx);
            }
            PerfSliderRow::VkDls => {
                let v = clamped as u8;
                self.mutate_game_perf(true, true, move |g| g.vkbasalt.dls = v, cx);
            }
            PerfSliderRow::FontScale => {
                let scale = (clamped as f32) / 100.0;
                self.mutate_hud_profile(false, None, move |p| p.font_scale = scale, false, cx);
            }
            PerfSliderRow::BgAlpha => {
                let alpha = (clamped as f32) / 100.0;
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| p.background_alpha = alpha,
                    false,
                    cx,
                );
            }
            PerfSliderRow::LsfgFlowScale => {
                let v = clamped as u8;
                self.mutate_game_perf(true, false, move |g| g.lsfg.flow_scale = v, cx);
            }
            PerfSliderRow::MakoScalingSharpness => {
                let v = clamped as u8;
                self.mutate_game_perf(true, false, move |g| g.lsfg.scaling_sharpness = v, cx);
            }
            PerfSliderRow::MediaVolume => {
                let cur = irori_ui::models(cx)
                    .now_playing
                    .read(cx)
                    .state
                    .active_player()
                    .and_then(|p| p.volume_percent)
                    .unwrap_or(100)
                    .min(100);
                let delta = clamped as i32 - cur as i32;
                if delta != 0 {
                    let b = irori_ui::backend(cx);
                    irori_ui::run(cx, async move { b.now_playing_step_volume(delta).await })
                        .detach();
                }
            }
        }
    }

    /// Apply a discrete choice index selected via the centered Picker modal.
    pub(crate) fn perf_studio_set_choice(
        &mut self,
        row: PerfChoiceRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        match row {
            PerfChoiceRow::FpsLimit => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                if let Some(&cap) = super::super::fps_cap_options(cur).get(ix) {
                    self.set_unified_fps_limit(cap, cx);
                }
            }
            PerfChoiceRow::Vsync => {
                if let Some(&vsync) = irori_core::HudVsync::ALL.get(ix) {
                    self.mutate_hud_profile(false, None, move |p| p.vsync = vsync, false, cx);
                }
            }
            PerfChoiceRow::FpsLimitMethod => {
                let next = if ix == 1 {
                    irori_core::FpsLimitMethod::Late
                } else {
                    irori_core::FpsLimitMethod::Early
                };
                self.set_unified_fps_limit_method(next, cx);
            }
            PerfChoiceRow::HudPreset => {
                if let Some(&preset) = STUDIO_HUD_PRESETS.get(ix) {
                    self.mutate_hud_profile(
                        false,
                        Some(false),
                        move |p| p.apply_preset(preset),
                        true,
                        cx,
                    );
                }
            }
            PerfChoiceRow::HudPosition => {
                if let Some(&pos) = STUDIO_HUD_POSITIONS.get(ix) {
                    self.mutate_hud_profile(false, None, move |p| p.position = pos, false, cx);
                }
            }
            PerfChoiceRow::HudOrientation => {
                let next = if ix == 1 {
                    HudOrientation::Horizontal
                } else {
                    HudOrientation::Vertical
                };
                self.mutate_hud_profile(
                    false,
                    None,
                    move |p| {
                        p.orientation = next;
                        if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                            mark_custom_preset(p);
                        }
                    },
                    false,
                    cx,
                );
            }
            PerfChoiceRow::FgMethod => {
                let fg_status = self
                    .perf_studio
                    .as_ref()
                    .map(|s| s.frame_gen_status.clone())
                    .unwrap_or_default();
                let snap = self.perf_snapshot(cx);
                let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf);
                let methods = visible_frame_gen_methods(&fg_status, cur);
                if let Some(&method) = methods.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, method),
                        cx,
                    );
                }
            }
            PerfChoiceRow::LsfgMultiplier => {
                if let Some(&mult) = [2u8, 3, 4].get(ix) {
                    self.mutate_game_perf(true, false, move |g| g.lsfg.multiplier = mult, cx);
                }
            }
            PerfChoiceRow::MakoTargetFps => {
                if let Some(&fps) = MAKO_TARGET_FPS.get(ix) {
                    self.mutate_game_perf(true, false, move |g| g.lsfg.target_fps = fps, cx);
                }
            }
            PerfChoiceRow::MakoScalingMethod => {
                if let Some(&method) = MAKO_SCALERS.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| g.lsfg.scaling_method = method.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::AfmfMode => {
                if let Some(&mode) = AFMF_MODES.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| g.afmf.performance_mode = mode.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::AfmfSearch => {
                if let Some(&search) = AFMF_SEARCH.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| g.afmf.search_mode = search.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::AfmfMinFps => {
                if let Some(&fps) = AFMF_MIN_FPS.get(ix) {
                    self.mutate_game_perf(true, false, move |g| g.afmf.min_fps = fps, cx);
                }
            }
            PerfChoiceRow::GamescopeUpscale => {
                if let Some(&scaler) = GAMESCOPE_SCALERS.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| {
                            if scaler.is_empty() {
                                g.gamescope.enable_upscaling = false;
                            } else {
                                g.gamescope.enable_upscaling = true;
                                g.gamescope.upscale_method = scaler.into();
                            }
                        },
                        cx,
                    );
                }
            }
            PerfChoiceRow::GamescopeResolution => {
                if let Some(&(w, h)) = GAMESCOPE_RESOLUTIONS.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| {
                            g.gamescope.game_width = w.into();
                            g.gamescope.game_height = h.into();
                        },
                        cx,
                    );
                }
            }
            PerfChoiceRow::GamescopeWindow => {
                if let Some(&win) = GAMESCOPE_WINDOWS.get(ix) {
                    self.mutate_game_perf(
                        true,
                        false,
                        move |g| g.gamescope.window_type = win.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiProxyDll => {
                if let Some(&val) = OPTI_PROXY_DLLS.get(ix) {
                    self.mutate_optiscaler_game(move |g| g.optiscaler.proxy_dll = val.into(), cx);
                }
            }
            PerfChoiceRow::OptiDx12Upscaler => {
                if let Some(&val) = OPTI_DX12_UPSCALERS.get(ix) {
                    self.mutate_optiscaler_game(
                        move |g| g.optiscaler.dx12_upscaler = val.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiDx11Upscaler => {
                if let Some(&val) = OPTI_DX11_UPSCALERS.get(ix) {
                    self.mutate_optiscaler_game(
                        move |g| g.optiscaler.dx11_upscaler = val.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiFsr4Mode => {
                if let Some(&mode) = OptiFsr4Mode::ALL.get(ix) {
                    self.mutate_optiscaler_game(
                        move |g| {
                            let (rdna4, rdna23_env, opti_i8, gpu_mode) = apply_opti_fsr4(mode);
                            g.fsr4_upgrade = rdna4;
                            g.fsr4_rdna3_upgrade = rdna23_env;
                            g.optiscaler.force_fsr4_i8 = opti_i8;
                            g.optiscaler.fsr4_gpu_mode = gpu_mode;
                        },
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiChannel => {
                let channel = if ix == 1 { "nightly" } else { "stable" };
                self.mutate_optiscaler_game(move |g| g.optiscaler.channel = channel.into(), cx);
            }
            PerfChoiceRow::OptiReflex => {
                if let Some(&val) = [0u8, 1, 2].get(ix) {
                    self.mutate_optiscaler_game(move |g| g.optiscaler.force_reflex = val, cx);
                }
            }
            PerfChoiceRow::OptiLowLatency => {
                if let Some(&val) = OPTI_LOW_LATENCY.get(ix) {
                    let stored = if val == "auto" { "" } else { val };
                    self.mutate_optiscaler_game(
                        move |g| g.optiscaler.low_latency_output = stored.into(),
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiLatencyFlex => {
                const SLOTS: [(bool, u8); 3] = [(false, 0), (true, 0), (true, 1)];
                if let Some(&(en, mode)) = SLOTS.get(ix) {
                    self.mutate_optiscaler_game(
                        move |g| {
                            g.optiscaler.force_latency_flex = en;
                            g.optiscaler.latency_flex_mode = mode;
                        },
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiSpoofDxgi => {
                if let Some(&val) = OPTI_SPOOF_STATES.get(ix) {
                    self.mutate_optiscaler_game(move |g| g.optiscaler.spoof_dxgi = val, cx);
                }
            }
            PerfChoiceRow::OptiSpoofStreamline => {
                if let Some(&val) = OPTI_SPOOF_STATES.get(ix) {
                    self.mutate_optiscaler_game(
                        move |g| g.optiscaler.streamline_spoofing = val,
                        cx,
                    );
                }
            }
            PerfChoiceRow::OptiFgInput => {
                if let Some(&val) = OPTI_FG_INPUTS.get(ix) {
                    self.mutate_optiscaler_game(move |g| g.optiscaler.fg_input = val.into(), cx);
                }
            }
            PerfChoiceRow::OptiFgOutput => {
                if let Some(&val) = OPTI_FG_OUTPUTS.get(ix) {
                    self.mutate_optiscaler_game(move |g| g.optiscaler.fg_output = val.into(), cx);
                }
            }
            PerfChoiceRow::BgFpsCap => {
                if let Some(&cap) = BG_FPS_CAPS.get(ix) {
                    self.update_app_settings(
                        move |app| app.big_picture.background_fps_cap = cap,
                        cx,
                    );
                }
            }
        }
    }
}
