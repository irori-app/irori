//! Large 10-foot Performance Studio modal (`Overlay::PerfStudio`) giving
//! controller-first access to MangoHud, Frame Generation (LSFG-VK / MAKO /
//! AFMF), vkBasalt / ReShade Post-FX, Upscaling (Gamescope / OptiScaler), and
//! System / Background rules with a live contextual preview pane.

pub(crate) mod actions;
pub(crate) mod apply;
pub(crate) mod hud_customizer;
pub(crate) mod preview;
pub(crate) mod probes;
pub(crate) mod render;
pub(crate) mod rows;
pub(crate) mod scope_picker;
pub(crate) mod steam_sync;

use gpui_kit::assets::IconName;
use gpui_kit::{ScrollHandle, SharedString, Task};
use irori_core::{
    AfmfSettings, GameId, GameSettings, HudOrientation, HudPosition, HudPreset, HudVsync,
    LAYER_LSFG_VK, LAYER_MAKO, LsfgSettings,
};
use irori_services::frame_gen::{FrameGenInstallKind, FrameGenToolStatus};
use irori_services::steam_launch_compose::SteamGameLaunchExtras;
use irori_services::vkbasalt::{ShaderPackId, VkBasaltStatus};
use irori_ui::i18n::t;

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

/// Whether edits apply to global defaults or a specific game's overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PerfScope {
    Global,
    Game(GameId, String),
}

impl PerfScope {
    pub(crate) fn game_id(&self) -> Option<&GameId> {
        match self {
            Self::Global => None,
            Self::Game(id, _) => Some(id),
        }
    }
}

/// Active Linux frame-generation engine selected on the `FrameGen` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameGenMethod {
    Off,
    LsfgVk,
    Mako,
    Afmf,
}

impl FrameGenMethod {
    pub(crate) const ALL: [Self; 4] = [Self::Off, Self::LsfgVk, Self::Mako, Self::Afmf];

    pub(crate) fn label(self) -> SharedString {
        match self {
            Self::Off => t("bigpicture.toggle.off"),
            Self::LsfgVk => SharedString::from("LSFG-VK"),
            Self::Mako => SharedString::from("MAKO"),
            Self::Afmf => SharedString::from("AFMF"),
        }
    }
}

pub(crate) fn active_frame_gen_method(lsfg: &LsfgSettings, afmf: &AfmfSettings) -> FrameGenMethod {
    if afmf.enabled {
        FrameGenMethod::Afmf
    } else if lsfg.enabled {
        if lsfg.layer.trim() == LAYER_MAKO {
            FrameGenMethod::Mako
        } else {
            FrameGenMethod::LsfgVk
        }
    } else {
        FrameGenMethod::Off
    }
}

pub(crate) fn apply_frame_gen_method(
    lsfg: &mut LsfgSettings,
    afmf: &mut AfmfSettings,
    method: FrameGenMethod,
) {
    match method {
        FrameGenMethod::Off => {
            lsfg.enabled = false;
            afmf.enabled = false;
        }
        FrameGenMethod::LsfgVk => {
            afmf.enabled = false;
            lsfg.enabled = true;
            lsfg.layer = LAYER_LSFG_VK.into();
            if lsfg.multiplier < 2 {
                lsfg.multiplier = 2;
            }
        }
        FrameGenMethod::Mako => {
            afmf.enabled = false;
            lsfg.enabled = true;
            lsfg.layer = LAYER_MAKO.into();
            if lsfg.multiplier < 2 {
                lsfg.multiplier = 2;
            }
            if lsfg.target_fps == 0 {
                lsfg.target_fps = 120;
            }
        }
        FrameGenMethod::Afmf => {
            lsfg.enabled = false;
            afmf.enabled = true;
        }
    }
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

/// Real runtime conflicts or missing dependencies surfaced in the Options stack bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PerfConflict {
    GamescopeAndFrameGen,
    FrameGenUncapped,
    LsfgMissingDll,
    MakoNotInstalled,
}

/// Frame generation methods available on the current GPU (keeping `current`
/// visible if already enabled).
pub(crate) fn visible_frame_gen_methods(
    status: &FrameGenToolStatus,
    current: FrameGenMethod,
) -> Vec<FrameGenMethod> {
    FrameGenMethod::ALL
        .into_iter()
        .filter(|&m| {
            m != FrameGenMethod::Afmf || status.has_amd_gpu || current == FrameGenMethod::Afmf
        })
        .collect()
}

pub(crate) fn perf_conflicts(
    snap: &actions::PerfSnapshot,
    st: &PerfStudioState,
) -> Vec<PerfConflict> {
    let mut out = Vec::new();
    let fg = active_frame_gen_method(&snap.lsfg, &snap.afmf);
    if fg != FrameGenMethod::Off {
        if snap.gamescope.is_enabled() {
            out.push(PerfConflict::GamescopeAndFrameGen);
        }
        if snap.hud_profile.fps_limit.is_none() {
            out.push(PerfConflict::FrameGenUncapped);
        }
        if fg == FrameGenMethod::LsfgVk && !st.frame_gen_status.lsfg_dll_found {
            out.push(PerfConflict::LsfgMissingDll);
        }
        if fg == FrameGenMethod::Mako && !st.frame_gen_status.mako_installed {
            out.push(PerfConflict::MakoNotInstalled);
        }
    }
    out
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
            gamemode_available: irori_services::steam_launch_compose::cached_has_gamemode_bin(),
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
}

pub(crate) const STUDIO_FPS_CAPS: [Option<u32>; 12] = [
    None,
    Some(30),
    Some(40),
    Some(45),
    Some(60),
    Some(72),
    Some(90),
    Some(120),
    Some(144),
    Some(165),
    Some(180),
    Some(240),
];

/// FPS limit choices for the Big Picture picker, inserting any non-standard
/// active cap (e.g. `171` configured on Desktop) in ascending order so it is
/// never hidden or lost when opening the picker.
pub(crate) fn fps_cap_options(current: Option<u32>) -> Vec<Option<u32>> {
    let mut caps = STUDIO_FPS_CAPS.to_vec();
    if let Some(val) = current.filter(|&v| v > 0)
        && !caps.contains(&Some(val))
    {
        let pos = caps
            .iter()
            .position(|c| c.is_some_and(|n| n > val))
            .unwrap_or(caps.len());
        caps.insert(pos, Some(val));
    }
    caps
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

pub(crate) const STUDIO_HUD_POSITIONS: [HudPosition; 6] = [
    HudPosition::TopLeft,
    HudPosition::TopCenter,
    HudPosition::TopRight,
    HudPosition::BottomLeft,
    HudPosition::BottomCenter,
    HudPosition::BottomRight,
];

pub(crate) const STUDIO_HUD_PRESETS: [HudPreset; 6] = [
    HudPreset::MinimalFps,
    HudPreset::HorizontalCompact,
    HudPreset::BalancedGaming,
    HudPreset::FullDiagnostics,
    HudPreset::Custom,
    HudPreset::CustomHorizontal,
];

pub(crate) const MAKO_TARGET_FPS: [u16; 6] = [60, 90, 120, 144, 165, 240];
pub(crate) const MAKO_SCALERS: [&str; 4] = ["", "fsr", "nis", "sgsm"];
pub(crate) const AFMF_MODES: [&str; 3] = ["", "quality", "performance"];
pub(crate) const AFMF_SEARCH: [&str; 3] = ["", "standard", "high"];
pub(crate) const AFMF_MIN_FPS: [u16; 4] = [0, 30, 40, 60];
pub(crate) const GAMESCOPE_SCALERS: [&str; 5] = ["", "fsr", "nis", "integer", "stretch"];
pub(crate) const GAMESCOPE_WINDOWS: [&str; 3] = ["fullscreen", "borderless", "windowed"];
pub(crate) const GAMESCOPE_RESOLUTIONS: [(&str, &str); 5] = [
    ("", ""),
    ("1280", "720"),
    ("1600", "900"),
    ("1920", "1080"),
    ("2560", "1440"),
];
pub(crate) const OPTI_PROXY_DLLS: [&str; 8] = [
    "dxgi.dll",
    "version.dll",
    "dbghelp.dll",
    "d3d12.dll",
    "wininet.dll",
    "winhttp.dll",
    "winmm.dll",
    "OptiScaler.asi",
];
pub(crate) const OPTI_DX12_UPSCALERS: [&str; 6] =
    ["auto", "xess", "fsr31", "fsr22", "fsr21", "dlss"];
pub(crate) const OPTI_DX11_UPSCALERS: [&str; 5] = ["auto", "xess", "fsr31", "fsr22", "dlss"];
pub(crate) const OPTI_LOW_LATENCY: [&str; 5] =
    ["auto", "antiLagVk", "antiLag2", "latencyFlex", "xell"];
pub(crate) const OPTI_SPOOF_STATES: [Option<bool>; 3] = [None, Some(true), Some(false)];
pub(crate) const OPTI_FG_INPUTS: [&str; 6] = ["auto", "nofg", "dlssg", "fsrfg", "xefg", "nukems"];
pub(crate) const OPTI_FG_OUTPUTS: [&str; 5] = ["auto", "nofg", "optifg", "fsrfg", "nukems"];

/// Active OptiScaler FSR 4 path (`Off`, `RDNA 4 FP8`, `RDNA 2/3 INT8`, `INT8 Lite`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptiFsr4Mode {
    Off,
    Rdna4,
    Rdna23,
    Int8Lite,
}

impl OptiFsr4Mode {
    pub(crate) const ALL: [Self; 4] = [Self::Off, Self::Rdna4, Self::Rdna23, Self::Int8Lite];

    pub(crate) fn step(self, delta: isize) -> Self {
        step_slice(&Self::ALL, self, delta)
    }
}

pub(crate) fn active_opti_fsr4(
    rdna4: bool,
    rdna23_env: bool,
    opti_i8: bool,
    gpu_mode: u8,
) -> OptiFsr4Mode {
    if gpu_mode == 4 {
        OptiFsr4Mode::Int8Lite
    } else if rdna23_env || opti_i8 || gpu_mode == 2 || gpu_mode == 3 {
        OptiFsr4Mode::Rdna23
    } else if rdna4 || gpu_mode == 1 {
        OptiFsr4Mode::Rdna4
    } else {
        OptiFsr4Mode::Off
    }
}

pub(crate) fn apply_opti_fsr4(mode: OptiFsr4Mode) -> (bool, bool, bool, u8) {
    match mode {
        OptiFsr4Mode::Off => (false, false, false, 0),
        OptiFsr4Mode::Rdna4 => (true, false, false, 1),
        OptiFsr4Mode::Rdna23 => (false, true, true, 2),
        OptiFsr4Mode::Int8Lite => (false, true, true, 4),
    }
}

pub(crate) fn step_slice<T: Copy + PartialEq>(slice: &[T], current: T, delta: isize) -> T {
    let ix = slice.iter().position(|v| *v == current).unwrap_or(0) as isize;
    let len = slice.len() as isize;
    slice[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn step_str_slice<'a>(slice: &[&'a str], current: &str, delta: isize) -> &'a str {
    let trimmed = current.trim();
    let ix = slice
        .iter()
        .position(|v| v.eq_ignore_ascii_case(trimmed))
        .unwrap_or(0) as isize;
    let len = slice.len() as isize;
    slice[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn step_studio_fps_limit(current: Option<u32>, delta: isize) -> Option<u32> {
    step_slice(&STUDIO_FPS_CAPS, current, delta)
}

pub(crate) fn step_hud_position_six(current: HudPosition, delta: isize) -> HudPosition {
    step_slice(&STUDIO_HUD_POSITIONS, current, delta)
}

pub(crate) fn step_hud_preset_all(current: HudPreset, delta: isize) -> HudPreset {
    step_slice(&STUDIO_HUD_PRESETS, current, delta)
}

pub(crate) fn step_hud_orientation(current: HudOrientation) -> HudOrientation {
    match current {
        HudOrientation::Vertical => HudOrientation::Horizontal,
        HudOrientation::Horizontal => HudOrientation::Vertical,
    }
}

pub(crate) fn step_vsync(current: HudVsync, delta: isize) -> HudVsync {
    step_slice(&HudVsync::ALL, current, delta)
}

pub(crate) fn step_font_scale(current: f32, delta: isize) -> f32 {
    const SLOTS: [f32; 6] = [0.75, 0.90, 1.0, 1.15, 1.30, 1.50];
    let nearest = SLOTS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map(|(i, _)| i)
        .unwrap_or(2) as isize;
    SLOTS[(nearest + delta).clamp(0, (SLOTS.len() - 1) as isize) as usize]
}

pub(crate) fn step_bg_alpha(current: f32, delta: isize) -> f32 {
    let pct = (current * 100.0).round() as i32;
    let next = (pct + (delta as i32) * 10).clamp(0, 100);
    (next as f32) / 100.0
}

pub(crate) fn step_lsfg_multiplier(current: u8, delta: isize) -> u8 {
    step_slice(&[2u8, 3, 4], current.clamp(2, 4), delta)
}

pub(crate) fn step_flow_scale(current: u8, delta: isize) -> u8 {
    let cur = if current == 0 { 100 } else { current } as i32;
    (cur + (delta as i32) * 5).clamp(25, 100) as u8
}

pub(crate) fn step_percent_clamped(current: u8, step: i32, delta: isize) -> u8 {
    (i32::from(current) + (delta as i32) * step).clamp(0, 100) as u8
}

pub(crate) fn step_gamescope_resolution(
    width: &str,
    height: &str,
    delta: isize,
) -> (&'static str, &'static str) {
    let w = width.trim();
    let h = height.trim();
    let ix = GAMESCOPE_RESOLUTIONS
        .iter()
        .position(|&(rw, rh)| rw == w && rh == h)
        .unwrap_or(0) as isize;
    let len = GAMESCOPE_RESOLUTIONS.len() as isize;
    GAMESCOPE_RESOLUTIONS[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn step_opti_latency_flex(enabled: bool, mode: u8, delta: isize) -> (bool, u8) {
    const SLOTS: [(bool, u8); 3] = [(false, 0), (true, 0), (true, 1)];
    let cur = if !enabled {
        0
    } else if mode == 1 {
        2
    } else {
        1
    };
    step_slice(&SLOTS, SLOTS[cur], delta)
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
        FrameGenMethod::Off => {}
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

pub(crate) use probes::{has_gamescope_bin, has_mangohud_bin, has_mesa_anti_lag_layer};

#[cfg(test)]
mod tests;
