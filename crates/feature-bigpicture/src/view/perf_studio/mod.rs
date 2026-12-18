//! Large 10-foot Performance Studio modal (`Overlay::PerfStudio`) giving
//! controller-first access to MangoHud, Frame Generation (LSFG-VK / MAKO /
//! AFMF), vkBasalt / ReShade Post-FX, Upscaling (Gamescope / OptiScaler), and
//! System / Background rules with a live contextual preview pane.

pub(crate) mod actions;
pub(crate) mod apply;
pub(crate) mod descriptors;
pub(crate) mod hud_customizer;
pub(crate) mod preview;
pub(crate) mod render;
pub(crate) mod rows;
pub(crate) mod scope_picker;
pub(crate) mod steam_sync;

use gpui_kit::assets::IconName;
use gpui_kit::{ScrollHandle, SharedString, Task};
use irori_core::{AfmfSettings, GameId, GameSettings, HudPreset, LsfgSettings};
use irori_services::frame_gen::{FrameGenInstallKind, FrameGenToolStatus};
use irori_services::steam_launch_compose::SteamGameLaunchExtras;
use irori_services::vkbasalt::{ShaderPackId, VkBasaltStatus};
use irori_ui::i18n::t;
#[cfg(test)]
pub(crate) use irori_ui::perf::perf_domain::PERF_FPS_CAPS as STUDIO_FPS_CAPS;
pub(crate) use irori_ui::perf::perf_domain::{
    AFMF_MIN_FPS, AFMF_MODES, AFMF_SEARCH, FrameGenMethod, GAMESCOPE_RESOLUTIONS,
    GAMESCOPE_SCALERS, GAMESCOPE_WINDOWS, HUD_POSITIONS_SIX as STUDIO_HUD_POSITIONS,
    HUD_PRESETS_ALL as STUDIO_HUD_PRESETS, LSFG_MULTIPLIERS, MAKO_SCALERS, MAKO_TARGET_FPS,
    OPTI_DX11_UPSCALERS, OPTI_DX12_UPSCALERS, OPTI_FG_INPUTS, OPTI_FG_OUTPUTS,
    OPTI_LATENCY_FLEX_SLOTS, OPTI_LOW_LATENCY, OPTI_PROXY_DLLS, OPTI_SPOOF_STATES, OptiFsr4Mode,
    active_opti_fsr4, apply_opti_fsr4, fps_cap_options, step_bg_alpha, step_flow_scale,
    step_font_scale, step_gamescope_resolution, step_hud_orientation, step_hud_position_six,
    step_hud_preset_all, step_lsfg_multiplier, step_opti_latency_flex, step_percent_clamped,
    step_perf_fps_limit as step_studio_fps_limit, step_slice, step_str_slice, step_vsync,
};
pub(crate) use irori_ui::perf::{PerfConflict, PerfScope, detect_conflicts};

/// Cached host binary check for `mangohud` on Linux (deterministic in unit tests).
pub(crate) fn has_mangohud_bin() -> bool {
    #[cfg(test)]
    {
        cfg!(target_os = "linux")
    }
    #[cfg(not(test))]
    {
        irori_ui::perf::perf_probes::has_mangohud_bin()
    }
}

/// Cached host binary check for `gamescope` on Linux (deterministic in unit tests).
pub(crate) fn has_gamescope_bin() -> bool {
    #[cfg(test)]
    {
        cfg!(target_os = "linux")
    }
    #[cfg(not(test))]
    {
        irori_ui::perf::perf_probes::has_gamescope_bin()
    }
}

/// Cached filesystem check for Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer manifest.
pub(crate) fn has_mesa_anti_lag_layer() -> bool {
    irori_ui::perf::perf_probes::has_mesa_anti_lag_layer()
}

/// Top-level tabs in the Performance Studio, switched with `LB` / `RB`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PerfTab {
    #[default]
    Hud,
    FrameGen,
    PostFx,
    Upscaling,
    System,
}

impl PerfTab {
    pub(crate) const ALL: [Self; 5] = [
        Self::Hud,
        Self::FrameGen,
        Self::PostFx,
        Self::Upscaling,
        Self::System,
    ];

    /// Tabs that apply live on the fly while a game is running.
    pub(crate) const LIVE_ONLY: [Self; 2] = [Self::Hud, Self::System];

    pub(crate) fn visible(has_running: bool) -> &'static [Self] {
        if has_running {
            &Self::LIVE_ONLY
        } else {
            &Self::ALL
        }
    }

    pub(crate) fn step_in(self, tabs: &[Self], delta: isize) -> Self {
        let ix = tabs.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let len = tabs.len() as isize;
        tabs[(ix + delta).rem_euclid(len) as usize]
    }

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Self::Hud => "bigpicture.perf.tab.hud",
            Self::FrameGen => "bigpicture.perf.tab.framegen",
            Self::PostFx => "bigpicture.perf.tab.postfx",
            Self::Upscaling => "bigpicture.perf.tab.upscaling",
            Self::System => "bigpicture.perf.tab.system",
        })
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            Self::Hud => IconName::Gauge,
            Self::FrameGen => IconName::Scaling,
            Self::PostFx => IconName::Palette,
            Self::Upscaling => IconName::Monitor,
            Self::System => IconName::Flame,
        }
    }
}

pub(crate) fn frame_gen_method_label(method: FrameGenMethod) -> SharedString {
    match method.brand_name() {
        Some(brand) => SharedString::new_static(brand),
        None => t("bigpicture.toggle.off"),
    }
}

pub(crate) fn active_frame_gen_method(lsfg: &LsfgSettings, afmf: &AfmfSettings) -> FrameGenMethod {
    irori_ui::perf::perf_domain::active_frame_gen_method(lsfg, afmf, false)
}

pub(crate) fn apply_frame_gen_method(
    lsfg: &mut LsfgSettings,
    afmf: &mut AfmfSettings,
    method: FrameGenMethod,
) {
    irori_ui::perf::perf_domain::apply_frame_gen_method(lsfg, afmf, None, method);
}

/// Interactive row in the Performance Studio left column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PerfRow {
    // Steam Launch Options sync banner row (shown in Steam game scope when out of sync)
    SteamApply,

    // HUD tab
    RtssInstall,
    HudEnabled,
    HudPreset,
    HudPosition,
    HudCustomize,
    HudOrientation,
    FpsLimit,
    FpsLimitMethod,
    RtssFramePacing,
    RtssMaxPrecision,
    Vsync,
    FontScale,
    BgAlpha,
    MetricFps,
    MetricFrametimeGraph,
    MetricFps1Low,
    MetricGpu,
    MetricCpu,
    MetricRam,
    MetricBattery,

    // Frame Generation tab
    FgMethod,
    FgInstall(FrameGenInstallKind),
    LsfgMultiplier,
    LsfgFlowScale,
    LsfgPerfMode,
    MakoAdaptive,
    MakoTargetFps,
    MakoScalingMethod,
    MakoScalingSharpness,
    MakoUltraPerf,
    AfmfMode,
    AfmfSearch,
    AfmfPacing,
    AfmfMinFps,
    AfmfHudDetect,

    // Post-FX (vkBasalt / ReShade) tab
    VkBasaltEnabled,
    VkCas,
    VkFxaa,
    VkSmaa,
    VkDls,
    ShaderPack(ShaderPackId),
    FxShader(String),

    // Upscaling & Display tab
    GamescopeEnabled,
    GamescopeUpscale,
    GamescopeResolution,
    GamescopeHdr,
    GamescopeWindow,
    OptiInstall,
    OptiChannel,
    OptiProxyDll,
    OptiPatcher,
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiReflex,
    OptiLowLatency,
    OptiLatencyFlex,
    OptiSpoofDxgi,
    OptiSpoofStreamline,
    OptiFsr4Mode,
    XessUpgrade,

    // OptiScaler Frame Generation (OptiFG)
    OptiFgInput,
    OptiFgOutput,
    OptiMlfgRdna3,

    // System & Background tab
    GameMode,
    AmdAntiLag,
    MesaGlthread,
    BgMute,
    BgFpsCap,
    BgPausePlaytime,
}

/// Frame generation methods available on the current GPU (keeping `current`
/// visible if already enabled).
pub(crate) fn visible_frame_gen_methods(
    status: &FrameGenToolStatus,
    current: FrameGenMethod,
) -> Vec<FrameGenMethod> {
    irori_ui::perf::perf_domain::visible_frame_gen_methods(
        status.has_amd_gpu,
        status.has_nvidia_gpu,
        false,
        current,
    )
}

pub(crate) fn perf_conflicts(
    snap: &actions::PerfSnapshot,
    st: &PerfStudioState,
) -> Vec<PerfConflict> {
    detect_conflicts(snap, &st.frame_gen_status)
}

/// Live state for `Overlay::PerfStudio`.
pub(crate) struct PerfStudioState {
    pub(crate) tab: PerfTab,
    pub(crate) ix: usize,
    pub(crate) scope: PerfScope,
    /// Running or focused game that `Y` can switch scope to.
    pub(crate) candidate_game: Option<(GameId, String)>,
    /// Loaded effective per-game settings when editing a game scope.
    pub(crate) game_settings: Option<GameSettings>,
    /// Whether OptiScaler is installed in the scoped game (`None` in Global scope or unknown).
    pub(crate) optiscaler_installed: Option<bool>,
    /// Whether an installed OptiScaler is currently enabled (not renamed `.disabled`).
    pub(crate) optiscaler_enabled: Option<bool>,
    /// Installed OptiScaler version tag when managed by Irori (e.g. `v0.9.5` or `nightly-20261213`).
    pub(crate) optiscaler_version: Option<SharedString>,
    /// Whether the installed OptiScaler manifest enables Apex Neural Rendering FG.
    pub(crate) optiscaler_anr_fg: bool,
    /// Unmanaged/manual OptiScaler detected on disk without an Irori manifest.
    pub(crate) optiscaler_unmanaged: Option<irori_services::ExistingDllKind>,
    /// True while installing, toggling, or removing OptiScaler for the scoped game.
    pub(crate) opti_busy: bool,
    /// Cached real per-game Steam Launch Options extras (DLL overrides, OptiScaler env, GPU).
    pub(crate) steam_extras: SteamGameLaunchExtras,
    /// Cached Steam `localconfig.vdf` probe for the scoped Steam game.
    pub(crate) steam_probe: Option<steam_sync::SteamProbeCache>,
    /// Effective Steam Launch Options sync status for the active scope.
    pub(crate) steam_sync: steam_sync::SteamSyncStatus,
    /// Inline 10-foot confirmation when closing Steam (`Some(0)` = Confirm, `Some(1)` = Cancel).
    pub(crate) steam_confirm: Option<usize>,
    /// Inline 10-foot Scope / Game picker opened with `Y` or by clicking the scope pill.
    pub(crate) scope_picker: Option<scope_picker::ScopePickerState>,
    /// Scroll handle keeping the controller-focused row inside the viewport.
    pub(crate) scroll: ScrollHandle,
    pub(crate) vkbasalt_status: VkBasaltStatus,
    pub(crate) frame_gen_status: FrameGenToolStatus,
    pub(crate) rtss_status: irori_services::rtss::RtssStatusSnapshot,
    pub(crate) has_nvidia_gpu: bool,
    /// Whether Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer manifest exists on this Linux host.
    pub(crate) mesa_anti_lag_available: bool,
    /// Whether Feral GameMode's `gamemoderun` binary exists on `$PATH` on this Linux host.
    pub(crate) gamemode_available: bool,
    pub(crate) busy_label: Option<SharedString>,
    pub(crate) busy_pack: Option<ShaderPackId>,
    pub(crate) busy_fg: Option<FrameGenInstallKind>,
    pub(crate) status_msg: Option<(SharedString, bool)>,
    pub(crate) pending_toast: Option<(SharedString, bool)>,
    pub(crate) _load_task: Option<Task<()>>,
    pub(crate) _steam_probe_task: Option<Task<()>>,
    pub(crate) _opti_probe_task: Option<Task<()>>,
    pub(crate) _install_task: Option<Task<()>>,
}

impl PerfStudioState {
    pub(crate) fn new(
        tab: PerfTab,
        scope: PerfScope,
        candidate_game: Option<(GameId, String)>,
        game_settings: Option<GameSettings>,
    ) -> Self {
        Self {
            tab,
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
            scope_picker: None,
            scroll: ScrollHandle::new(),
            vkbasalt_status: VkBasaltStatus::default(),
            frame_gen_status: FrameGenToolStatus::default(),
            rtss_status: irori_services::rtss::RtssStatusSnapshot {
                installed: cfg!(test),
                ..Default::default()
            },
            has_nvidia_gpu: false,
            mesa_anti_lag_available: has_mesa_anti_lag_layer(),
            gamemode_available: irori_ui::perf::perf_probes::cached_has_gamemode_bin(),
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

pub(crate) fn hud_preset_label(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
        HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
        HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
        HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
        HudPreset::Custom => "bigpicture.perf.preset_custom_v",
        HudPreset::CustomHorizontal => "bigpicture.perf.preset_custom_h",
    })
}

pub(crate) fn hud_preset_desc(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "bigpicture.perf.preset_desc.minimal",
        HudPreset::HorizontalCompact => "bigpicture.perf.preset_desc.compact",
        HudPreset::BalancedGaming => "bigpicture.perf.preset_desc.balanced",
        HudPreset::FullDiagnostics => "bigpicture.perf.preset_desc.full",
        HudPreset::Custom | HudPreset::CustomHorizontal => "bigpicture.perf.preset_desc.custom",
    })
}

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
            if !status.lsfg_vk_installed {
                rows.push(PerfRow::FgInstall(FrameGenInstallKind::LsfgVk));
            }
            rows.extend([
                PerfRow::LsfgMultiplier,
                PerfRow::LsfgFlowScale,
                PerfRow::LsfgPerfMode,
            ]);
        }
        FrameGenMethod::Mako => {
            rows.push(PerfRow::MakoAdaptive);
            if lsfg.adaptive_mode {
                rows.push(PerfRow::MakoTargetFps);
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
            if !status.afmf_installed {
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
