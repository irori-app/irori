//! Row value mutations for `Overlay::PerfStudio`.

mod choices;
mod install;

use gpui_kit::Context;
use irori_settings_schema::{GameSettings, HudPreset, MangoHudProfile};
use irori_ui::i18n::t;
pub(crate) use irori_ui_dialogs::perf::perf_domain::mark_custom_preset;

use super::descriptors::{
    find_bool_row, find_hud_metric_row, find_percent_row, find_str_choice_by_row,
};
use super::{
    AFMF_MIN_FPS, GAMESCOPE_REFRESH_RATES, MAKO_TARGET_FPS, OPTI_SPOOF_STATES, PerfRow,
    active_frame_gen_method, active_opti_fsr4, apply_frame_gen_method, apply_opti_fsr4,
    gamescope_scaler_options, has_gamescope_bin, has_mangohud_bin, step_bg_alpha, step_flow_scale,
    step_font_scale, step_gamescope_resolution, step_hud_orientation, step_hud_position_six,
    step_hud_preset_all, step_lsfg_multiplier, step_opti_latency_flex, step_percent_clamped,
    step_slice, step_str_slice, step_studio_fps_limit, step_vsync, visible_frame_gen_methods,
};
use crate::BpTuningView;
use irori_ui_bigpicture::quick_types::step_bg_fps_cap;

impl BpTuningView {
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
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Bump, cx);
        if let Some(st) = self.perf_studio.as_mut() {
            st.pending_toast = Some((t(msg_key), true));
        }
        cx.notify();
        false
    }

    pub(super) fn mutate_hud(
        &mut self,
        f: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.mutate_hud_profile(false, None, f, false, cx);
    }

    pub(super) fn mutate_perf(
        &mut self,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.mutate_game_perf(true, false, f, cx);
    }

    fn step_generator(&mut self, step: isize, cx: &mut Context<Self>) {
        let fg_status = self
            .perf_studio
            .as_ref()
            .map(|s| s.frame_gen_status.clone())
            .unwrap_or_default();
        self.choose_generator(
            false,
            move |g| {
                let cur = active_frame_gen_method(&g.lsfg, &g.afmf);
                let methods = visible_frame_gen_methods(&fg_status, cur);
                apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, step_slice(&methods, cur, step));
            },
            cx,
        );
    }

    fn apply_hud_enabled_row(&mut self, cx: &mut Context<Self>) {
        use irori_services_media_tuning::rtss::RtssState;
        let on = self.perf_snapshot(cx).hud_enabled;
        if cfg!(target_os = "windows")
            && !on
            && let Some(key) = self
                .perf_studio
                .as_ref()
                .and_then(|s| match s.rtss_status.state {
                    RtssState::NotInstalled => Some("bigpicture.perf.rtss_status_not_installed"),
                    RtssState::ElevationMismatchForGame => {
                        Some("bigpicture.perf.rtss_status_elevation_mismatch")
                    }
                    RtssState::RunningElevated if s.rtss_status.elevation_blocked => {
                        Some("bigpicture.perf.rtss_status_running_elevated")
                    }
                    RtssState::InstalledNotRunning
                    | RtssState::RunningStandard
                    | RtssState::RunningElevated => None,
                })
        {
            self.require_available(false, key, cx);
        } else if self.require_available(
            !cfg!(target_os = "linux") || has_mangohud_bin() || on,
            "bigpicture.perf.mangohud_missing",
            cx,
        ) {
            self.mutate_hud_enabled(!on, cx);
        }
    }

    fn apply_gamescope_row(&mut self, row: &PerfRow, step: isize, cx: &mut Context<Self>) -> bool {
        match row {
            PerfRow::GamescopeEnabled => {
                let on = self.perf_snapshot(cx).gamescope.is_enabled();
                let installed = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.gamescope_probe.as_ref())
                    .map_or_else(has_gamescope_bin, |p| p.installed);
                if self.require_available(
                    !cfg!(target_os = "linux") || installed || on,
                    "bigpicture.perf.gamescope_missing",
                    cx,
                ) {
                    self.mutate_perf(
                        |g| g.gamescope.enabled = Some(!g.gamescope.is_enabled()),
                        cx,
                    );
                }
                true
            }
            PerfRow::GamescopeUpscale => {
                let supports_sgsr = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.gamescope_probe.as_ref())
                    .is_some_and(|p| p.supports_sgsr);
                self.mutate_perf(
                    move |g| {
                        let cur = if g.gamescope.enable_upscaling {
                            g.gamescope.upscale_method.as_str()
                        } else {
                            ""
                        };
                        let opts = gamescope_scaler_options(
                            supports_sgsr,
                            g.gamescope.enable_upscaling,
                            &g.gamescope.upscale_method,
                        );
                        let next = step_str_slice(opts, cur, step);
                        g.gamescope.enable_upscaling = !next.is_empty();
                        if !next.is_empty() {
                            g.gamescope.upscale_method = next.into();
                        }
                    },
                    cx,
                );
                true
            }
            PerfRow::GamescopeResolution => {
                self.mutate_perf(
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
                true
            }
            PerfRow::GamescopeSharpness => {
                self.mutate_perf(
                    move |g| {
                        let cur = g
                            .gamescope
                            .sharpness
                            .trim()
                            .parse::<i32>()
                            .unwrap_or(5)
                            .clamp(0, 20);
                        let next = (cur + if step > 0 { 1 } else { -1 }).clamp(0, 20);
                        g.gamescope.sharpness = next.to_string();
                    },
                    cx,
                );
                true
            }
            PerfRow::GamescopeRefreshRate => {
                self.mutate_perf(
                    move |g| {
                        let mut opts = GAMESCOPE_REFRESH_RATES.to_vec();
                        let cur = g.gamescope.parsed_refresh_rate();
                        if let Some(hz) = cur
                            && !opts.contains(&Some(hz))
                        {
                            opts.push(Some(hz));
                            opts.sort_by_key(|o| o.unwrap_or(0));
                        }
                        let next = step_slice(&opts, cur, step);
                        g.gamescope.refresh_rate =
                            next.map(|hz| hz.to_string()).unwrap_or_default();
                    },
                    cx,
                );
                true
            }
            PerfRow::GamescopeFrameGen => {
                let on = self.perf_snapshot(cx).gamescope.enable_frame_gen;
                let is_anatase = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.gamescope_probe.as_ref())
                    .is_some_and(|p| p.is_anatase);
                if self.require_available(
                    is_anatase || on,
                    "bigpicture.perf.gs_frame_gen_requires_anatase",
                    cx,
                ) {
                    self.mutate_perf(
                        |g| g.gamescope.enable_frame_gen = !g.gamescope.enable_frame_gen,
                        cx,
                    );
                }
                true
            }
            PerfRow::GamescopeFrameGenQuality => {
                self.mutate_perf(
                    move |g| {
                        let cur = i32::from(g.gamescope.effective_frame_gen_quality());
                        let next = (cur + if step > 0 { 1 } else { -1 }).clamp(1, 10) as u8;
                        g.gamescope.frame_gen_quality = next;
                    },
                    cx,
                );
                true
            }
            _ => false,
        }
    }

    pub fn perf_studio_apply_row(&mut self, row: PerfRow, step: isize, cx: &mut Context<Self>) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        if let Some(spec) = find_hud_metric_row(&row) {
            self.mutate_hud(spec.toggle, cx);
            return;
        }
        if let Some(spec) = find_bool_row(&row) {
            if row == PerfRow::OptiMlfgRdna3 {
                self.choose_generator(true, spec.toggle, cx);
            } else if spec.sync_opti {
                self.mutate_optiscaler_game(spec.toggle, cx);
            } else {
                self.mutate_perf(spec.toggle, cx);
            }
            return;
        }
        if let Some(spec) = find_percent_row(&row) {
            let cur = spec.get(&self.perf_snapshot(cx));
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
            let next = step_str_slice(spec.options, spec.get(&snap), step);
            let set = spec.set;
            if row == PerfRow::OptiFgOutput {
                self.choose_generator(true, move |g| set(g, next), cx);
            } else if spec.sync_opti {
                self.mutate_optiscaler_game(move |g| set(g, next), cx);
            } else {
                self.mutate_perf(move |g| set(g, next), cx);
            }
            return;
        }

        if self.apply_gamescope_row(&row, step, cx) {
            return;
        }
        match row {
            PerfRow::SteamApply => self.trigger_perf_steam_apply(false, cx),
            PerfRow::RtssStatus => self.activate_perf_rtss_status(cx),
            PerfRow::HudEnabled => self.apply_hud_enabled_row(cx),
            PerfRow::HudCustomize => self.open_hud_customizer(cx),
            PerfRow::HudPreset => self.mutate_hud_profile(
                false,
                Some(false),
                move |p| p.apply_preset(step_hud_preset_all(p.preset, step)),
                true,
                cx,
            ),
            PerfRow::HudPosition => self.mutate_hud(
                move |p| p.position = step_hud_position_six(p.position, step),
                cx,
            ),
            PerfRow::HudOrientation => self.mutate_hud(
                |p| {
                    let next = step_hud_orientation(p.orientation);
                    if matches!(p.preset, HudPreset::Custom | HudPreset::CustomHorizontal) {
                        p.set_orientation(next);
                    } else {
                        p.orientation = next;
                    }
                },
                cx,
            ),
            PerfRow::FpsLimit => {
                let cur = self.perf_snapshot(cx).hud_profile.fps_limit;
                self.set_unified_fps_limit(step_studio_fps_limit(cur, step), cx);
            }
            PerfRow::FpsLimitMethod => {
                let next = match self.perf_snapshot(cx).hud_profile.fps_limit_method {
                    irori_settings_schema::FpsLimitMethod::Early => {
                        irori_settings_schema::FpsLimitMethod::Late
                    }
                    irori_settings_schema::FpsLimitMethod::Late => {
                        irori_settings_schema::FpsLimitMethod::Early
                    }
                };
                self.set_unified_fps_limit_method(next, cx);
            }
            PerfRow::Vsync => self.mutate_hud(move |p| p.vsync = step_vsync(p.vsync, step), cx),
            PerfRow::FontScale => self.mutate_hud(
                move |p| p.font_scale = step_font_scale(p.font_scale, step),
                cx,
            ),
            PerfRow::BgAlpha => self.mutate_hud(
                move |p| p.background_alpha = step_bg_alpha(p.background_alpha, step),
                cx,
            ),
            PerfRow::FgMethod => self.step_generator(step, cx),
            PerfRow::FgInstall(kind) => self.install_perf_fg_tool(kind, cx),
            PerfRow::LsfgMultiplier => self.mutate_perf(
                move |g| g.lsfg.multiplier = step_lsfg_multiplier(g.lsfg.multiplier, step),
                cx,
            ),
            PerfRow::MakoTargetFps => self.mutate_perf(
                move |g| g.lsfg.target_fps = step_slice(&MAKO_TARGET_FPS, g.lsfg.target_fps, step),
                cx,
            ),
            PerfRow::AfmfMinFps => self.mutate_perf(
                move |g| g.afmf.min_fps = step_slice(&AFMF_MIN_FPS, g.afmf.min_fps, step),
                cx,
            ),
            PerfRow::VkBasaltEnabled => {
                let avail = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.availability.available);
                if self.require_available(
                    avail || self.perf_snapshot(cx).vkbasalt.enabled,
                    "bigpicture.perf.vkbasalt_missing",
                    cx,
                ) {
                    self.mutate_game_perf(
                        true,
                        true,
                        |g| g.vkbasalt.enabled = !g.vkbasalt.enabled,
                        cx,
                    );
                }
            }
            PerfRow::ShaderPack(pack) => self.install_perf_shader_pack(pack, cx),
            PerfRow::FxShader(name) => self.mutate_game_perf(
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
            ),
            PerfRow::OptiInstall => self.install_perf_optiscaler(false, cx),
            PerfRow::OptiFsr4Mode => self.mutate_optiscaler_game(
                move |g| {
                    let next = active_opti_fsr4(
                        g.fsr4_upgrade,
                        g.fsr4_rdna3_upgrade,
                        g.optiscaler.force_fsr4_i8,
                        g.optiscaler.fsr4_gpu_mode,
                    )
                    .step(step);
                    let (r4, r23, i8, mode) = apply_opti_fsr4(next);
                    g.fsr4_upgrade = r4;
                    g.fsr4_rdna3_upgrade = r23;
                    g.optiscaler.force_fsr4_i8 = i8;
                    g.optiscaler.fsr4_gpu_mode = mode;
                },
                cx,
            ),
            PerfRow::OptiChannel => self.mutate_optiscaler_game(
                |g| {
                    g.optiscaler.channel = if g.optiscaler.channel.eq_ignore_ascii_case("nightly") {
                        "stable".into()
                    } else {
                        "nightly".into()
                    };
                },
                cx,
            ),
            PerfRow::OptiReflex => self.mutate_optiscaler_game(
                move |g| {
                    g.optiscaler.force_reflex =
                        step_slice(&[0u8, 1, 2], g.optiscaler.force_reflex, step)
                },
                cx,
            ),
            PerfRow::OptiLatencyFlex => self.mutate_optiscaler_game(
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
            ),
            PerfRow::OptiSpoofDxgi => self.mutate_optiscaler_game(
                move |g| {
                    g.optiscaler.spoof_dxgi =
                        step_slice(&OPTI_SPOOF_STATES, g.optiscaler.spoof_dxgi, step)
                },
                cx,
            ),
            PerfRow::OptiSpoofStreamline => self.mutate_optiscaler_game(
                move |g| {
                    g.optiscaler.streamline_spoofing =
                        step_slice(&OPTI_SPOOF_STATES, g.optiscaler.streamline_spoofing, step);
                },
                cx,
            ),
            PerfRow::GameMode => {
                let avail = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.gamemode_available);
                if self.require_available(
                    !cfg!(target_os = "linux") || avail || self.perf_snapshot(cx).game_mode,
                    "bigpicture.perf.gamemode_missing",
                    cx,
                ) {
                    self.mutate_game_perf(false, false, |g| g.use_game_mode = !g.use_game_mode, cx);
                }
            }
            PerfRow::AmdAntiLag => {
                let avail = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.mesa_anti_lag_available);
                if self.require_available(
                    avail || self.perf_snapshot(cx).amd_anti_lag,
                    "bigpicture.perf.amd_anti_lag_missing",
                    cx,
                ) {
                    self.mutate_perf(|g| g.amd_anti_lag = !g.amd_anti_lag, cx);
                }
            }
            PerfRow::BgMute => self.update_app_settings(
                |app| app.big_picture.mute_background_game = !app.big_picture.mute_background_game,
                cx,
            ),
            PerfRow::BgFpsCap => self.update_app_settings(
                move |app| {
                    app.big_picture.background_fps_cap =
                        step_bg_fps_cap(app.big_picture.background_fps_cap, step);
                },
                cx,
            ),
            PerfRow::BgPausePlaytime => self.update_app_settings(
                |app| {
                    app.big_picture.pause_playtime_when_minimized =
                        !app.big_picture.pause_playtime_when_minimized;
                },
                cx,
            ),
            // Handled via descriptor tables above.
            _ => {}
        }
    }
}
