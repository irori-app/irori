//! Controller/mouse actions, async tool/status loading, per-game vs global
//! scope persistence, and live MangoHud / vkBasalt synchronization for
//! `Overlay::PerfStudio`.

use gpui_kit::{App, Context, Window};
use irori_core::{
    AfmfSettings, GameHudMode, GameId, GameSettings, GlobalHudMode, GlobalHudSettings,
    HudOrientation, LsfgSettings, MangoHudProfile, OptiscalerDefaults, VkBasaltSettings,
};
use irori_services::vkbasalt::SHADER_PACKS;
use irori_ui::i18n::t;
use irori_ui::models;

use super::{PerfRow, PerfScope, PerfStudioState, PerfTab, frame_gen_rows};
use crate::gamepad::GamepadInput;
use crate::view::{BigPictureView, Overlay};

/// Effective read-only snapshot of all settings rendered by the Studio.
pub(crate) struct PerfSnapshot {
    pub hud_enabled: bool,
    pub hud_profile: MangoHudProfile,
    pub lsfg: LsfgSettings,
    pub afmf: AfmfSettings,
    pub vkbasalt: VkBasaltSettings,
    pub gamescope: irori_core::GamescopeSettings,
    pub optiscaler: OptiscalerDefaults,
    pub fsr4_upgrade: bool,
    pub fsr4_rdna3_upgrade: bool,
    pub xess_upgrade: bool,
    pub amd_anti_lag: bool,
    pub mesa_glthread: bool,
    pub game_mode: bool,
    pub bg_mute: bool,
    pub bg_fps_cap: u32,
    pub bg_pause_playtime: bool,
}

impl BigPictureView {
    /// Open the 10-foot Performance Studio modal on `tab`.
    pub(crate) fn open_perf_studio(&mut self, tab: PerfTab, cx: &mut Context<Self>) {
        self.open_perf_studio_inner(tab, None, cx);
    }

    /// Open the 10-foot Performance Studio modal pre-scoped to a specific game.
    pub(crate) fn open_perf_studio_for_game(
        &mut self,
        id: GameId,
        title: String,
        tab: PerfTab,
        cx: &mut Context<Self>,
    ) {
        self.open_perf_studio_inner(tab, Some((id, title)), cx);
    }

    fn open_perf_studio_inner(
        &mut self,
        tab: PerfTab,
        explicit_game: Option<(GameId, String)>,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let has_running = !running.is_empty();
        let visible_tabs = PerfTab::visible(has_running);
        let tab = if visible_tabs.contains(&tab) {
            tab
        } else {
            PerfTab::Hud
        };
        let running_candidate = running.first().map(|id| {
            let title = self
                .find_game(id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            (id.clone(), title)
        });
        let focused_candidate = self.focused_game().map(|g| (g.id(), g.title.clone()));
        let candidate = explicit_game
            .clone()
            .or_else(|| running_candidate.clone())
            .or(focused_candidate);
        let scope = match explicit_game.or(running_candidate) {
            Some((id, title)) => PerfScope::Game(id, title),
            None => PerfScope::Global,
        };
        let initial_game_settings = candidate.as_ref().and_then(|(id, _)| {
            let app = models(cx).settings.read(cx).app.clone();
            backend
                .settings
                .cached_overrides(id)
                .map(|o| o.apply(&app.game))
        });
        let mut state = PerfStudioState::new(tab, scope, candidate.clone(), initial_game_settings);
        let load_game_id = candidate.map(|(id, _)| id);
        let b = backend.clone();
        let task = backend.spawn(async move {
            let vk_status = b.vkbasalt_status().await;
            let fg_status = b.frame_gen_status().await;
            let game_settings = match load_game_id {
                Some(id) => {
                    let b2 = b.clone();
                    irori_core::task::spawn_blocking(move || b2.settings.game(&id))
                        .await
                        .ok()
                }
                None => None,
            };
            (vk_status, fg_status, game_settings)
        });
        state._load_task = Some(cx.spawn(async move |this, cx| {
            let Ok((vk_status, fg_status, game_settings)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(st) = this.perf_studio.as_mut() {
                    st.vkbasalt_status = vk_status;
                    st.frame_gen_status = fg_status;
                    if let Some(gs) = game_settings
                        && st.game_settings.is_none()
                    {
                        st.game_settings = Some(gs);
                    }
                    this.recompute_steam_sync_status(cx);
                    cx.notify();
                }
            });
        }));
        self.perf_studio = Some(state);
        self.overlay = Some(Overlay::PerfStudio);
        self.refresh_perf_game_probes(cx);
        cx.notify();
    }

    pub(crate) fn close_perf_studio(&mut self, cx: &mut Context<Self>) {
        self.perf_studio = None;
        self.overlay = None;
        cx.notify();
    }

    /// Snapshot effective settings for the Studio's active scope (`Global` or `Game`).
    pub(crate) fn perf_snapshot(&self, cx: &App) -> PerfSnapshot {
        let app = &models(cx).settings.read(cx).app;
        let scoped_game = self
            .perf_studio
            .as_ref()
            .and_then(|st| st.scope.game_id().and(st.game_settings.as_ref()));
        match scoped_game {
            Some(gs) => {
                let (hud_enabled, mut hud_profile) = match gs.game_hud.mode {
                    GameHudMode::Disabled => (false, app.hud.mangohud.clone()),
                    GameHudMode::InheritGlobal => (
                        app.hud.mode == GlobalHudMode::IroriProfile,
                        app.hud.mangohud.clone(),
                    ),
                    GameHudMode::Custom => (
                        true,
                        gs.game_hud
                            .custom_mangohud
                            .clone()
                            .unwrap_or_else(|| app.hud.mangohud.clone()),
                    ),
                };
                app.hud.hydrate_profile(&mut hud_profile);
                PerfSnapshot {
                    hud_enabled,
                    hud_profile,
                    lsfg: gs.lsfg.clone(),
                    afmf: gs.afmf.clone(),
                    vkbasalt: gs.vkbasalt.clone(),
                    gamescope: gs.gamescope.clone(),
                    optiscaler: gs.optiscaler.clone(),
                    fsr4_upgrade: gs.fsr4_upgrade,
                    fsr4_rdna3_upgrade: gs.fsr4_rdna3_upgrade,
                    xess_upgrade: gs.xess_upgrade,
                    amd_anti_lag: gs.amd_anti_lag,
                    mesa_glthread: gs.mesa_glthread,
                    game_mode: gs.use_game_mode,
                    bg_mute: app.big_picture.mute_background_game,
                    bg_fps_cap: app.big_picture.background_fps_cap,
                    bg_pause_playtime: app.big_picture.pause_playtime_when_minimized,
                }
            }
            None => {
                let mut hud_profile = app.hud.mangohud.clone();
                app.hud.hydrate_profile(&mut hud_profile);
                PerfSnapshot {
                    hud_enabled: app.hud.mode == GlobalHudMode::IroriProfile,
                    hud_profile,
                    lsfg: app.game.lsfg.clone(),
                    afmf: app.game.afmf.clone(),
                    vkbasalt: app.game.vkbasalt.clone(),
                    gamescope: app.game.gamescope.clone(),
                    optiscaler: app.game.optiscaler.clone(),
                    fsr4_upgrade: app.game.fsr4_upgrade,
                    fsr4_rdna3_upgrade: app.game.fsr4_rdna3_upgrade,
                    xess_upgrade: app.game.xess_upgrade,
                    amd_anti_lag: app.game.amd_anti_lag,
                    mesa_glthread: app.game.mesa_glthread,
                    game_mode: app.game.use_game_mode,
                    bg_mute: app.big_picture.mute_background_game,
                    bg_fps_cap: app.big_picture.background_fps_cap,
                    bg_pause_playtime: app.big_picture.pause_playtime_when_minimized,
                }
            }
        }
    }

    pub(crate) fn perf_studio_rows(&self, cx: &App) -> Vec<PerfRow> {
        let Some(st) = self.perf_studio.as_ref() else {
            return Vec::new();
        };
        let has_running = !irori_ui::backend(cx).running_games().is_empty();
        let snap = self.perf_snapshot(cx);
        let mut rows = Vec::new();
        if st.steam_sync.is_out_of_sync() {
            rows.push(PerfRow::SteamApply);
        }
        match st.tab {
            PerfTab::Hud => {
                rows.push(PerfRow::HudEnabled);
                if !snap.hud_enabled {
                    rows.push(PerfRow::FpsLimit);
                } else {
                    rows.extend([
                        PerfRow::HudPreset,
                        PerfRow::HudPosition,
                        PerfRow::HudOrientation,
                        PerfRow::FpsLimit,
                    ]);
                    // VSync requires swapchain init at launch; hide while a game is running.
                    if !has_running {
                        rows.push(PerfRow::Vsync);
                    }
                    rows.extend([
                        PerfRow::FontScale,
                        PerfRow::BgAlpha,
                        PerfRow::MetricFps,
                        PerfRow::MetricFrametimeGraph,
                        PerfRow::MetricFps1Low,
                        PerfRow::MetricGpu,
                        PerfRow::MetricCpu,
                        PerfRow::MetricRam,
                        PerfRow::MetricBattery,
                    ]);
                }
                rows
            }
            PerfTab::FrameGen => {
                if cfg!(target_os = "linux") {
                    rows.extend(frame_gen_rows(&snap.lsfg, &snap.afmf, &st.frame_gen_status));
                }
                rows
            }
            PerfTab::PostFx => {
                if !cfg!(target_os = "linux") {
                    return rows;
                }
                rows.push(PerfRow::VkBasaltEnabled);
                if snap.vkbasalt.enabled {
                    rows.extend([
                        PerfRow::VkCas,
                        PerfRow::VkFxaa,
                        PerfRow::VkSmaa,
                        PerfRow::VkDls,
                    ]);
                    for spec in SHADER_PACKS {
                        rows.push(PerfRow::ShaderPack(spec.id));
                    }
                    for fx in &st.vkbasalt_status.fx_effects {
                        rows.push(PerfRow::FxShader(fx.clone()));
                    }
                }
                rows
            }
            PerfTab::Upscaling => {
                if cfg!(target_os = "linux") {
                    rows.push(PerfRow::GamescopeEnabled);
                    if snap.gamescope.is_enabled() {
                        rows.push(PerfRow::GamescopeUpscale);
                        if snap.gamescope.enable_upscaling {
                            rows.push(PerfRow::GamescopeResolution);
                        }
                        rows.extend([PerfRow::GamescopeHdr, PerfRow::GamescopeWindow]);
                    }
                }
                rows.extend([
                    PerfRow::OptiDx12Upscaler,
                    PerfRow::OptiDx11Upscaler,
                    PerfRow::OptiFsr4Mode,
                ]);
                if cfg!(target_os = "linux") {
                    rows.push(PerfRow::XessUpgrade);
                }
                rows.extend([
                    PerfRow::OptiChannel,
                    PerfRow::OptiReflex,
                    PerfRow::OptiLatencyFlex,
                ]);
                rows
            }
            PerfTab::System => {
                // Launch-time Linux graphics/process wrappers; hide while a game is running.
                if cfg!(target_os = "linux") && !has_running {
                    rows.push(PerfRow::GameMode);
                    rows.push(PerfRow::AmdAntiLag);
                    if matches!(st.scope, PerfScope::Game(_, _)) {
                        rows.push(PerfRow::MesaGlthread);
                    }
                }
                rows.extend([PerfRow::BgMute, PerfRow::BgFpsCap, PerfRow::BgPausePlaytime]);
                rows
            }
        }
    }

    pub(crate) fn perf_studio_toggle_scope(&mut self, cx: &mut Context<Self>) {
        self.open_perf_scope_picker(cx);
    }

    pub(crate) fn perf_studio_input(
        &mut self,
        input: GamepadInput,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .perf_studio
            .as_ref()
            .is_some_and(|s| s.scope_picker.is_some())
        {
            self.handle_scope_picker_input(input, cx);
            return;
        }
        if let Some(choice) = self.perf_studio.as_ref().and_then(|s| s.steam_confirm) {
            match input {
                GamepadInput::Left | GamepadInput::Right => {
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.steam_confirm = Some(1 - choice);
                    }
                    self.emit_cue(crate::nav_sound::Cue::Move, cx);
                }
                GamepadInput::Confirm => {
                    if choice == 0 {
                        self.trigger_perf_steam_apply(true, cx);
                    } else if let Some(st) = self.perf_studio.as_mut() {
                        st.steam_confirm = None;
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => {
                    if let Some(st) = self.perf_studio.as_mut() {
                        st.steam_confirm = None;
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        let rows = self.perf_studio_rows(cx);
        let last = rows.len().saturating_sub(1);
        match input {
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let tabs = PerfTab::visible(!irori_ui::backend(cx).running_games().is_empty());
                if let Some(st) = self.perf_studio.as_mut() {
                    let step = if input == GamepadInput::NextPage {
                        1
                    } else {
                        -1
                    };
                    st.tab = st.tab.step_in(tabs, step);
                    st.ix = 0;
                    st.scroll.scroll_to_item(0);
                    st.status_msg = None;
                }
            }
            GamepadInput::Up => {
                if let Some(st) = self.perf_studio.as_mut() {
                    st.ix = st.ix.saturating_sub(1);
                    st.scroll.scroll_to_item(st.ix);
                }
            }
            GamepadInput::Down => {
                if let Some(st) = self.perf_studio.as_mut() {
                    st.ix = (st.ix + 1).min(last);
                    st.scroll.scroll_to_item(st.ix);
                }
            }
            GamepadInput::Left | GamepadInput::Right => {
                let ix = self.perf_studio.as_ref().map_or(0, |s| s.ix).min(last);
                if let Some(row) = rows.get(ix).cloned()
                    && !row.is_action()
                {
                    let step = if input == GamepadInput::Right { 1 } else { -1 };
                    self.perf_studio_apply_row(row, step, cx);
                }
            }
            GamepadInput::Confirm => {
                let ix = self.perf_studio.as_ref().map_or(0, |s| s.ix).min(last);
                if let Some(row) = rows.get(ix).cloned() {
                    self.perf_studio_apply_row(row, 1, cx);
                }
            }
            GamepadInput::Search => {
                self.perf_studio_toggle_scope(cx);
            }
            GamepadInput::Alt => {
                self.perf_studio_reset_tab(cx);
            }
            GamepadInput::Back | GamepadInput::Menu => {
                self.close_perf_studio(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn perf_studio_reset_tab(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.perf_studio.as_ref().map(|s| s.tab) else {
            return;
        };
        match tab {
            PerfTab::Hud => {
                let default_profile = MangoHudProfile::default();
                self.mutate_hud_profile(true, None, move |p| *p = default_profile, false, cx);
            }
            PerfTab::FrameGen => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| {
                        g.lsfg = LsfgSettings::default();
                        g.afmf = AfmfSettings::default();
                    },
                    cx,
                );
            }
            PerfTab::PostFx => {
                self.mutate_game_perf(true, true, |g| g.vkbasalt = VkBasaltSettings::default(), cx);
            }
            PerfTab::Upscaling => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| {
                        g.gamescope = irori_core::GamescopeSettings::default();
                        g.optiscaler = OptiscalerDefaults::default();
                        g.dlss_upgrade = false;
                        g.xess_upgrade = false;
                        g.fsr4_upgrade = false;
                        g.fsr4_rdna3_upgrade = false;
                    },
                    cx,
                );
            }
            PerfTab::System => {
                self.mutate_game_perf(
                    true,
                    false,
                    |g| {
                        g.use_game_mode = false;
                        g.amd_anti_lag = false;
                        g.mesa_glthread = false;
                    },
                    cx,
                );
                self.update_app_settings(
                    |app| {
                        let def = irori_core::AppSettings::default().big_picture;
                        app.big_picture.mute_background_game = def.mute_background_game;
                        app.big_picture.background_fps_cap = def.background_fps_cap;
                        app.big_picture.pause_playtime_when_minimized =
                            def.pause_playtime_when_minimized;
                    },
                    cx,
                );
            }
        }
        if let Some(st) = self.perf_studio.as_mut() {
            st.status_msg = Some((t("bigpicture.perf.reset_done"), false));
        }
        cx.notify();
    }

    pub(super) fn mutate_hud_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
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
                        let _ = b
                            .sync_game_mangohud_live(&id, &profile, None, Some(!enable))
                            .await;
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(super) fn mutate_hud_profile(
        &mut self,
        sync_fps_limit: bool,
        no_display_update: Option<bool>,
        f: impl FnOnce(&mut MangoHudProfile) + Send + 'static,
        enable_hud: bool,
        cx: &mut Context<Self>,
    ) {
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
                    let _ = b
                        .sync_global_mangohud_live(fps_update, no_display_update)
                        .await;
                    Ok::<_, anyhow::Error>(())
                })
                .detach();
            }
            Some(id) => {
                let mut global_hud = models(cx).settings.read(cx).app.hud.clone();
                if let Some(st) = self.perf_studio.as_mut() {
                    let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                    gs.game_hud.ensure_custom_from(&global_hud);
                    if enable_hud || gs.game_hud.mode != GameHudMode::Disabled {
                        gs.game_hud.mode = GameHudMode::Custom;
                    }
                    let mut sync_global_customs = false;
                    if let Some(p) = gs.game_hud.custom_mangohud.as_mut() {
                        global_hud.hydrate_profile(p);
                        f(p);
                        sync_global_customs = mirror_custom_presets(&mut global_hud, p);
                    }
                    let effective = gs.clone();
                    let profile = effective
                        .game_hud
                        .custom_mangohud
                        .clone()
                        .unwrap_or_else(|| global_hud.mangohud.clone());
                    let fps_update = sync_fps_limit.then_some(profile.fps_limit);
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
                        let _ = b
                            .sync_game_mangohud_live(&id, &profile, fps_update, no_display_update)
                            .await;
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(super) fn mutate_optiscaler_game(
        &mut self,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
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
                    irori_ui::run(cx, async move {
                        b.settings.set_game(&id, &effective);
                        let _ = b
                            .sync_installed_optiscaler_defaults(&id, &opti, fsr4_up)
                            .await;
                        Ok::<_, anyhow::Error>(())
                    })
                    .detach();
                }
            }
        }
        self.recompute_steam_sync_status(cx);
        cx.notify();
    }

    pub(super) fn mutate_game_perf(
        &mut self,
        is_vulkan_layer: bool,
        sync_vkbasalt: bool,
        f: impl FnOnce(&mut GameSettings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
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
