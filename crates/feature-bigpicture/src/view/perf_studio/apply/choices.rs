//! Direct slider and choice-picker setters for Performance Studio.

use gpui_kit::Context;
use irori_core::{HudOrientation, HudPreset};

use super::super::descriptors::{find_percent_slider, find_str_choice};
use super::super::{
    AFMF_MIN_FPS, GAMESCOPE_RESOLUTIONS, GAMESCOPE_SCALERS, LSFG_MULTIPLIERS, MAKO_TARGET_FPS,
    OPTI_LATENCY_FLEX_SLOTS, OPTI_SPOOF_STATES, OptiFsr4Mode, STUDIO_HUD_POSITIONS,
    STUDIO_HUD_PRESETS, active_frame_gen_method, apply_frame_gen_method, apply_opti_fsr4,
    fps_cap_options, visible_frame_gen_methods,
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
        if let Some(spec) = find_percent_slider(row) {
            let v = clamped as u8;
            let set = spec.set;
            self.mutate_game_perf(true, spec.sync_vkbasalt, move |g| set(g, v), cx);
            return;
        }
        match row {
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
            PerfSliderRow::VkCas
            | PerfSliderRow::VkFxaa
            | PerfSliderRow::VkSmaa
            | PerfSliderRow::VkDls
            | PerfSliderRow::LsfgFlowScale
            | PerfSliderRow::MakoScalingSharpness => {}
        }
    }

    /// Apply a discrete choice index selected via the centered Picker modal.
    pub(crate) fn perf_studio_set_choice(
        &mut self,
        row: PerfChoiceRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(spec) = find_str_choice(row) {
            if let Some(&val) = spec.options.get(ix) {
                let set = spec.set;
                if spec.sync_opti {
                    self.mutate_optiscaler_game(move |g| set(g, val), cx);
                } else {
                    self.mutate_game_perf(true, false, move |g| set(g, val), cx);
                }
            }
            return;
        }

        match row {
            PerfChoiceRow::FpsLimit => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                if let Some(&cap) = fps_cap_options(cur).get(ix) {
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
                if let Some(&mult) = LSFG_MULTIPLIERS.get(ix) {
                    self.mutate_game_perf(true, false, move |g| g.lsfg.multiplier = mult, cx);
                }
            }
            PerfChoiceRow::MakoTargetFps => {
                if let Some(&fps) = MAKO_TARGET_FPS.get(ix) {
                    self.mutate_game_perf(true, false, move |g| g.lsfg.target_fps = fps, cx);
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
            PerfChoiceRow::OptiLatencyFlex => {
                if let Some(&(en, mode)) = OPTI_LATENCY_FLEX_SLOTS.get(ix) {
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
            PerfChoiceRow::BgFpsCap => {
                if let Some(&cap) = BG_FPS_CAPS.get(ix) {
                    self.update_app_settings(
                        move |app| app.big_picture.background_fps_cap = cap,
                        cx,
                    );
                }
            }
            PerfChoiceRow::MakoScalingMethod
            | PerfChoiceRow::AfmfMode
            | PerfChoiceRow::AfmfSearch
            | PerfChoiceRow::GamescopeWindow
            | PerfChoiceRow::OptiProxyDll
            | PerfChoiceRow::OptiDx12Upscaler
            | PerfChoiceRow::OptiDx11Upscaler
            | PerfChoiceRow::OptiLowLatency
            | PerfChoiceRow::OptiFgInput
            | PerfChoiceRow::OptiFgOutput => {}
        }
    }
}
