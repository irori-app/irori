//! Direct slider and choice-picker setters for Performance Studio.

use gpui_kit::Context;
use irori_settings_schema::{HudOrientation, HudPreset};

use super::super::descriptors::{find_percent_slider, find_str_choice};
use super::super::{
    AFMF_MIN_FPS, GAMESCOPE_REFRESH_RATES, GAMESCOPE_RESOLUTIONS, LSFG_MULTIPLIERS,
    MAKO_TARGET_FPS, OPTI_LATENCY_FLEX_SLOTS, OPTI_SPOOF_STATES, OptiFsr4Mode,
    STUDIO_HUD_POSITIONS, STUDIO_HUD_PRESETS, active_frame_gen_method, apply_frame_gen_method,
    apply_opti_fsr4, fps_cap_options, gamescope_scaler_options, visible_frame_gen_methods,
};
use super::mark_custom_preset;
use crate::BpTuningView;
use crate::picker::{PerfChoiceRow, PerfSliderRow};
use irori_ui_bigpicture::quick_types::BG_FPS_CAPS;

impl BpTuningView {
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
            let (v, set) = (clamped as u8, spec.set);
            self.mutate_game_perf(true, spec.sync_vkbasalt, move |g| set(g, v), cx);
            return;
        }
        match row {
            PerfSliderRow::FontScale => {
                let scale = (clamped as f32) / 100.0;
                self.mutate_hud(move |p| p.font_scale = scale, cx);
            }
            PerfSliderRow::BgAlpha => {
                let alpha = (clamped as f32) / 100.0;
                self.mutate_hud(move |p| p.background_alpha = alpha, cx);
            }
            PerfSliderRow::MediaVolume => {
                let cur = irori_ui_bigpicture::media::active_bp_media_volume(cx);
                let delta = clamped as i32 - cur as i32;
                if delta != 0 {
                    irori_ui_bigpicture::media::step_bp_media_volume(delta, cx);
                }
            }
            _ => {}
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
                if row == PerfChoiceRow::OptiFgOutput {
                    self.choose_generator(true, move |g| set(g, val), cx);
                } else if spec.sync_opti {
                    self.mutate_optiscaler_game(move |g| set(g, val), cx);
                } else {
                    self.mutate_perf(move |g| set(g, val), cx);
                }
            }
            return;
        }

        if self.set_gamescope_choice(row, ix, cx) {
            return;
        }
        match row {
            PerfChoiceRow::FpsLimit => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                if let Some(&cap) = fps_cap_options(cur).get(ix) {
                    self.set_unified_fps_limit(cap, cx);
                }
            }
            PerfChoiceRow::Vsync => self.apply_hud_opt(
                irori_settings_schema::HudVsync::ALL.get(ix).copied(),
                |p, v| p.vsync = v,
                cx,
            ),
            PerfChoiceRow::FpsLimitMethod => {
                let next = if ix == 1 {
                    irori_settings_schema::FpsLimitMethod::Late
                } else {
                    irori_settings_schema::FpsLimitMethod::Early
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
            PerfChoiceRow::HudPosition => self.apply_hud_opt(
                STUDIO_HUD_POSITIONS.get(ix).copied(),
                |p, v| p.position = v,
                cx,
            ),
            PerfChoiceRow::HudOrientation => {
                let next = if ix == 1 {
                    HudOrientation::Horizontal
                } else {
                    HudOrientation::Vertical
                };
                self.mutate_hud(
                    move |p| {
                        p.orientation = next;
                        if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                            mark_custom_preset(p);
                        }
                    },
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
                if let Some(m) = visible_frame_gen_methods(&fg_status, cur).get(ix).copied() {
                    self.choose_generator(
                        false,
                        move |g| apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, m),
                        cx,
                    );
                }
            }
            PerfChoiceRow::LsfgMultiplier => self.apply_perf_opt(
                LSFG_MULTIPLIERS.get(ix).copied(),
                false,
                |g, v| g.lsfg.multiplier = v,
                cx,
            ),
            PerfChoiceRow::MakoTargetFps => self.apply_perf_opt(
                MAKO_TARGET_FPS.get(ix).copied(),
                false,
                |g, v| g.lsfg.target_fps = v,
                cx,
            ),
            PerfChoiceRow::AfmfMinFps => self.apply_perf_opt(
                AFMF_MIN_FPS.get(ix).copied(),
                false,
                |g, v| g.afmf.min_fps = v,
                cx,
            ),
            PerfChoiceRow::OptiFsr4Mode => self.apply_perf_opt(
                OptiFsr4Mode::ALL.get(ix).copied(),
                true,
                |g, mode| {
                    let (r4, r23, i8, gm) = apply_opti_fsr4(mode);
                    g.fsr4_upgrade = r4;
                    g.fsr4_rdna3_upgrade = r23;
                    g.optiscaler.force_fsr4_i8 = i8;
                    g.optiscaler.fsr4_gpu_mode = gm;
                },
                cx,
            ),
            PerfChoiceRow::OptiChannel => {
                let channel = if ix == 1 { "nightly" } else { "stable" };
                self.mutate_optiscaler_game(move |g| g.optiscaler.channel = channel.into(), cx);
            }
            PerfChoiceRow::OptiReflex => self.apply_perf_opt(
                [0u8, 1, 2].get(ix).copied(),
                true,
                |g, v| g.optiscaler.force_reflex = v,
                cx,
            ),
            PerfChoiceRow::OptiLatencyFlex => self.apply_perf_opt(
                OPTI_LATENCY_FLEX_SLOTS.get(ix).copied(),
                true,
                |g, (en, mode)| {
                    g.optiscaler.force_latency_flex = en;
                    g.optiscaler.latency_flex_mode = mode;
                },
                cx,
            ),
            PerfChoiceRow::OptiSpoofDxgi => self.apply_perf_opt(
                OPTI_SPOOF_STATES.get(ix).copied(),
                true,
                |g, v| g.optiscaler.spoof_dxgi = v,
                cx,
            ),
            PerfChoiceRow::OptiSpoofStreamline => self.apply_perf_opt(
                OPTI_SPOOF_STATES.get(ix).copied(),
                true,
                |g, v| g.optiscaler.streamline_spoofing = v,
                cx,
            ),
            PerfChoiceRow::BgFpsCap => {
                if let Some(&cap) = BG_FPS_CAPS.get(ix) {
                    self.update_app_settings(
                        move |app| app.big_picture.background_fps_cap = cap,
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    fn set_gamescope_choice(
        &mut self,
        row: PerfChoiceRow,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        match row {
            PerfChoiceRow::GamescopeUpscale => {
                let supports_sgsr = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.gamescope_probe.as_ref())
                    .is_some_and(|p| p.supports_sgsr);
                let gs = self.perf_snapshot(cx).gamescope;
                let opts = gamescope_scaler_options(
                    supports_sgsr,
                    gs.enable_upscaling,
                    &gs.upscale_method,
                );
                self.apply_perf_opt(
                    opts.get(ix).copied(),
                    false,
                    |g, scaler| {
                        g.gamescope.enable_upscaling = !scaler.is_empty();
                        if !scaler.is_empty() {
                            g.gamescope.upscale_method = scaler.into();
                        }
                    },
                    cx,
                );
                true
            }
            PerfChoiceRow::GamescopeResolution => {
                self.apply_perf_opt(
                    GAMESCOPE_RESOLUTIONS.get(ix).copied(),
                    false,
                    |g, (w, h)| {
                        g.gamescope.game_width = w.into();
                        g.gamescope.game_height = h.into();
                    },
                    cx,
                );
                true
            }
            PerfChoiceRow::GamescopeSharpness => {
                let next = ix.min(20).to_string();
                self.mutate_perf(move |g| g.gamescope.sharpness = next, cx);
                true
            }
            PerfChoiceRow::GamescopeRefreshRate => {
                let next = GAMESCOPE_REFRESH_RATES
                    .get(ix)
                    .copied()
                    .flatten()
                    .map(|hz| hz.to_string())
                    .unwrap_or_default();
                self.mutate_perf(move |g| g.gamescope.refresh_rate = next, cx);
                true
            }
            PerfChoiceRow::GamescopeFrameGenQuality => {
                let next = (ix as u8).saturating_add(1).clamp(1, 10);
                self.mutate_perf(move |g| g.gamescope.frame_gen_quality = next, cx);
                true
            }
            _ => false,
        }
    }

    fn apply_hud_opt<T: Send + 'static>(
        &mut self,
        val: Option<T>,
        f: fn(&mut irori_settings_schema::MangoHudProfile, T),
        cx: &mut Context<Self>,
    ) {
        if let Some(v) = val {
            self.mutate_hud(move |p| f(p, v), cx);
        }
    }

    fn apply_perf_opt<T: Send + 'static>(
        &mut self,
        val: Option<T>,
        sync_opti: bool,
        f: fn(&mut irori_settings_schema::GameSettings, T),
        cx: &mut Context<Self>,
    ) {
        if let Some(v) = val {
            if sync_opti {
                self.mutate_optiscaler_game(move |g| f(g, v), cx);
            } else {
                self.mutate_perf(move |g| f(g, v), cx);
            }
        }
    }
}
