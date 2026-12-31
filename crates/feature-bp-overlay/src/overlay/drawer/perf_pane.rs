//! Performance tab and drill-down panes (`HudFps`, `OptiScaler`, `FrameGen`,
//! `PostFx`) for the in-game overlay drawer.
//!
//! Temporary controls are scoped to a running session. Profile edits live
//! behind a separate entry. Launch-time options expose a confirmed restart.

use gpui_kit::{App, Context, SharedString};
use irori_core::Runner;
use irori_services::gamescope_atoms::{GamescopeLiveUpdate, MAX_SHARPNESS};
use irori_settings_schema::{GameSettings, HudOrientation, MangoHudProfile};
use irori_ui::i18n::t;
use irori_ui_dialogs::perf::perf_domain::{
    FrameGenMethod, OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS, OptiFsr4Mode,
    active_frame_gen_method, active_opti_fsr4, apply_frame_gen_method, apply_opti_fsr4,
    step_hud_orientation, step_hud_position_six, step_hud_preset_all, step_lsfg_multiplier,
    step_percent_clamped, step_perf_fps_limit, step_slice, step_str_slice,
};
use irori_ui_dialogs::perf::{PerfScope, PerfSnapshot};

use super::OverlayDrawerView;
use super::state::{DrawerItem, DrawerPane, DrawerRow, SectionHeader};

/// Whether a running Steam game's `localconfig.vdf` Launch Options inject MangoHud.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SteamHudProbe {
    /// Non-Steam game, non-Linux platform, or Steam Aurelia direct launch.
    #[default]
    NotApplicable,
    /// Async Launch Options inspection is in flight.
    Loading,
    /// Steam Launch Options include MangoHud (`MANGOHUD=1`, `mangohud`, `--mangoapp`, or `--steam-next-hud`).
    Injected,
    /// Steam Launch Options do not include MangoHud.
    Missing,
    /// Steam Launch Options could not be inspected.
    Unavailable,
}

/// Whether a Steam Launch Options line injects MangoHud before `%command%`.
pub(super) fn steam_line_has_mangohud(line: Option<&str>) -> bool {
    let Some(raw) = line else {
        return false;
    };
    for token in raw.split_whitespace() {
        let unquoted = token.trim_matches(|c| c == '\'' || c == '"');
        if unquoted == "%command%" {
            break;
        }
        if unquoted == "MANGOHUD=1" || unquoted == "--mangoapp" || unquoted == "--steam-next-hud" {
            return true;
        }
        let base = unquoted.rsplit('/').next().unwrap_or(unquoted);
        if base == "mangohud" {
            return true;
        }
    }
    false
}

impl OverlayDrawerView {
    pub(super) fn refresh_steam_hud_probe(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "linux") || self.game_id.runner != Runner::Steam {
            self.steam_hud = SteamHudProbe::NotApplicable;
            return;
        }
        let app = irori_ui::models(cx).settings.read(cx).app.clone();
        if app.steam_use_aurelia && app.steam_aurelia_launch {
            self.steam_hud = SteamHudProbe::NotApplicable;
            return;
        }
        let Some(probe) =
            irori_ui::hooks::steam_launch_state(self.game_id.app_name.to_string(), cx)
        else {
            self.steam_hud = SteamHudProbe::Unavailable;
            return;
        };
        self.steam_hud = SteamHudProbe::Loading;
        cx.spawn(async move |this, cx| {
            let res = probe.await;
            if let Err(err) = this.update(cx, |this, cx| {
                this.steam_hud = match res {
                    Ok(state) if steam_line_has_mangohud(state.line.as_deref()) => {
                        SteamHudProbe::Injected
                    }
                    Ok(_) => SteamHudProbe::Missing,
                    Err(_) => SteamHudProbe::Unavailable,
                };
                cx.notify();
            }) {
                tracing::debug!(
                    ?err,
                    "overlay drawer closed before Steam HUD probe finished"
                );
            }
        })
        .detach();
    }

    pub(super) fn hud_needs_steam_launch_options(&self) -> bool {
        matches!(
            self.steam_hud,
            SteamHudProbe::Missing | SteamHudProbe::Unavailable
        )
    }

    pub(super) fn hud_needs_session_restart(&self) -> bool {
        cfg!(target_os = "linux")
            && self.steam_hud == SteamHudProbe::NotApplicable
            && self.session_launched
            && self.live.hud.is_none()
            && !self.hud_active_at_open
    }

    fn note_hud_inactive_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.hud_needs_steam_launch_options() {
            self.set_status(
                t("bigpicture.overlay.drawer.steam_hud_needs_launch_options"),
                true,
                cx,
            );
        } else if self.hud_needs_session_restart() {
            self.set_status(
                t("bigpicture.overlay.drawer.session_hud_needs_restart"),
                true,
                cx,
            );
        }
    }

    pub(super) fn perf_scope(&self) -> PerfScope {
        PerfScope::Game(self.game_id.clone(), self.game_title.clone())
    }

    pub(super) fn perf_snapshot(&self, cx: &App) -> PerfSnapshot {
        let mut snap = PerfSnapshot::read(&self.perf_scope(), Some(&self.game_settings), cx);
        self.edited_slots.apply(&mut snap.hud_profile);
        snap
    }

    pub(super) fn live_items(&self) -> Vec<DrawerItem> {
        let mut items = Vec::new();
        let gs = self.gamescope_live.available;
        // One frame limiter at a time. Prefer the active Gamescope atom,
        // otherwise keep the launch's assigned limiter.
        if self.trial_allowed() && self.live.hud.is_some_and(|m| m.limits) {
            items.push(DrawerItem::plain(DrawerRow::SessionFps));
        } else if gs && self.live.hud.is_none_or(|m| m.fps_limit.is_none()) {
            items.push(DrawerItem::plain(DrawerRow::GsFpsLimit));
        }
        if self.live.hud.is_some() {
            items.push(DrawerItem::plain(DrawerRow::SessionHud));
        }
        items
    }

    pub(super) fn perf_root_items(&self) -> Vec<DrawerItem> {
        let mut items = vec![DrawerItem::headed(
            SectionHeader::Profile,
            DrawerRow::OpenHudFps,
        )];
        if cfg!(target_os = "linux") {
            items.push(DrawerItem::plain(DrawerRow::OpenFrameGen));
        }
        items.push(DrawerItem::plain(DrawerRow::Panel(
            super::panel::Control::Open,
        )));
        items.push(DrawerItem::plain(DrawerRow::OpenTrial));
        #[cfg(windows)]
        items.push(DrawerItem::plain(DrawerRow::Panel(
            super::panel::Control::Lossless,
        )));
        let mut live = self.live_items();
        if let Some(row) = live.first_mut() {
            row.section = Some(SectionHeader::LiveTuning);
        }
        let has_live = !live.is_empty();
        items.extend(live);
        let gs = self.gamescope_live.available;
        let start = items.len();
        if self.live.undo.is_some() {
            items.push(DrawerItem::plain(DrawerRow::UndoSession));
        }
        if gs {
            items.push(DrawerItem::plain(DrawerRow::GsScalingFilter));
            if self.gamescope_live.scaling_filter.supports_sharpness() {
                items.push(DrawerItem::plain(DrawerRow::GsSharpness));
            }
            items.push(DrawerItem::plain(DrawerRow::GsAllowTearing));
        }
        if !has_live && let Some(item) = items.get_mut(start) {
            item.section = Some(SectionHeader::LiveTuning);
        }
        items.push(DrawerItem::headed(
            SectionHeader::RequiresRestart,
            DrawerRow::OpenOptiScaler,
        ));
        if cfg!(target_os = "linux") {
            items.push(DrawerItem::plain(DrawerRow::OpenPostFx));
        }
        if self.can_restart() {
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
                    if !this.live.gs_busy {
                        this.accept_gamescope(live, cx);
                    }
                    cx.notify();
                })
            {
                tracing::debug!(?err, "overlay drawer closed before Gamescope atoms loaded");
            }
        })
        .detach();
    }

    fn apply_gamescope_live_update(&mut self, update: GamescopeLiveUpdate, cx: &mut Context<Self>) {
        if self.live.gs_busy || !self.gamescope_live.available {
            return;
        }
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        let Some(started) = self.live.started else {
            return;
        };
        let display = self.gamescope_live.display.clone();
        self.live.gs_busy = true;
        let task = irori_ui::run(cx, async move {
            anyhow::ensure!(
                b.session_started(&id) == Some(started) && b.running_games().len() == 1,
                "Ambiguous Gamescope session"
            );
            let live = b.apply_gamescope_live(&id, update.clone()).await?;
            anyhow::ensure!(
                live.available
                    && live.display == display
                    && update.fps_limit.is_none_or(|v| v == live.fps_limit)
                    && update
                        .scaling_filter
                        .is_none_or(|v| v == live.scaling_filter)
                    && update
                        .scaling_sharpness
                        .is_none_or(|v| v == live.scaling_sharpness)
                    && update.allow_tearing.is_none_or(|v| v == live.allow_tearing),
                "Gamescope did not confirm the update"
            );
            Ok(live)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.live.gs_busy = false;
                match result {
                    Ok(live) => {
                        this.accept_gamescope(live, cx);
                        this.status_banner = None;
                    }
                    Err(err) => {
                        tracing::warn!(?err, "Gamescope update failed");
                        this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                        this.refresh_gamescope_live(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn accept_gamescope(
        &mut self,
        live: irori_services::gamescope_atoms::GamescopeLiveState,
        cx: &App,
    ) {
        let old = self.focused_item(cx);
        self.gamescope_live = live;
        self.restore_focus(old, cx);
    }

    pub(super) fn perf_subpane_items(&self, pane: DrawerPane, cx: &App) -> Vec<DrawerItem> {
        let mut items = match pane {
            DrawerPane::HudFps => self.hud_items(cx),
            DrawerPane::OptiScaler => vec![
                DrawerItem::headed(SectionHeader::RequiresRestart, DrawerRow::OptiDx12Upscaler),
                DrawerItem::plain(DrawerRow::OptiDx11Upscaler),
                DrawerItem::plain(DrawerRow::OptiFsr4Mode),
                DrawerItem::plain(DrawerRow::OptiReflex),
            ],
            DrawerPane::FrameGen => self.generator_items(),
            DrawerPane::PostFx => vec![
                DrawerItem::headed(SectionHeader::RequiresRestart, DrawerRow::VkBasaltToggle),
                DrawerItem::plain(DrawerRow::VkBasaltCas),
                DrawerItem::plain(DrawerRow::VkBasaltFxaa),
                DrawerItem::plain(DrawerRow::VkBasaltSmaa),
            ],
            _ => Vec::new(),
        };
        let applicable = match pane {
            DrawerPane::HudFps => self.hud_pending(),
            DrawerPane::FrameGen => self.generator_pending(),
            DrawerPane::PostFx => self.launch.post_fx_changed(&self.game_settings),
            DrawerPane::OptiScaler => self.launch.upscaling_changed(&self.game_settings),
            _ => false,
        };
        if applicable {
            items.push(DrawerItem::plain(DrawerRow::SaveAndRestart(
                self.game_id.clone(),
            )));
        }
        items
    }

    pub(super) fn mutate_drawer_hud(
        &mut self,
        no_display_update: Option<bool>,
        enable_hud: bool,
        mutate: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        let slots = self.edited_slots.clone();
        irori_ui_dialogs::perf::mutate_hud_profile(
            &scope,
            &mut holder,
            false,
            no_display_update,
            enable_hud,
            Box::new(move |p| {
                slots.apply(p);
                mutate(p);
            }),
            cx,
        );
        if let Some(updated) = holder {
            if let Some(profile) = &updated.game_hud.custom_mangohud {
                self.edited_slots.remember(profile);
            }
            self.game_settings = updated;
        }
        cx.notify();
    }

    pub(super) fn mutate_drawer_game_perf(
        &mut self,
        sync_vkbasalt: bool,
        mutate: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        let _effects = irori_ui_dialogs::perf::mutate_game_perf(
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
        cx.notify();
    }

    fn mutate_drawer_optiscaler(
        &mut self,
        mutate: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let scope = self.perf_scope();
        let mut holder = Some(self.game_settings.clone());
        let effects = irori_ui_dialogs::perf::mutate_optiscaler_game(
            &scope,
            &mut holder,
            Box::new(mutate),
            cx,
        );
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
        cx.notify();
    }

    fn step_gamescope(&mut self, row: &DrawerRow, step: isize, cx: &mut Context<Self>) -> bool {
        match row {
            DrawerRow::GsFpsLimit => {
                let current = Some(self.gamescope_live.fps_limit).filter(|&fps| fps != 0);
                let next = step_slice(
                    &irori_ui_dialogs::perf::perf_domain::fps_cap_options(current),
                    current,
                    step,
                )
                .unwrap_or_default();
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
            _ => false,
        }
    }

    pub(super) fn step_perf_row(
        &mut self,
        row: &DrawerRow,
        step: isize,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(
            row,
            DrawerRow::SessionFps | DrawerRow::SessionHud | DrawerRow::UndoSession
        ) {
            self.step_session(row, step, cx);
            return true;
        }
        if self.step_gamescope(row, step, cx) {
            return true;
        }
        let snap = self.perf_snapshot(cx);
        match row {
            DrawerRow::Studio(key) => {
                self.edit_studio(*key, step, &snap, cx);
                true
            }
            DrawerRow::Quick(setting) => {
                self.edit_quick(*setting, step, &snap, cx);
                true
            }
            DrawerRow::PerfHudToggle => {
                let enabling = !snap.hud_enabled;
                let scope = self.perf_scope();
                let mut holder = Some(self.game_settings.clone());
                irori_ui_dialogs::perf::mutate_hud_enabled(&scope, &mut holder, enabling, cx);
                if let Some(updated) = holder {
                    self.game_settings = updated;
                }
                if enabling {
                    self.note_hud_inactive_if_needed(cx);
                }
                cx.notify();
                true
            }
            DrawerRow::PerfHudPreset => {
                let next = step_hud_preset_all(snap.hud_profile.preset, step);
                self.mutate_drawer_hud(Some(false), true, move |p| p.apply_preset(next), cx);
                self.note_hud_inactive_if_needed(cx);
                true
            }
            DrawerRow::PerfFpsLimit => {
                let next = step_perf_fps_limit(snap.hud_profile.fps_limit, step);
                let scope = self.perf_scope();
                let mut holder = Some(self.game_settings.clone());
                if snap.hud_enabled {
                    let global_hud = irori_ui::models(cx).settings.read(cx).app.hud.clone();
                    if let Some(gs) = holder.as_mut() {
                        gs.game_hud.ensure_custom_from(&global_hud);
                        if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                            p.no_display = false;
                        }
                    }
                }
                irori_ui_dialogs::perf::set_unified_fps_limit(&scope, &mut holder, next, cx);
                if let Some(updated) = holder {
                    self.game_settings = updated;
                }
                if next.is_some() {
                    self.note_hud_inactive_if_needed(cx);
                }
                cx.notify();
                true
            }
            DrawerRow::PerfHudOrientation => {
                let next = step_hud_orientation(snap.hud_profile.orientation);
                self.mutate_drawer_hud(
                    snap.hud_enabled.then_some(false),
                    false,
                    move |p| p.set_orientation(next),
                    cx,
                );
                true
            }
            DrawerRow::PerfHudPosition => {
                let next = step_hud_position_six(snap.hud_profile.position, step);
                self.mutate_drawer_hud(
                    snap.hud_enabled.then_some(false),
                    false,
                    move |p| p.position = next,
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
                let cur = active_frame_gen_method(&snap.lsfg, &snap.afmf, snap.smooth_motion);
                let choices = [
                    FrameGenMethod::Off,
                    FrameGenMethod::LsfgVk,
                    FrameGenMethod::Mako,
                    FrameGenMethod::Afmf,
                ];
                let next = step_slice(&choices, cur, step);
                self.mutate_drawer_game_perf(
                    false,
                    move |g| {
                        apply_frame_gen_method(
                            &mut g.lsfg,
                            &mut g.afmf,
                            Some(&mut g.smooth_motion),
                            next,
                        )
                    },
                    cx,
                );
                true
            }
            DrawerRow::FgLsfgMultiplier => {
                let next = step_lsfg_multiplier(&snap.lsfg, step);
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
}

pub(super) fn hud_orientation_label(orientation: HudOrientation) -> SharedString {
    t(match orientation {
        HudOrientation::Vertical => "bigpicture.perf.vertical",
        HudOrientation::Horizontal => "bigpicture.perf.horizontal",
    })
}

pub(super) fn fps_limit_label(cap: Option<u32>) -> SharedString {
    match cap {
        Some(fps) if fps > 0 => format!("{fps} FPS").into(),
        _ => t("bigpicture.quick.fps_uncapped"),
    }
}

pub(super) fn frame_gen_label(snap: &PerfSnapshot) -> SharedString {
    match active_frame_gen_method(&snap.lsfg, &snap.afmf, snap.smooth_motion) {
        FrameGenMethod::Off => t("bigpicture.perf.inactive"),
        FrameGenMethod::LsfgVk => format!("LSFG-VK {}×", snap.lsfg.multiplier.clamp(2, 20)).into(),
        FrameGenMethod::Mako
            if snap.lsfg.adaptive_mode && snap.lsfg.adaptive_target_refresh_rate =>
        {
            format!("MAKO · {}", t("bigpicture.perf.auto")).into()
        }
        FrameGenMethod::Mako if snap.lsfg.adaptive_mode => {
            format!("MAKO {} FPS", snap.lsfg.target_fps.clamp(30, 480)).into()
        }
        FrameGenMethod::Mako => format!("MAKO {}×", snap.lsfg.multiplier.clamp(2, 5)).into(),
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

#[cfg(test)]
mod tests {
    use super::steam_line_has_mangohud;

    #[test]
    fn steam_line_has_mangohud_detects_all_injection_forms_before_command() {
        assert!(!steam_line_has_mangohud(None));
        assert!(!steam_line_has_mangohud(Some("")));
        assert!(!steam_line_has_mangohud(Some("gamemoderun %command%")));
        assert!(!steam_line_has_mangohud(Some("MANGOHUD=0 %command%")));
        assert!(!steam_line_has_mangohud(Some("%command% MANGOHUD=1")));
        assert!(steam_line_has_mangohud(Some(
            "MANGOHUD=1 MANGOHUD_CONFIGFILE=/tmp/a.conf %command%"
        )));
        assert!(steam_line_has_mangohud(Some("mangohud --dlsym %command%")));
        assert!(steam_line_has_mangohud(Some("/usr/bin/mangohud %command%")));
        assert!(steam_line_has_mangohud(Some(
            "MANGOHUD=0 gamescope -W 1920 --mangoapp -- %command%"
        )));
        assert!(steam_line_has_mangohud(Some(
            "'/usr/bin/irori' --steam-next-hud %command%"
        )));
    }
}
