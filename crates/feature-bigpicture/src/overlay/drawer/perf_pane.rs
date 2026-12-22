//! Performance tab and drill-down panes (`HudFps`, `OptiScaler`, `FrameGen`,
//! `PostFx`) for the in-game overlay drawer.
//!
//! Splits controls into `Live` (MangoHud toggle, preset, FPS limit via
//! `schedule_game_mangohud_live`) and `Requires restart` (OptiScaler, Frame
//! Generation, vkBasalt), lighting up a 1-click `Save & Restart` action as
//! soon as any launch-time option changes.

use gpui_kit::{App, Context, SharedString};
use irori_core::{GameSettings, HudOrientation, HudPosition, HudPreset, MangoHudProfile};
use irori_services::gamescope_atoms::{GamescopeLiveUpdate, MAX_SHARPNESS};
use irori_ui::i18n::t;
use irori_ui::perf::perf_domain::{
    FrameGenMethod, OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS, OptiFsr4Mode,
    active_frame_gen_method, active_opti_fsr4, apply_frame_gen_method, apply_opti_fsr4,
    step_hud_orientation, step_hud_position_six, step_hud_preset_all, step_lsfg_multiplier,
    step_percent_clamped, step_perf_fps_limit, step_slice, step_str_slice,
};
use irori_ui::perf::{PerfScope, PerfSnapshot};

use super::OverlayDrawerView;
use super::state::{DrawerItem, DrawerPane, DrawerRow, SectionHeader};

impl OverlayDrawerView {
    pub(super) fn perf_scope(&self) -> PerfScope {
        PerfScope::Game(self.game_id.clone(), self.game_title.clone())
    }

    pub(super) fn perf_snapshot(&self, cx: &App) -> PerfSnapshot {
        PerfSnapshot::read(&self.perf_scope(), Some(&self.game_settings), cx)
    }

    pub(super) fn perf_root_items(&self) -> Vec<DrawerItem> {
        let mut items = vec![
            DrawerItem::headed(SectionHeader::LiveTuning, DrawerRow::PerfHudToggle),
            DrawerItem::plain(DrawerRow::PerfHudPreset),
            DrawerItem::plain(DrawerRow::PerfFpsLimit),
            DrawerItem::plain(DrawerRow::OpenHudFps),
        ];
        if self.gamescope_live.available {
            items.push(DrawerItem::plain(DrawerRow::GsFpsLimit));
            items.push(DrawerItem::plain(DrawerRow::GsScalingFilter));
            if self.gamescope_live.scaling_filter.supports_sharpness() {
                items.push(DrawerItem::plain(DrawerRow::GsSharpness));
            }
            items.push(DrawerItem::plain(DrawerRow::GsAllowTearing));
        }
        items.push(DrawerItem::headed(
            SectionHeader::RequiresRestart,
            DrawerRow::OpenOptiScaler,
        ));
        if cfg!(target_os = "linux") {
            items.push(DrawerItem::plain(DrawerRow::OpenFrameGen));
            items.push(DrawerItem::plain(DrawerRow::OpenPostFx));
        }
        if self.restart_needed {
            items.push(DrawerItem::plain(DrawerRow::SaveAndRestart(
                self.game_id.clone(),
            )));
        }
        items
    }

    pub(super) fn refresh_gamescope_live(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { b.gamescope_live_state(&id).await });
        cx.spawn(async move |this, cx| {
            if let Some(live) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.gamescope_live = live;
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before Gamescope atoms loaded");
            }
        })
        .detach();
    }

    fn apply_gamescope_live_update(&mut self, update: GamescopeLiveUpdate, cx: &mut Context<Self>) {
        if let Some(fps) = update.fps_limit {
            self.gamescope_live.fps_limit = fps;
        }
        if let Some(filter) = update.scaling_filter {
            self.gamescope_live.scaling_filter = filter;
        }
        if let Some(sharpness) = update.scaling_sharpness {
            self.gamescope_live.scaling_sharpness = sharpness.min(MAX_SHARPNESS);
        }
        if let Some(tearing) = update.allow_tearing {
            self.gamescope_live.allow_tearing = tearing;
        }
        cx.notify();
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.apply_gamescope_live(&id, update).await.ok()
        });
        cx.spawn(async move |this, cx| {
            if let Some(Some(live)) = task.await
                && let Err(err) = this.update(cx, |this, cx| {
                    this.gamescope_live = live;
                    cx.notify();
                })
            {
                tracing::debug!(
                    ?err,
                    "overlay drawer closed before Gamescope update finished"
                );
            }
        })
        .detach();
    }

    pub(super) fn perf_subpane_items(&self, pane: DrawerPane) -> Vec<DrawerItem> {
        let mut items = match pane {
            DrawerPane::HudFps => vec![
                DrawerItem::headed(SectionHeader::LiveTuning, DrawerRow::PerfHudToggle),
                DrawerItem::plain(DrawerRow::PerfHudPreset),
                DrawerItem::plain(DrawerRow::PerfFpsLimit),
                DrawerItem::plain(DrawerRow::PerfHudOrientation),
                DrawerItem::plain(DrawerRow::PerfHudPosition),
            ],
            DrawerPane::OptiScaler => vec![
                DrawerItem::headed(SectionHeader::RequiresRestart, DrawerRow::OptiDx12Upscaler),
                DrawerItem::plain(DrawerRow::OptiDx11Upscaler),
                DrawerItem::plain(DrawerRow::OptiFsr4Mode),
                DrawerItem::plain(DrawerRow::OptiReflex),
            ],
            DrawerPane::FrameGen => vec![
                DrawerItem::headed(SectionHeader::RequiresRestart, DrawerRow::FgMethod),
                DrawerItem::plain(DrawerRow::FgLsfgMultiplier),
            ],
            DrawerPane::PostFx => vec![
                DrawerItem::headed(SectionHeader::RequiresRestart, DrawerRow::VkBasaltToggle),
                DrawerItem::plain(DrawerRow::VkBasaltCas),
                DrawerItem::plain(DrawerRow::VkBasaltFxaa),
                DrawerItem::plain(DrawerRow::VkBasaltSmaa),
            ],
            _ => Vec::new(),
        };
        if self.restart_needed && !matches!(pane, DrawerPane::HudFps) {
            items.push(DrawerItem::plain(DrawerRow::SaveAndRestart(
                self.game_id.clone(),
            )));
        }
        items
    }

    fn mutate_drawer_hud(
        &mut self,
        no_display_update: Option<bool>,
        enable_hud: bool,
        mutate: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        irori_ui::perf::mutate_hud_profile(
            &scope,
            &mut holder,
            false,
            no_display_update,
            enable_hud,
            Box::new(mutate),
            cx,
        );
        if let Some(updated) = holder {
            self.game_settings = updated;
        }
        cx.notify();
    }

    fn mutate_drawer_game_perf(
        &mut self,
        sync_vkbasalt: bool,
        mutate: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        let _effects = irori_ui::perf::mutate_game_perf(
            &scope,
            &mut holder,
            true,
            sync_vkbasalt,
            Box::new(mutate),
            cx,
        );
        if let Some(updated) = holder {
            self.game_settings = updated;
        }
        self.restart_needed = true;
        cx.notify();
    }

    fn mutate_drawer_optiscaler(
        &mut self,
        mutate: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        let effects =
            irori_ui::perf::mutate_optiscaler_game(&scope, &mut holder, Box::new(mutate), cx);
        if let Some(updated) = holder {
            self.game_settings = updated;
        }
        if let Some(task) = effects.optiscaler_sync_task {
            cx.spawn(async move |_, _| {
                if let Err(err) = task.await {
                    tracing::debug!(?err, "optiscaler sync task ended");
                }
            })
            .detach();
        }
        self.restart_needed = true;
        cx.notify();
    }

    pub(super) fn step_perf_row(
        &mut self,
        row: &DrawerRow,
        step: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        let snap = self.perf_snapshot(cx);
        match row {
            DrawerRow::PerfHudToggle => {
                let scope = self.perf_scope();
                let mut holder = Some(self.game_settings.clone());
                irori_ui::perf::mutate_hud_enabled(&scope, &mut holder, !snap.hud_enabled, cx);
                if let Some(updated) = holder {
                    self.game_settings = updated;
                }
                cx.notify();
                true
            }
            DrawerRow::PerfHudPreset => {
                let next = step_hud_preset_all(snap.hud_profile.preset, step);
                self.mutate_drawer_hud(Some(false), true, move |p| p.apply_preset(next), cx);
                true
            }
            DrawerRow::PerfFpsLimit => {
                let next = step_perf_fps_limit(snap.hud_profile.fps_limit, step);
                let scope = self.perf_scope();
                let mut holder = Some(self.game_settings.clone());
                irori_ui::perf::set_unified_fps_limit(&scope, &mut holder, next, cx);
                if let Some(updated) = holder {
                    self.game_settings = updated;
                }
                cx.notify();
                true
            }
            DrawerRow::PerfHudOrientation => {
                let next = step_hud_orientation(snap.hud_profile.orientation);
                self.mutate_drawer_hud(None, false, move |p| p.orientation = next, cx);
                true
            }
            DrawerRow::PerfHudPosition => {
                let next = step_hud_position_six(snap.hud_profile.position, step);
                self.mutate_drawer_hud(None, false, move |p| p.position = next, cx);
                true
            }
            DrawerRow::GsFpsLimit => {
                const GS_FPS_STEPS: [u32; 11] = [0, 30, 40, 45, 60, 72, 90, 120, 144, 165, 240];
                let next = step_slice(&GS_FPS_STEPS, self.gamescope_live.fps_limit, step);
                self.apply_gamescope_live_update(
                    GamescopeLiveUpdate {
                        fps_limit: Some(next),
                        ..Default::default()
                    },
                    cx,
                );
                true
            }
            DrawerRow::GsScalingFilter => {
                let next = self.gamescope_live.scaling_filter.step(step);
                self.apply_gamescope_live_update(
                    GamescopeLiveUpdate {
                        scaling_filter: Some(next),
                        ..Default::default()
                    },
                    cx,
                );
                true
            }
            DrawerRow::GsSharpness => {
                let cur = self.gamescope_live.scaling_sharpness as i32;
                let next =
                    (cur + if step > 0 { 1 } else { -1 }).clamp(0, MAX_SHARPNESS as i32) as u32;
                self.apply_gamescope_live_update(
                    GamescopeLiveUpdate {
                        scaling_sharpness: Some(next),
                        ..Default::default()
                    },
                    cx,
                );
                true
            }
            DrawerRow::GsAllowTearing => {
                let next = !self.gamescope_live.allow_tearing;
                self.apply_gamescope_live_update(
                    GamescopeLiveUpdate {
                        allow_tearing: Some(next),
                        ..Default::default()
                    },
                    cx,
                );
                true
            }
            DrawerRow::OptiDx12Upscaler => {
                let next =
                    step_str_slice(&OPTI_DX12_UPSCALERS, &snap.optiscaler.dx12_upscaler, step);
                self.mutate_drawer_optiscaler(
                    move |g| g.optiscaler.dx12_upscaler = next.to_owned(),
                    cx,
                );
                true
            }
            DrawerRow::OptiDx11Upscaler => {
                let next =
                    step_str_slice(&OPTI_DX11_UPSCALERS, &snap.optiscaler.dx11_upscaler, step);
                self.mutate_drawer_optiscaler(
                    move |g| g.optiscaler.dx11_upscaler = next.to_owned(),
                    cx,
                );
                true
            }
            DrawerRow::OptiFsr4Mode => {
                let next = active_opti_fsr4(
                    snap.fsr4_upgrade,
                    snap.fsr4_rdna3_upgrade,
                    snap.optiscaler.force_fsr4_i8,
                    snap.optiscaler.fsr4_gpu_mode,
                )
                .step(step);
                let (r4, r23, i8, mode) = apply_opti_fsr4(next);
                self.mutate_drawer_optiscaler(
                    move |g| {
                        g.fsr4_upgrade = r4;
                        g.fsr4_rdna3_upgrade = r23;
                        g.optiscaler.force_fsr4_i8 = i8;
                        g.optiscaler.fsr4_gpu_mode = mode;
                    },
                    cx,
                );
                true
            }
            DrawerRow::OptiReflex => {
                let next = if snap.optiscaler.force_reflex == 2 {
                    0
                } else {
                    2
                };
                self.mutate_drawer_optiscaler(move |g| g.optiscaler.force_reflex = next, cx);
                true
            }
            DrawerRow::FgMethod => {
                let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf, false);
                let choices = [
                    FrameGenMethod::Off,
                    FrameGenMethod::LsfgVk,
                    FrameGenMethod::Mako,
                    FrameGenMethod::Afmf,
                ];
                let next = step_slice(&choices, cur, step);
                self.mutate_drawer_game_perf(
                    false,
                    move |g| apply_frame_gen_method(&mut g.lsfg, &mut g.afmf, None, next),
                    cx,
                );
                true
            }
            DrawerRow::FgLsfgMultiplier => {
                let next = step_lsfg_multiplier(snap.lsfg.multiplier, step);
                self.mutate_drawer_game_perf(false, move |g| g.lsfg.multiplier = next, cx);
                true
            }
            DrawerRow::VkBasaltToggle => {
                let next = !snap.vkbasalt.enabled;
                self.mutate_drawer_game_perf(true, move |g| g.vkbasalt.enabled = next, cx);
                true
            }
            DrawerRow::VkBasaltCas => {
                let next = step_percent_clamped(snap.vkbasalt.cas, 10, step);
                self.mutate_drawer_game_perf(
                    true,
                    move |g| {
                        g.vkbasalt.cas = next;
                        if next > 0 {
                            g.vkbasalt.enabled = true;
                        }
                    },
                    cx,
                );
                true
            }
            DrawerRow::VkBasaltFxaa => {
                let next = if snap.vkbasalt.fxaa > 0 { 0 } else { 75 };
                self.mutate_drawer_game_perf(true, move |g| g.vkbasalt.fxaa = next, cx);
                true
            }
            DrawerRow::VkBasaltSmaa => {
                let next = if snap.vkbasalt.smaa > 0 { 0 } else { 100 };
                self.mutate_drawer_game_perf(true, move |g| g.vkbasalt.smaa = next, cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn restart_current_game(&mut self, cx: &mut Context<Self>) {
        self.restart_needed = false;
        let id = self.game_id.clone();
        let backend = irori_ui::backend(cx);
        let (flushed_tx, flushed_rx) = tokio::sync::oneshot::channel::<()>();
        irori_ui::state::enqueue(cx, async move {
            if flushed_tx.send(()).is_err() {
                tracing::debug!("Save & Restart task dropped before settings flush");
            }
        });
        irori_ui::run(cx, async move {
            if let Err(err) = backend.stop(&id).await {
                tracing::warn!(?err, "stopping game for Save & Restart failed");
            }
            if flushed_rx.await.is_err() {
                tracing::debug!("settings mutation queue closed before Save & Restart");
            }
            if let Err(err) = backend.launch(&id, None, Vec::new()).await {
                tracing::warn!(?err, "relaunching game after Save & Restart failed");
            }
            Ok::<_, anyhow::Error>(())
        })
        .detach();
        (self.on_close)(cx);
    }
}

pub(super) fn hud_preset_label(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
        HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
        HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
        HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
        HudPreset::Custom | HudPreset::CustomHorizontal => "bigpicture.quick.hud_custom",
    })
}

pub(super) fn hud_orientation_label(orientation: HudOrientation) -> SharedString {
    t(match orientation {
        HudOrientation::Vertical => "bigpicture.perf.vertical",
        HudOrientation::Horizontal => "bigpicture.perf.horizontal",
    })
}

pub(super) fn hud_position_label(position: HudPosition) -> SharedString {
    t(match position {
        HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
        HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
        HudPosition::TopRight => "bigpicture.perf.pos.top_right",
        HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
        HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
        HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
        HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
        HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
    })
}

pub(super) fn fps_limit_label(cap: Option<u32>) -> SharedString {
    match cap {
        Some(fps) if fps > 0 => format!("{fps} FPS").into(),
        _ => t("bigpicture.quick.fps_uncapped"),
    }
}

pub(super) fn frame_gen_label(snap: &PerfSnapshot) -> SharedString {
    match active_frame_gen_method(&snap.lsfg, &snap.afmf, false) {
        FrameGenMethod::Off => t("bigpicture.toggle.off"),
        FrameGenMethod::LsfgVk => format!("LSFG-VK {}x", snap.lsfg.multiplier.max(2)).into(),
        FrameGenMethod::Mako if snap.lsfg.adaptive_mode => {
            format!("MAKO {} FPS", snap.lsfg.target_fps.max(60)).into()
        }
        FrameGenMethod::Mako => format!("MAKO {}x", snap.lsfg.multiplier.max(2)).into(),
        FrameGenMethod::Afmf => SharedString::new_static("AFMF"),
        FrameGenMethod::SmoothMotion => SharedString::new_static("Smooth Motion"),
    }
}

pub(super) fn opti_fsr4_label(mode: OptiFsr4Mode) -> SharedString {
    mode.brand_name()
        .map(SharedString::new_static)
        .unwrap_or_else(|| t("bigpicture.toggle.off"))
}

pub(super) fn vkbasalt_summary(snap: &PerfSnapshot) -> SharedString {
    let vk = &snap.vkbasalt;
    match (vk.enabled, vk.cas > 0, !vk.effects.is_empty()) {
        (false, _, _) => t("bigpicture.toggle.off"),
        (true, true, true) => format!("CAS {}% · +{}", vk.cas, vk.effects.len()).into(),
        (true, true, false) => format!("CAS {}%", vk.cas).into(),
        (true, false, true) => format!("{} FX", vk.effects.len()).into(),
        (true, false, false) => t("bigpicture.toggle.on"),
    }
}
