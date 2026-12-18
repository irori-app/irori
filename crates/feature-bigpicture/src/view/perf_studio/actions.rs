//! Controller/mouse actions, async tool/status loading, per-game vs global
//! scope persistence, and live MangoHud / vkBasalt synchronization for
//! `Overlay::PerfStudio`.

mod mutate;

use gpui_kit::{App, Context, Window};
use irori_core::{
    AfmfSettings, GameHudMode, GameId, GlobalHudMode, LsfgSettings, MangoHudProfile,
    OptiscalerDefaults, VkBasaltSettings,
};
use irori_services::vkbasalt::SHADER_PACKS;
use irori_ui::i18n::t;
use irori_ui::models;

use super::{
    PerfRow, PerfScope, PerfStudioState, PerfTab, frame_gen_rows, has_gamescope_bin,
    has_mangohud_bin,
};
use crate::gamepad::GamepadInput;
use crate::view::{BigPictureView, OptionsTab, Overlay};

/// Effective read-only snapshot of all settings rendered by the Studio.
pub(crate) struct PerfSnapshot {
    pub(crate) hud_enabled: bool,
    pub(crate) hud_profile: MangoHudProfile,
    pub(crate) rtss_frame_pacing: irori_core::RtssFramePacing,
    pub(crate) rtss_max_precision: bool,
    pub(crate) lsfg: LsfgSettings,
    pub(crate) afmf: AfmfSettings,
    pub(crate) vkbasalt: VkBasaltSettings,
    pub(crate) gamescope: irori_core::GamescopeSettings,
    pub(crate) optiscaler: OptiscalerDefaults,
    pub(crate) fsr4_upgrade: bool,
    pub(crate) fsr4_rdna3_upgrade: bool,
    pub(crate) xess_upgrade: bool,
    pub(crate) amd_anti_lag: bool,
    pub(crate) mesa_glthread: bool,
    pub(crate) game_mode: bool,
    pub(crate) bg_mute: bool,
    pub(crate) bg_fps_cap: u32,
    pub(crate) bg_pause_playtime: bool,
}

impl BigPictureView {
    /// Open the 10-foot Performance Studio modal on `tab`.
    pub(crate) fn open_perf_studio(&mut self, tab: PerfTab, cx: &mut Context<Self>) {
        self.open_perf_studio_inner(tab, None, cx);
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
        #[cfg(not(test))]
        if cfg!(target_os = "windows") {
            state.rtss_status = backend.rtss_status();
            state.has_nvidia_gpu = backend
                .windows_hud_env()
                .gpus
                .iter()
                .any(|g| g.vendor == irori_core::HardwareVendor::Nvidia);
        }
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
                    GameHudMode::Disabled => (
                        false,
                        gs.game_hud.custom_mangohud.clone().unwrap_or_default(),
                    ),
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
                // Unified FPS cap parity: honor Desktop's `enable_dxvk_fps_limit` + `dxvk_fps_cap`
                // so Big Picture always inherits and displays the exact same frame rate limit.
                if gs.enable_dxvk_fps_limit
                    && let Some(cap) = gs
                        .dxvk_fps_cap
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n > 0)
                {
                    hud_profile.fps_limit = Some(cap);
                }
                PerfSnapshot {
                    hud_enabled,
                    hud_profile,
                    rtss_frame_pacing: gs.rtss_frame_pacing,
                    rtss_max_precision: gs.rtss_max_precision,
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
                if app.game.enable_dxvk_fps_limit
                    && let Some(cap) = app
                        .game
                        .dxvk_fps_cap
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|&n| n > 0)
                {
                    hud_profile.fps_limit = Some(cap);
                }
                PerfSnapshot {
                    hud_enabled: app.hud.mode == GlobalHudMode::IroriProfile,
                    hud_profile,
                    rtss_frame_pacing: app.game.rtss_frame_pacing,
                    rtss_max_precision: app.game.rtss_max_precision,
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
                if cfg!(target_os = "windows") && !st.rtss_status.installed {
                    rows.push(PerfRow::RtssInstall);
                }
                rows.push(PerfRow::HudEnabled);
                let has_rtss_cap = cfg!(target_os = "windows")
                    && snap.hud_profile.fps_limit.is_some_and(|v| v > 0);
                if !snap.hud_enabled {
                    rows.push(PerfRow::FpsLimit);
                    if has_rtss_cap {
                        rows.extend([PerfRow::RtssFramePacing, PerfRow::RtssMaxPrecision]);
                    }
                } else {
                    rows.push(PerfRow::HudPreset);
                    if snap.hud_profile.orientation != irori_core::HudOrientation::Horizontal {
                        rows.push(PerfRow::HudPosition);
                    }
                    rows.extend([PerfRow::HudOrientation, PerfRow::FpsLimit]);
                    if has_rtss_cap {
                        rows.extend([PerfRow::RtssFramePacing, PerfRow::RtssMaxPrecision]);
                    }
                    // VSync requires swapchain init at launch (MangoHud on Linux).
                    if cfg!(target_os = "linux") && !has_running {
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

    /// Goal-oriented per-game Performance rows for the 3-tab `PageView::Options`
    /// layout (`Performance`, `DisplayScaling`, `PostFx`), with GPU/host gating
    /// and progressive disclosure.
    pub(crate) fn options_perf_rows(
        &self,
        tab: OptionsTab,
        game: &irori_core::GameInfo,
        cx: &App,
    ) -> Vec<PerfRow> {
        let Some(st) = self.perf_studio.as_ref() else {
            return Vec::new();
        };
        let has_running = !irori_ui::backend(cx).running_games().is_empty();
        let snap = self.perf_snapshot(cx);
        let fg = &st.frame_gen_status;
        let is_proton_windows = cfg!(target_os = "linux") && !game.is_linux_native;
        let can_optiscaler = irori_services::supports_reshade(game);
        let opti_installed = st.optiscaler_installed == Some(true);
        let mut rows = Vec::new();

        match tab {
            OptionsTab::Performance => {
                // 1. Frame Pacing (always visible at top, even with HUD OFF)
                rows.push(PerfRow::FpsLimit);
                // Early/Late is MangoHud-only; hide when Gamescope owns the session
                // (DXVK/VKD3D or Gamescope caps FPS there instead of MangoHud).
                if cfg!(target_os = "linux")
                    && has_mangohud_bin()
                    && !snap.gamescope.is_enabled()
                    && snap.hud_profile.fps_limit.is_some_and(|v| v > 0)
                {
                    rows.push(PerfRow::FpsLimitMethod);
                }
                if cfg!(target_os = "windows") && snap.hud_profile.fps_limit.is_some_and(|v| v > 0)
                {
                    rows.extend([PerfRow::RtssFramePacing, PerfRow::RtssMaxPrecision]);
                }
                if cfg!(target_os = "linux") && !has_running && has_mangohud_bin() {
                    rows.push(PerfRow::Vsync);
                }

                // 2. System Boost (Linux, pre-launch)
                if cfg!(target_os = "linux") && !has_running {
                    rows.push(PerfRow::GameMode);
                    if fg.has_amd_gpu || snap.amd_anti_lag {
                        rows.push(PerfRow::AmdAntiLag);
                    }
                    if !fg.has_nvidia_gpu || fg.has_amd_gpu || snap.mesa_glthread {
                        rows.push(PerfRow::MesaGlthread);
                    }
                }

                // 3. Performance HUD (Preset + dedicated 2-column Customize HUD modal)
                if cfg!(any(target_os = "linux", target_os = "windows")) {
                    if cfg!(target_os = "windows") && !st.rtss_status.installed {
                        rows.push(PerfRow::RtssInstall);
                    }
                    rows.push(PerfRow::HudEnabled);
                    if snap.hud_enabled {
                        rows.extend([PerfRow::HudPreset, PerfRow::HudCustomize]);
                    }
                }
                rows
            }
            OptionsTab::DisplayScaling => {
                // 1. Gamescope (Linux)
                if cfg!(target_os = "linux") {
                    rows.push(PerfRow::GamescopeEnabled);
                    if snap.gamescope.is_enabled() && has_gamescope_bin() {
                        rows.push(PerfRow::GamescopeUpscale);
                        if snap.gamescope.enable_upscaling {
                            rows.push(PerfRow::GamescopeResolution);
                        }
                        rows.extend([PerfRow::GamescopeHdr, PerfRow::GamescopeWindow]);
                    }
                }

                // 2. OptiScaler (Windows / Proton games)
                if can_optiscaler {
                    rows.extend([
                        PerfRow::OptiInstall,
                        PerfRow::OptiChannel,
                        PerfRow::OptiProxyDll,
                    ]);
                    if opti_installed {
                        rows.extend([
                            PerfRow::OptiPatcher,
                            PerfRow::OptiDx12Upscaler,
                            PerfRow::OptiDx11Upscaler,
                            PerfRow::OptiReflex,
                            PerfRow::OptiLowLatency,
                            PerfRow::OptiLatencyFlex,
                            PerfRow::OptiSpoofDxgi,
                            PerfRow::OptiSpoofStreamline,
                        ]);
                    }
                }

                // 3. Proton upscalers (FSR 4 / XeSS)
                if is_proton_windows {
                    let fsr4_active = snap.fsr4_upgrade
                        || snap.fsr4_rdna3_upgrade
                        || snap.optiscaler.force_fsr4_i8
                        || snap.optiscaler.fsr4_gpu_mode > 0;
                    if fg.has_amd_gpu || fsr4_active {
                        rows.push(PerfRow::OptiFsr4Mode);
                    }
                    rows.push(PerfRow::XessUpgrade);
                }
                rows
            }
            OptionsTab::FrameGen => {
                // 1. External / Vulkan layer Frame Generation (Linux: LSFG-VK, MAKO, AFMF)
                if cfg!(target_os = "linux") {
                    rows.extend(frame_gen_rows(&snap.lsfg, &snap.afmf, fg));
                }

                // 2. OptiScaler Frame Generation (OptiFG) when OptiScaler is installed
                if can_optiscaler && opti_installed {
                    rows.extend([PerfRow::OptiFgInput, PerfRow::OptiFgOutput]);
                    if is_proton_windows && (fg.has_amd_gpu || snap.optiscaler.force_mlfg_rdna3) {
                        rows.push(PerfRow::OptiMlfgRdna3);
                    }
                }
                rows
            }
            OptionsTab::PostFx => {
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
            OptionsTab::Manage | OptionsTab::Compatibility | OptionsTab::Saves => rows,
        }
    }

    /// Reset only the per-game settings owned by the active `OptionsTab`.
    pub(crate) fn reset_options_perf_tab(&mut self, tab: OptionsTab, cx: &mut Context<Self>) {
        match tab {
            OptionsTab::Performance => {
                let scope_game = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.scope.game_id().cloned());
                let b = irori_ui::backend(cx);
                if let Some(id) = scope_game {
                    if let Some(st) = self.perf_studio.as_mut() {
                        let gs = st.game_settings.get_or_insert_with(|| b.settings.game(&id));
                        gs.game_hud.mode = GameHudMode::InheritGlobal;
                        gs.game_hud.custom_mangohud = None;
                        gs.enable_dxvk_fps_limit = false;
                        gs.dxvk_fps_cap.clear();
                        gs.use_game_mode = false;
                        gs.amd_anti_lag = false;
                        gs.mesa_glthread = false;
                        let effective = gs.clone();
                        irori_ui::run(cx, async move {
                            b.settings.set_game(&id, &effective);
                            Ok::<_, anyhow::Error>(())
                        })
                        .detach();
                    }
                    self.recompute_steam_sync_status(cx);
                }
            }
            OptionsTab::DisplayScaling => {
                self.mutate_optiscaler_game(
                    |g| {
                        g.gamescope = irori_core::GamescopeSettings::default();
                        let fg_in = std::mem::take(&mut g.optiscaler.fg_input);
                        let fg_out = std::mem::take(&mut g.optiscaler.fg_output);
                        let mlfg = g.optiscaler.force_mlfg_rdna3;
                        g.optiscaler = OptiscalerDefaults {
                            fg_input: fg_in,
                            fg_output: fg_out,
                            force_mlfg_rdna3: mlfg,
                            ..OptiscalerDefaults::default()
                        };
                        g.dlss_upgrade = false;
                        g.xess_upgrade = false;
                        g.fsr4_upgrade = false;
                        g.fsr4_rdna3_upgrade = false;
                    },
                    cx,
                );
            }
            OptionsTab::FrameGen => {
                self.mutate_optiscaler_game(
                    |g| {
                        g.lsfg = LsfgSettings::default();
                        g.afmf = AfmfSettings::default();
                        g.optiscaler.fg_input = "auto".into();
                        g.optiscaler.fg_output = "auto".into();
                        g.optiscaler.force_mlfg_rdna3 = false;
                    },
                    cx,
                );
            }
            OptionsTab::PostFx => {
                self.mutate_game_perf(true, true, |g| g.vkbasalt = VkBasaltSettings::default(), cx);
            }
            _ => return,
        }
        if let Some(st) = self.perf_studio.as_mut() {
            let msg = (t("bigpicture.perf.reset_done"), false);
            st.status_msg = Some(msg.clone());
            st.pending_toast = Some(msg);
        }
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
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
            GamepadInput::Confirm => {
                let ix = self.perf_studio.as_ref().map_or(0, |s| s.ix).min(last);
                if let Some(row) = rows.get(ix).cloned() {
                    self.activate_perf_studio_row(row, cx);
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

    /// Activate a row in `Overlay::PerfStudio` on `Confirm` or click:
    /// percentage controls open `PickerKind::Slider`, discrete multi-choice
    /// controls open `PickerKind::PerfChoice`, and toggles/actions run directly.
    pub(crate) fn activate_perf_studio_row(&mut self, row: PerfRow, cx: &mut Context<Self>) {
        if let Some(slider_row) = crate::view::picker::PerfSliderRow::from_perf_row(&row) {
            self.open_slider_picker(slider_row, cx);
        } else if let Some(choice_row) = crate::view::picker::PerfChoiceRow::from_perf_row(&row) {
            self.open_picker(
                crate::view::picker::PickerKind::PerfChoice { row: choice_row },
                cx,
            );
        } else {
            self.perf_studio_apply_row(row, 1, cx);
        }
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
}
