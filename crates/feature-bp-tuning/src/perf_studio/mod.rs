//! Large 10-foot Performance Studio modal (`Overlay::PerfStudio`) giving
//! controller-first access to MangoHud, Frame Generation (LSFG-VK / MAKO /
//! AFMF), vkBasalt / ReShade Post-FX, Upscaling (Gamescope / OptiScaler), and
//! System / Background rules with a live contextual preview pane.

pub mod actions;
pub(crate) mod apply;
pub(crate) mod descriptors;
mod generators;
pub mod hud_customizer;
pub(crate) mod preview;
pub(crate) mod render;
pub(crate) mod rows;
pub mod scope_picker;
pub mod steam_sync;

use gpui_kit::{ScrollHandle, SharedString, Task};
use irori_core::GameId;
use irori_services::frame_gen::{FrameGenInstallKind, FrameGenToolStatus};
use irori_services::steam_launch_compose::SteamGameLaunchExtras;
use irori_services_media_tuning::vkbasalt_packs::{ShaderPackId, VkBasaltStatus};
use irori_settings_schema::{AfmfSettings, GameSettings, LsfgSettings};
pub(crate) use irori_ui_bigpicture::types::{
    PerfRow, PerfTab, active_frame_gen_method, apply_frame_gen_method, frame_gen_method_label,
    has_gamescope_bin, has_mangohud_bin, has_mesa_anti_lag_layer, hud_preset_desc,
    hud_preset_label, visible_frame_gen_methods,
};
pub(crate) use irori_ui_dialogs::perf::perf_domain::{
    AFMF_MIN_FPS, FrameGenMethod, GAMESCOPE_RESOLUTIONS, GAMESCOPE_SCALERS,
    HUD_POSITIONS_SIX as STUDIO_HUD_POSITIONS, HUD_PRESETS_ALL as STUDIO_HUD_PRESETS,
    MAKO_TARGET_FPS, OPTI_LATENCY_FLEX_SLOTS, OPTI_SPOOF_STATES, OptiFsr4Mode, active_opti_fsr4,
    apply_opti_fsr4, fps_cap_options, frame_multipliers, step_bg_alpha, step_flow_scale,
    step_font_scale, step_gamescope_resolution, step_hud_orientation, step_hud_position_six,
    step_hud_preset_all, step_lsfg_multiplier, step_opti_latency_flex, step_percent_clamped,
    step_perf_fps_limit as step_studio_fps_limit, step_slice, step_str_slice, step_vsync,
};
#[cfg(test)]
pub(crate) use irori_ui_dialogs::perf::perf_domain::{OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS};
pub(crate) use irori_ui_dialogs::perf::{PerfConflict, PerfScope, detect_conflicts};

pub fn perf_conflicts(snap: &actions::PerfSnapshot, st: &PerfStudioState) -> Vec<PerfConflict> {
    detect_conflicts(snap, &st.frame_gen_status)
}

/// Live state for `Overlay::PerfStudio`.
pub struct PerfStudioState {
    pub(crate) sample_fps: u32,
    pub(crate) preview_only: bool,
    pub(crate) preview_scroll: ScrollHandle,
    pub(crate) layer_check: Option<bool>,
    pub tab: PerfTab,
    pub ix: usize,
    pub scope: PerfScope,
    /// Running or focused game that `Y` can switch scope to.
    pub candidate_game: Option<(GameId, String)>,
    /// Loaded effective per-game settings when editing a game scope.
    pub game_settings: Option<GameSettings>,
    /// Whether OptiScaler is installed in the scoped game (`None` in Global scope or unknown).
    pub optiscaler_installed: Option<bool>,
    /// Whether an installed OptiScaler is currently enabled (not renamed `.disabled`).
    pub optiscaler_enabled: Option<bool>,
    /// Installed OptiScaler version tag when managed by Irori (e.g. `v0.9.5` or `nightly-20261213`).
    pub optiscaler_version: Option<SharedString>,
    /// Whether the installed OptiScaler manifest enables Apex Neural Rendering FG.
    pub optiscaler_anr_fg: bool,
    /// Unmanaged/manual OptiScaler detected on disk without an Irori manifest.
    pub optiscaler_unmanaged: Option<irori_services_media_tuning::ExistingDllKind>,
    /// True while installing, toggling, or removing OptiScaler for the scoped game.
    pub opti_busy: bool,
    /// Cached real per-game Steam Launch Options extras (DLL overrides, OptiScaler env, GPU).
    pub steam_extras: SteamGameLaunchExtras,
    /// Cached Steam `localconfig.vdf` probe for the scoped Steam game.
    pub steam_probe: Option<steam_sync::SteamProbeCache>,
    /// Effective Steam Launch Options sync status for the active scope.
    pub steam_sync: steam_sync::SteamSyncStatus,
    /// Inline 10-foot confirmation when closing Steam (`Some(0)` = Confirm, `Some(1)` = Cancel).
    pub steam_confirm: Option<usize>,
    pub(crate) verifying_apply: Option<GameId>,
    pub(crate) exit_after_apply: bool,
    pub(crate) extras_ready: bool,
    /// Inline 10-foot Scope / Game picker opened with `Y` or by clicking the scope pill.
    pub scope_picker: Option<scope_picker::ScopePickerState>,
    /// Scroll handle keeping the controller-focused row inside the viewport.
    pub scroll: ScrollHandle,
    pub vkbasalt_status: VkBasaltStatus,
    pub frame_gen_status: FrameGenToolStatus,
    pub rtss_status: irori_services_media_tuning::rtss::RtssStatusSnapshot,
    #[cfg(test)]
    pub force_rtss_card_for_test: bool,
    pub has_nvidia_gpu: bool,
    /// Whether Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer manifest exists on this Linux host.
    pub mesa_anti_lag_available: bool,
    /// Whether Feral GameMode's `gamemoderun` binary exists on `$PATH` on this Linux host.
    pub gamemode_available: bool,
    pub busy_label: Option<SharedString>,
    pub busy_pack: Option<ShaderPackId>,
    pub busy_fg: Option<FrameGenInstallKind>,
    pub status_msg: Option<(SharedString, bool)>,
    pub pending_toast: Option<(SharedString, bool)>,
    pub(crate) _load_task: Option<Task<()>>,
    pub(crate) _steam_probe_task: Option<Task<()>>,
    pub(crate) _opti_probe_task: Option<Task<()>>,
    pub(crate) _install_task: Option<Task<()>>,
}

impl PerfStudioState {
    pub(crate) fn readiness(
        &self,
        snap: &actions::PerfSnapshot,
    ) -> irori_ui_bigpicture::performance::Readiness {
        self.method_readiness(
            irori_ui_dialogs::perf::perf_domain::active_frame_gen_method(
                &snap.lsfg,
                &snap.afmf,
                snap.smooth_motion,
            ),
        )
    }

    fn method_readiness(
        &self,
        method: FrameGenMethod,
    ) -> irori_ui_bigpicture::performance::Readiness {
        irori_ui_bigpicture::performance::Readiness::for_method(
            method,
            (self.layer_check == Some(true)).then_some(&self.frame_gen_status),
            self.layer_check.is_none() || self.busy_fg.is_some(),
        )
    }

    pub(crate) fn restart_available(&self, cx: &gpui_kit::App) -> bool {
        use irori_services_media_tuning::{
            performance::launch_performance, tuning_controller::restart_target_game,
        };
        use irori_ui_bigpicture::performance::Readiness;
        let backend = irori_ui::backend(cx);
        let Some(id) = restart_target_game(self.scope.game_id(), &backend.running_games()) else {
            return false;
        };
        let Some(launch) = launch_performance(&backend, &id) else {
            return false;
        };
        // A single game can inherit edits from the global editor. Respect its
        // cached overrides and never read a settings file during rendering.
        let effective;
        let gs = if self.scope.game_id().is_some() {
            let Some(gs) = self.game_settings.as_ref() else {
                return false;
            };
            gs
        } else {
            let defaults = &irori_ui::models(cx).settings.read(cx).app.game;
            if let Some(overrides) = backend.settings.cached_overrides(&id) {
                effective = overrides.apply(defaults);
                &effective
            } else {
                defaults
            }
        };
        launch.other_changed(gs)
            || (launch.generator_changed(gs)
                && self.method_readiness(
                    irori_ui_dialogs::perf::perf_domain::active_frame_gen_method(
                        &gs.lsfg,
                        &gs.afmf,
                        gs.smooth_motion,
                    ),
                ) == Readiness::Ready)
    }

    pub(crate) fn new(
        tab: PerfTab,
        scope: PerfScope,
        candidate_game: Option<(GameId, String)>,
        game_settings: Option<GameSettings>,
    ) -> Self {
        Self {
            tab,
            sample_fps: 30,
            preview_only: false,
            preview_scroll: ScrollHandle::new(),
            layer_check: None,
            ix: 0,
            scope,
            candidate_game,
            game_settings,
            optiscaler_installed: None,
            optiscaler_enabled: None,
            optiscaler_version: None,
            optiscaler_anr_fg: false,
            optiscaler_unmanaged: None,
            opti_busy: false,
            steam_extras: SteamGameLaunchExtras::default(),
            steam_probe: None,
            steam_sync: steam_sync::SteamSyncStatus::NotSteam,
            steam_confirm: None,
            verifying_apply: None,
            exit_after_apply: false,
            extras_ready: false,
            scope_picker: None,
            scroll: ScrollHandle::new(),
            vkbasalt_status: VkBasaltStatus::default(),
            frame_gen_status: FrameGenToolStatus::default(),
            rtss_status: if irori_ui_bigpicture::is_test_mode() {
                irori_services_media_tuning::rtss::RtssStatusSnapshot {
                    state: irori_services_media_tuning::rtss::RtssState::RunningStandard,
                    installed: true,
                    running: true,
                    osd_writable: true,
                    ..Default::default()
                }
            } else {
                irori_services_media_tuning::rtss::RtssStatusSnapshot::default()
            },
            #[cfg(test)]
            force_rtss_card_for_test: false,
            has_nvidia_gpu: false,
            mesa_anti_lag_available: has_mesa_anti_lag_layer(),
            gamemode_available: irori_ui_dialogs::perf::perf_probes::cached_has_gamemode_bin(),
            busy_label: None,
            busy_pack: None,
            busy_fg: None,
            status_msg: None,
            pending_toast: None,
            _load_task: None,
            _steam_probe_task: None,
            _opti_probe_task: None,
            _install_task: None,
        }
    }

    pub(super) fn set_toast(&mut self, msg: SharedString, is_err: bool) {
        let pair = (msg, is_err);
        self.status_msg = Some(pair.clone());
        self.pending_toast = Some(pair);
    }
}

pub(crate) use irori_ui_bigpicture::performance::LSFG_MODELS;

pub(crate) const LSFG_COLOR_SPACES: [&str; 4] = [
    "",
    irori_settings_schema::LSFG_COLOR_SPACE_SCRGB,
    irori_settings_schema::LSFG_COLOR_SPACE_HDR10,
    irori_settings_schema::LSFG_COLOR_SPACE_DCIP3,
];

/// Build the visible rows for `PerfTab::FrameGen` given current settings and
/// detected tool installation status.
pub(crate) fn frame_gen_rows(
    lsfg: &LsfgSettings,
    afmf: &AfmfSettings,
    status: &FrameGenToolStatus,
) -> Vec<PerfRow> {
    let method = active_frame_gen_method(lsfg, afmf);
    let mut rows = vec![PerfRow::FgMethod];
    match method {
        FrameGenMethod::Off | FrameGenMethod::SmoothMotion => {}
        FrameGenMethod::LsfgVk => {
            if !status.lsfg_vk_installed || status.lsfg_vk_update_available.is_some() {
                rows.push(PerfRow::FgInstall(FrameGenInstallKind::LsfgVk));
            }
            rows.extend([
                PerfRow::LsfgModel,
                PerfRow::LsfgMultiplier,
                PerfRow::LsfgFlowScale,
                PerfRow::LsfgHdr,
            ]);
            if lsfg.normalized_lsfg_model() != irori_settings_schema::LSFG_MODEL_4_0 {
                rows.push(PerfRow::LsfgPerfMode);
            }
        }
        FrameGenMethod::Mako => {
            rows.push(PerfRow::MakoAdaptive);
            if lsfg.adaptive_mode {
                if !lsfg.adaptive_target_refresh_rate {
                    rows.push(PerfRow::MakoTargetFps);
                }
            } else {
                rows.push(PerfRow::LsfgMultiplier);
            }
            rows.extend([PerfRow::LsfgFlowScale, PerfRow::MakoScalingMethod]);
            if !lsfg.scaling_method.trim().is_empty() {
                rows.push(PerfRow::MakoScalingSharpness);
            }
            rows.push(PerfRow::MakoUltraPerf);
        }
        FrameGenMethod::Afmf => {
            if !status.afmf_installed || status.afmf_update_available.is_some() {
                rows.push(PerfRow::FgInstall(FrameGenInstallKind::Afmf));
            }
            rows.extend([
                PerfRow::AfmfMode,
                PerfRow::AfmfSearch,
                PerfRow::AfmfPacing,
                PerfRow::AfmfMinFps,
                PerfRow::AfmfHudDetect,
            ]);
        }
    }
    rows
}

#[cfg(test)]
mod tests;
