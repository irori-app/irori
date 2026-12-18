//! Live settings mutation helpers and unified FPS cap synchronization for Performance Studio.

//! `Overlay::PerfStudio`.

use gpui_kit::Context;
use irori_core::{
    GameHudMode, GameSettings, GlobalHudMode, GlobalHudSettings, HudOrientation, MangoHudProfile,
};
use irori_ui::models;

use crate::view::BigPictureView;

impl BigPictureView {
    /// Set the unified FPS limit (`None` = Uncapped) across both Desktop's
    /// unified limiter (`enable_dxvk_fps_limit` / `dxvk_fps_cap`) and MangoHud's
    /// live profile (`fps_limit`), keeping HUD hidden when `GameHudMode::Disabled`.
    pub(crate) fn set_unified_fps_limit(&mut self, cap: Option<u32>, cx: &mut Context<Self>) {
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                self.mutate_hud_profile(true, None, move |p| p.fps_limit = cap, false, cx);
            }
            Some(id) => {
                let global_hud = models(cx).settings.read(cx).app.hud.clone();
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    match cap {
                        Some(fps) if fps > 0 => {
                            gs.enable_dxvk_fps_limit = true;
                            gs.dxvk_fps_cap = fps.to_string();
                        }
                        _ => {
                            gs.enable_dxvk_fps_limit = false;
                            gs.dxvk_fps_cap.clear();
                        }
                    }
                    let hud_disabled = gs.game_hud.mode == GameHudMode::Disabled;
                    if hud_disabled {
                        let profile = gs.game_hud.custom_mangohud.get_or_insert_default();
                        profile.fps_limit = cap;
                        profile.no_display = true;
                    } else {
                        gs.game_hud.ensure_custom_from(&global_hud);
                        gs.game_hud.mode = GameHudMode::Custom;
                        if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                            global_hud.hydrate_profile(p);
                            p.fps_limit = cap;
                        }
                    }
                    let effective = gs.clone();
                    let profile = effective
                        .game_hud
                        .custom_mangohud
                        .clone()
                        .unwrap_or_else(|| global_hud.mangohud.clone());
                    let no_display = hud_disabled.then_some(true);
                    irori_ui::run(cx, async move {
                        b.settings.set_game(&id, &effective);
                        b.schedule_game_mangohud_live(id, profile, Some(cap), no_display);
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
                self.recompute_steam_sync_status(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn set_unified_fps_limit_method(
        &mut self,
        method: irori_core::FpsLimitMethod,
        cx: &mut Context<Self>,
    ) {
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                self.mutate_hud_profile(
                    true,
                    None,
                    move |p| p.fps_limit_method = method,
                    false,
                    cx,
                );
            }
            Some(id) => {
                let global_hud = models(cx).settings.read(cx).app.hud.clone();
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    gs.fps_limit_method = method;
                    let hud_disabled = gs.game_hud.mode == GameHudMode::Disabled;
                    if hud_disabled {
                        let profile = gs.game_hud.custom_mangohud.get_or_insert_default();
                        profile.fps_limit_method = method;
                    } else {
                        gs.game_hud.ensure_custom_from(&global_hud);
                        gs.game_hud.mode = GameHudMode::Custom;
                        if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                            global_hud.hydrate_profile(p);
                            p.fps_limit_method = method;
                        }
                    }
                    let effective = gs.clone();
                    let profile = effective
                        .game_hud
                        .custom_mangohud
                        .clone()
                        .unwrap_or_else(|| global_hud.mangohud.clone());
                    let no_display = hud_disabled.then_some(true);
                    irori_ui::run(cx, async move {
                        b.settings.set_game(&id, &effective);
                        b.schedule_game_mangohud_live(id, profile, None, no_display);
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
                self.recompute_steam_sync_status(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn set_rtss_limiter(
        &mut self,
        limiter: irori_core::RtssLimiterOptions,
        cx: &mut Context<Self>,
    ) {
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                b.settings.update_app(|app| {
                    app.game.rtss_frame_pacing = limiter.pacing;
                    app.game.rtss_max_precision = limiter.max_precision;
                });
                b.set_rtss_limiter_live(None, limiter);
            }
            Some(id) => {
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    gs.rtss_frame_pacing = limiter.pacing;
                    gs.rtss_max_precision = limiter.max_precision;
                }
                if let Ok(val) = serde_json::to_value(limiter.pacing) {
                    b.settings
                        .set_game_value(&id, "iroriRtssFramePacing", Some(val));
                }
                b.settings.set_game_value(
                    &id,
                    "iroriRtssMaxPrecision",
                    Some(serde_json::Value::Bool(limiter.max_precision)),
                );
                b.set_rtss_limiter_live(Some(id), limiter);
            }
        }
        cx.notify();
    }

    pub(crate) fn mutate_hud_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
        }
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                let next_mode = if enable {
                    GlobalHudMode::IroriProfile
                } else {
                    GlobalHudMode::Off
                };
                self.update_app_settings_and_sync_hud(
                    move |app| app.hud.mode = next_mode,
                    None,
                    Some(!enable),
                    cx,
                );
            }
            Some(id) => {
                let global_hud = models(cx).settings.read(cx).app.hud.clone();
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    if enable {
                        gs.game_hud.mode = GameHudMode::Custom;
                        gs.game_hud.ensure_custom_from(&global_hud);
                    } else {
                        gs.game_hud.mode = GameHudMode::Disabled;
                    }
                    let effective = gs.clone();
                    let profile = effective
                        .game_hud
                        .custom_mangohud
                        .clone()
                        .unwrap_or_else(|| global_hud.mangohud.clone());
                    irori_ui::run(cx, async move {
                        b.settings.set_game(&id, &effective);
                        b.schedule_game_mangohud_live(id, profile, None, Some(!enable));
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_hud_profile(
        &mut self,
        sync_fps_limit: bool,
        no_display_update: Option<bool>,
        f: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        enable_hud: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
        }
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        let b = irori_ui::backend(cx);
        match scope_game {
            None => {
                irori_ui::run(cx, async move {
                    let mut next_fps = None;
                    b.settings.update_app(|app| {
                        let global_copy = app.hud.clone();
                        global_copy.hydrate_profile(&mut app.hud.mangohud);
                        f(&mut app.hud.mangohud);
                        next_fps = Some(app.hud.mangohud.fps_limit);
                        let mut mangohud = app.hud.mangohud.clone();
                        mirror_custom_presets(&mut app.hud, &mut mangohud);
                        app.hud.mangohud = mangohud;
                        if enable_hud {
                            app.hud.mode = GlobalHudMode::IroriProfile;
                        }
                    });
                    let fps_update = if sync_fps_limit { next_fps } else { None };
                    b.schedule_global_mangohud_live(fps_update, no_display_update);
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
            }
            Some(id) => {
                let mut global_hud = models(cx).settings.read(cx).app.hud.clone();
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    let hud_disabled = !enable_hud && gs.game_hud.mode == GameHudMode::Disabled;
                    let mut sync_global_customs = false;
                    if hud_disabled {
                        let p = gs.game_hud.custom_mangohud.get_or_insert_default();
                        f(p);
                        p.no_display = true;
                    } else {
                        gs.game_hud.ensure_custom_from(&global_hud);
                        gs.game_hud.mode = GameHudMode::Custom;
                        if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                            global_hud.hydrate_profile(p);
                            f(p);
                            sync_global_customs = mirror_custom_presets(&mut global_hud, p);
                        }
                    }
                    let effective = gs.clone();
                    let profile = effective
                        .game_hud
                        .custom_mangohud
                        .clone()
                        .unwrap_or_else(|| global_hud.mangohud.clone());
                    let fps_update = sync_fps_limit.then_some(profile.fps_limit);
                    let effective_no_display =
                        no_display_update.or_else(|| hud_disabled.then_some(true));
                    let next_custom_v = global_hud.custom_preset.clone();
                    let next_custom_h = global_hud.custom_horizontal_preset.clone();
                    irori_ui::run(cx, async move {
                        if sync_global_customs {
                            b.settings.update_app(|app| {
                                app.hud.custom_preset = next_custom_v;
                                app.hud.custom_horizontal_preset = next_custom_h;
                                let snapshot = app.hud.clone();
                                snapshot.hydrate_profile(&mut app.hud.mangohud);
                            });
                        }
                        b.settings.set_game(&id, &effective);
                        b.schedule_game_mangohud_live(
                            id,
                            profile,
                            fps_update,
                            effective_no_display,
                        );
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_optiscaler_game(
        &mut self,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
        }
        let b = irori_ui::backend(cx);
        if !b.running_games().is_empty() {
            self.enhancer_restart_needed = true;
        }
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        match scope_game {
            None => {
                irori_ui::run(cx, async move {
                    b.settings.update_app(|app| f(&mut app.game));
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
            }
            Some(id) => {
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    f(gs);
                    let effective = gs.clone();
                    let opti = effective.optiscaler.clone();
                    let fsr4_up = effective.fsr4_upgrade;
                    let target_id = id.clone();
                    let task = b.clone().spawn(async move {
                        b.settings.set_game(&target_id, &effective);
                        b.sync_installed_optiscaler_defaults(&target_id, &opti, fsr4_up)
                            .await
                            .unwrap_or(false)
                    });
                    cx.spawn(async move |this, cx| {
                        let Ok(synced) = task.await else {
                            return;
                        };
                        if synced {
                            let _ = this.update(cx, |this, cx| {
                                this.refresh_perf_game_probes(cx);
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(crate) fn mutate_game_perf(
        &mut self,
        is_vulkan_layer: bool,
        sync_vkbasalt: bool,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = None;
        }
        let b = irori_ui::backend(cx);
        if is_vulkan_layer && !b.running_games().is_empty() {
            self.enhancer_restart_needed = true;
        }
        let scope_game = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.scope.game_id().cloned());
        match scope_game {
            None => {
                irori_ui::run(cx, async move {
                    b.settings.update_app(|app| f(&mut app.game));
                    if sync_vkbasalt {
                        let vk = b.settings.app().game.vkbasalt.clone();
                        let _ = b.sync_vkbasalt_config(None, vk).await;
                    }
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
            }
            Some(id) => {
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    f(gs);
                    let effective = gs.clone();
                    let vk = effective.vkbasalt.clone();
                    irori_ui::run(cx, async move {
                        b.settings.set_game(&id, &effective);
                        if sync_vkbasalt {
                            let _ = b.sync_vkbasalt_config(Some(&id), vk).await;
                        }
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }
}

/// Mirror `saved_custom` / `saved_custom_horizontal` snapshots into the shared
/// global Desktop slots (`GlobalHudSettings.custom_preset` and
/// `custom_horizontal_preset`), returning `true` when either slot changed.
fn mirror_custom_presets(global: &mut GlobalHudSettings, profile: &mut MangoHudProfile) -> bool {
    let mut changed = false;
    if let Some(mut v) = profile.saved_custom.clone() {
        v.orientation = HudOrientation::Vertical;
        profile.saved_custom = Some(v.clone());
        if global.custom_preset.as_ref() != Some(&v) {
            global.custom_preset = Some(v);
            changed = true;
        }
    }
    if let Some(mut h) = profile.saved_custom_horizontal.clone() {
        h.orientation = HudOrientation::Horizontal;
        profile.saved_custom_horizontal = Some(h.clone());
        if global.custom_horizontal_preset.as_ref() != Some(&h) {
            global.custom_horizontal_preset = Some(h);
            changed = true;
        }
    }
    changed
}
