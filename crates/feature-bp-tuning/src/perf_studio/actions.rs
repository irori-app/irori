//! Controller/mouse actions, async tool/status loading, per-game vs global
//! scope persistence, and live MangoHud / vkBasalt synchronization for
//! `Overlay::PerfStudio`.

mod mutate;

use gpui_kit::{App, Context, Window};
use irori_core::GameId;
use irori_services_media_tuning::{MediaTuningServiceExt as _, SHADER_PACKS};
use irori_settings_schema::{
    AfmfSettings, GameHudMode, LsfgSettings, MangoHudProfile, OptiscalerDefaults, VkBasaltSettings,
};
use irori_ui::i18n::t;
use irori_ui::models;
pub(crate) use irori_ui_dialogs::perf::PerfSnapshot;

use super::{
    PerfRow, PerfScope, PerfStudioState, PerfTab, frame_gen_rows, has_gamescope_bin,
    has_mangohud_bin,
};
use crate::BpTuningView;
use crate::picker::perf_choice::PerfChoiceRowExt as _;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::types::{OptionsTab, Overlay};

impl BpTuningView {
    /// Open the 10-foot Performance Studio modal on `tab`.
    pub(crate) fn open_perf_studio(&mut self, tab: PerfTab, cx: &mut Context<Self>) {
        self.open_perf_studio_inner(tab, None, cx);
    }

    pub(crate) fn open_perf_studio_inner(
        &mut self,
        tab: PerfTab,
        explicit_game: Option<(GameId, String)>,
        cx: &mut Context<Self>,
    ) {
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::MenuOpen, cx);
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let has_running = !running.is_empty();
        let visible_tabs = PerfTab::visible(has_running);
        let tab = if visible_tabs.contains(&tab) {
            tab
        } else {
            PerfTab::Hud
        };
        let running_candidate = running
            .first()
            .map(|id| (id.clone(), self.game_title_or_id(id, cx)));
        let focused_candidate = self
            .host
            .focused_game(cx)
            .map(|g| (g.id(), g.title.clone()));
        let candidate = explicit_game
            .clone()
            .or_else(|| running_candidate.clone())
            .or(focused_candidate);
        let scope = match explicit_game.or(running_candidate) {
            Some((id, title)) => PerfScope::Game(id, title),
            None => PerfScope::Global,
        };
        self.spawn_perf_studio_state(tab, scope, candidate, None, cx);
        self.set_overlay(Some(Overlay::PerfStudio), cx);
        cx.notify();
    }

    pub(crate) fn spawn_perf_studio_state(
        &mut self,
        tab: PerfTab,
        scope: PerfScope,
        candidate: Option<(GameId, String)>,
        guard_id: Option<GameId>,
        cx: &mut Context<Self>,
    ) {
        let backend = irori_ui::backend(cx);
        let initial_game_settings = candidate.as_ref().and_then(|(id, _)| {
            let app = models(cx).settings.read(cx).app.clone();
            backend
                .settings
                .cached_overrides(id)
                .map(|o| o.apply(&app.game))
        });
        let mut state = PerfStudioState::new(tab, scope, candidate.clone(), initial_game_settings);
        if cfg!(target_os = "windows") && !irori_ui_bigpicture::is_test_mode() {
            state.rtss_status = backend.rtss_status();
            state.has_nvidia_gpu = backend
                .windows_hud_env()
                .gpus
                .iter()
                .any(|g| g.vendor == irori_settings_schema::HardwareVendor::Nvidia);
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
                if let Err(err) = this.update(cx, |this, cx| {
                    if let Some(st) = this.perf_studio.as_mut() {
                        st.layer_check = Some(false);
                        cx.notify();
                    }
                }) {
                    tracing::debug!(?err, "studio closed before availability check finished");
                }
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(st) = this.perf_studio.as_mut() else {
                    return;
                };
                if guard_id
                    .as_ref()
                    .is_some_and(|id| st.scope.game_id() != Some(id))
                {
                    return;
                }
                st.vkbasalt_status = vk_status;
                st.layer_check = Some(fg_status.is_some());
                if let Some(status) = fg_status {
                    st.frame_gen_status = status;
                }
                if let Some(gs) = game_settings
                    && st.game_settings.is_none()
                {
                    st.game_settings = Some(gs);
                }
                this.recompute_steam_sync_status(cx);
                cx.notify();
            });
        }));
        self.perf_studio = Some(state);
        self.refresh_perf_game_probes(cx);
    }

    pub(crate) fn close_perf_studio(&mut self, cx: &mut Context<Self>) {
        self.perf_studio = None;
        self.set_overlay(None, cx);
        cx.notify();
    }

    /// Snapshot effective settings for the Studio's active scope (`Global` or `Game`).
    pub fn perf_snapshot(&self, cx: &App) -> PerfSnapshot {
        match self.perf_studio.as_ref() {
            Some(st) => PerfSnapshot::read(&st.scope, st.game_settings.as_ref(), cx),
            None => PerfSnapshot::read(&PerfScope::Global, None, cx),
        }
    }

    pub fn perf_studio_rows(&self, cx: &App) -> Vec<PerfRow> {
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
                let show_rtss_card = cfg!(target_os = "windows") || {
                    #[cfg(test)]
                    {
                        st.force_rtss_card_for_test
                    }
                    #[cfg(not(test))]
                    {
                        false
                    }
                };
                if show_rtss_card {
                    rows.push(PerfRow::RtssStatus);
                }
                rows.push(PerfRow::HudEnabled);
                if !snap.hud_enabled {
                    if !cfg!(target_os = "windows") {
                        rows.push(PerfRow::FpsLimit);
                    }
                } else {
                    rows.push(PerfRow::HudPreset);
                    if snap.hud_profile.orientation
                        != irori_settings_schema::HudOrientation::Horizontal
                    {
                        rows.push(PerfRow::HudPosition);
                    }
                    rows.push(PerfRow::BgAlpha);
                    if irori_settings_schema::HudBackend::current().uses_rich_profile() {
                        rows.push(PerfRow::HudTextColor);
                    }
                    rows.push(PerfRow::HudOrientation);
                    if !cfg!(target_os = "windows") {
                        rows.push(PerfRow::FpsLimit);
                    }
                    // VSync requires swapchain init at launch (MangoHud on Linux).
                    if cfg!(target_os = "linux") && !has_running {
                        rows.push(PerfRow::Vsync);
                    }
                    rows.extend([
                        PerfRow::FontScale,
                        PerfRow::MetricFps,
                        PerfRow::MetricFrametimeGraph,
                        PerfRow::HudCustomize,
                    ]);
                }
                rows
            }
            PerfTab::FrameGen => {
                if cfg!(target_os = "linux") {
                    rows.extend(frame_gen_rows(&snap.lsfg, &snap.afmf, &st.frame_gen_status));
                    if st.layer_check != Some(true) {
                        rows.retain(|row| !matches!(row, PerfRow::FgInstall(_)));
                    }
                    if snap.lsfg.enabled || snap.afmf.enabled {
                        let ix = rows
                            .iter()
                            .position(|r| {
                                matches!(r, PerfRow::LsfgMultiplier | PerfRow::MakoTargetFps)
                            })
                            .or_else(|| rows.iter().position(|r| matches!(r, PerfRow::FgMethod)));
                        if let Some(ix) = ix {
                            rows.insert(ix + 1, PerfRow::SampleFps);
                        }
                    }
                }
                rows
            }
            PerfTab::PostFx => {
                push_postfx_rows(&mut rows, &snap, st);
                rows
            }
            PerfTab::Upscaling => {
                push_gamescope_rows(&mut rows, &snap, false);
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
    #[doc(hidden)]
    pub fn options_perf_rows(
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
        let can_optiscaler = irori_services_media_tuning::supports_reshade(game);
        let opti_installed = st.optiscaler_installed == Some(true);
        let mut rows = Vec::new();

        match tab {
            OptionsTab::Performance => {
                // 1. Frame Pacing (Linux/macOS; Windows users configure FPS limits in external RTSS)
                if !cfg!(target_os = "windows") {
                    rows.push(PerfRow::FpsLimit);
                }
                // Early/Late is MangoHud-only; hide when Gamescope owns the session
                // (DXVK/VKD3D or Gamescope caps FPS there instead of MangoHud).
                if cfg!(target_os = "linux")
                    && has_mangohud_bin()
                    && !snap.gamescope.is_enabled()
                    && snap.hud_profile.fps_limit.is_some_and(|v| v > 0)
                {
                    rows.push(PerfRow::FpsLimitMethod);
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

                // 3. Performance HUD (unified RTSS status card on Windows + Preset/Customize)
                let show_rtss_card = cfg!(target_os = "windows") || {
                    #[cfg(test)]
                    {
                        st.force_rtss_card_for_test
                    }
                    #[cfg(not(test))]
                    {
                        false
                    }
                };
                if cfg!(any(target_os = "linux", target_os = "windows")) || show_rtss_card {
                    if show_rtss_card {
                        rows.push(PerfRow::RtssStatus);
                    }
                    rows.push(PerfRow::HudEnabled);
                    if snap.hud_enabled {
                        rows.extend([PerfRow::HudPreset, PerfRow::HudCustomize]);
                    }
                }
                rows
            }
            OptionsTab::DisplayScaling => {
                push_gamescope_rows(&mut rows, &snap, true);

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
                push_postfx_rows(&mut rows, &snap, st);
                rows
            }
            OptionsTab::Manage
            | OptionsTab::Compatibility
            | OptionsTab::Saves
            | OptionsTab::Controller
            | OptionsTab::Cheats
            | OptionsTab::Textures => rows,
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
                        g.gamescope = irori_settings_schema::GamescopeSettings::default();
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
            st.set_toast(t("bigpicture.perf.reset_done"), false);
        }
        self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    pub(crate) fn perf_studio_toggle_scope(&mut self, cx: &mut Context<Self>) {
        self.open_perf_scope_picker(cx);
    }

    pub(crate) fn perf_studio_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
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
                    self.emit_cue(irori_ui_bigpicture::nav_sound::Cue::Move, cx);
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
        if input == GamepadInput::NextTrigger
            || self.perf_studio.as_ref().is_some_and(|s| s.preview_only)
        {
            if let Some(st) = self.perf_studio.as_ref()
                && matches!(input, GamepadInput::Up | GamepadInput::Down)
            {
                let handle = &st.preview_scroll;
                let step = window.rem_size() * if input == GamepadInput::Down { -5. } else { 5. };
                let mut offset = handle.offset();
                offset.y = (offset.y + step).clamp(-handle.max_offset().y, Default::default());
                handle.set_offset(offset);
                cx.notify();
            }
            if matches!(
                input,
                GamepadInput::NextTrigger
                    | GamepadInput::Back
                    | GamepadInput::Menu
                    | GamepadInput::Confirm
            ) {
                self.toggle_perf_preview(cx);
            }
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
            GamepadInput::Up | GamepadInput::Down => {
                if let Some(st) = self.perf_studio.as_mut() {
                    st.ix = if input == GamepadInput::Up {
                        st.ix.saturating_sub(1)
                    } else {
                        (st.ix + 1).min(last)
                    };
                    st.scroll.scroll_to_item(st.ix);
                }
            }
            GamepadInput::Left | GamepadInput::Right => {
                let ix = self.perf_studio.as_ref().map_or(0, |s| s.ix).min(last);
                if let Some(
                    row @ (PerfRow::HudPreset
                    | PerfRow::HudPosition
                    | PerfRow::HudTextColor
                    | PerfRow::BgAlpha
                    | PerfRow::LsfgModel
                    | PerfRow::LsfgMultiplier
                    | PerfRow::LsfgFlowScale
                    | PerfRow::MakoTargetFps
                    | PerfRow::SampleFps),
                ) = rows.get(ix)
                {
                    self.perf_studio_apply_row(
                        row.clone(),
                        if input == GamepadInput::Right { 1 } else { -1 },
                        cx,
                    );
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
        match row {
            PerfRow::OptiInstall => {
                let st = self.perf_studio.as_ref();
                if st.is_some_and(|s| s.optiscaler_installed == Some(true)) {
                    self.open_picker(crate::picker::PickerKind::OptiscalerAction, cx);
                } else if let Some(kind) = st.and_then(|s| s.optiscaler_unmanaged) {
                    let proxy = self.perf_snapshot(cx).optiscaler.proxy_dll;
                    let file = if proxy.trim().is_empty() {
                        "dxgi.dll".to_string()
                    } else {
                        proxy
                    };
                    self.open_picker(
                        crate::picker::PickerKind::OptiscalerOverwrite { file, kind },
                        cx,
                    );
                } else {
                    self.install_perf_optiscaler(false, cx);
                }
            }
            PerfRow::ShaderPack(pack) => {
                let installed = self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.vkbasalt_status.installed_packs.contains(&pack));
                if installed {
                    self.open_picker(crate::picker::PickerKind::ShaderPackAction { pack }, cx);
                } else {
                    self.install_perf_shader_pack(pack, cx);
                }
            }
            _ if crate::picker::PerfSliderRow::from_perf_row(&row).is_some() => {
                if let Some(slider_row) = crate::picker::PerfSliderRow::from_perf_row(&row) {
                    self.open_slider_picker(slider_row, cx);
                }
            }
            _ if crate::picker::PerfChoiceRow::from_perf_row(&row).is_some() => {
                if let Some(choice_row) = crate::picker::PerfChoiceRow::from_perf_row(&row) {
                    self.open_picker(
                        crate::picker::PickerKind::PerfChoice { row: choice_row },
                        cx,
                    );
                }
            }
            _ => self.perf_studio_apply_row(row, 1, cx),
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
                        g.gamescope = irori_settings_schema::GamescopeSettings::default();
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
                        let def = irori_settings_schema::AppSettings::default().big_picture;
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

fn push_gamescope_rows(rows: &mut Vec<PerfRow>, snap: &PerfSnapshot, require_bin: bool) {
    if !cfg!(target_os = "linux") {
        return;
    }
    rows.push(PerfRow::GamescopeEnabled);
    if snap.gamescope.is_enabled() && (!require_bin || has_gamescope_bin()) {
        rows.push(PerfRow::GamescopeUpscale);
        if snap.gamescope.enable_upscaling {
            rows.push(PerfRow::GamescopeResolution);
        }
        rows.extend([PerfRow::GamescopeHdr, PerfRow::GamescopeWindow]);
    }
}

fn push_postfx_rows(rows: &mut Vec<PerfRow>, snap: &PerfSnapshot, st: &PerfStudioState) {
    if !cfg!(target_os = "linux") {
        return;
    }
    rows.push(PerfRow::VkBasaltEnabled);
    if snap.vkbasalt.enabled {
        rows.extend([
            PerfRow::VkCas,
            PerfRow::VkFxaa,
            PerfRow::VkSmaa,
            PerfRow::VkDls,
        ]);
        rows.extend(SHADER_PACKS.iter().map(|spec| PerfRow::ShaderPack(spec.id)));
        rows.extend(
            st.vkbasalt_status
                .fx_effects
                .iter()
                .cloned()
                .map(PerfRow::FxShader),
        );
    }
}
