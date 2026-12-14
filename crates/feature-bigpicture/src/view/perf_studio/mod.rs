//! Large 10-foot Performance Studio modal (`Overlay::PerfStudio`) giving
//! controller-first access to MangoHud, Frame Generation (LSFG-VK / MAKO /
//! AFMF), vkBasalt / ReShade Post-FX, Upscaling (Gamescope / OptiScaler), and
//! System / Background rules with a live contextual preview pane.

pub(crate) mod actions;
pub(crate) mod apply;
pub(crate) mod preview;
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
    pub const ALL: [Self; 5] = [
        Self::Hud,
        Self::FrameGen,
        Self::PostFx,
        Self::Upscaling,
        Self::System,
    ];

    /// Tabs that apply live on the fly while a game is running.
    pub const LIVE_ONLY: [Self; 2] = [Self::Hud, Self::System];

    pub fn visible(has_running: bool) -> &'static [Self] {
        if has_running {
            &Self::LIVE_ONLY
        } else {
            &Self::ALL
        }
    }

    pub fn step_in(self, tabs: &[Self], delta: isize) -> Self {
        let ix = tabs.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let len = tabs.len() as isize;
        tabs[(ix + delta).rem_euclid(len) as usize]
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Hud => "bigpicture.perf.tab.hud",
            Self::FrameGen => "bigpicture.perf.tab.framegen",
            Self::PostFx => "bigpicture.perf.tab.postfx",
            Self::Upscaling => "bigpicture.perf.tab.upscaling",
            Self::System => "bigpicture.perf.tab.system",
        })
    }

    pub fn icon(self) -> IconName {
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
    pub fn game_id(&self) -> Option<&GameId> {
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
    pub const ALL: [Self; 4] = [Self::Off, Self::LsfgVk, Self::Mako, Self::Afmf];

    pub fn step(self, delta: isize) -> Self {
        let ix = Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(ix + delta).rem_euclid(len) as usize]
    }

    pub fn label(self) -> SharedString {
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
    HudEnabled,
    HudPreset,
    HudPosition,
    HudOrientation,
    FpsLimit,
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
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiFsr4Mode,
    XessUpgrade,
    OptiChannel,
    OptiReflex,
    OptiLatencyFlex,

    // System & Background tab
    GameMode,
    AmdAntiLag,
    MesaGlthread,
    BgMute,
    BgFpsCap,
    BgPausePlaytime,
}

impl PerfRow {
    pub fn is_stepper(&self) -> bool {
        matches!(
            self,
            Self::HudPreset
                | Self::HudPosition
                | Self::HudOrientation
                | Self::FpsLimit
                | Self::Vsync
                | Self::FontScale
                | Self::BgAlpha
                | Self::FgMethod
                | Self::LsfgMultiplier
                | Self::LsfgFlowScale
                | Self::MakoTargetFps
                | Self::MakoScalingMethod
                | Self::MakoScalingSharpness
                | Self::AfmfMode
                | Self::AfmfSearch
                | Self::AfmfMinFps
                | Self::VkCas
                | Self::VkFxaa
                | Self::VkSmaa
                | Self::VkDls
                | Self::GamescopeUpscale
                | Self::GamescopeResolution
                | Self::GamescopeWindow
                | Self::OptiDx12Upscaler
                | Self::OptiDx11Upscaler
                | Self::OptiFsr4Mode
                | Self::OptiChannel
                | Self::OptiReflex
                | Self::OptiLatencyFlex
                | Self::BgFpsCap
        )
    }

    pub fn is_action(&self) -> bool {
        matches!(
            self,
            Self::SteamApply | Self::FgInstall(_) | Self::ShaderPack(_)
        )
    }
}

/// Live state for `Overlay::PerfStudio`.
pub(crate) struct PerfStudioState {
    pub tab: PerfTab,
    pub ix: usize,
    pub scope: PerfScope,
    /// Running or focused game that `Y` can switch scope to.
    pub candidate_game: Option<(GameId, String)>,
    /// Loaded effective per-game settings when editing a game scope.
    pub game_settings: Option<GameSettings>,
    /// Whether OptiScaler is installed in the scoped game (`None` in Global scope or unknown).
    pub optiscaler_installed: Option<bool>,
    /// Cached Steam `localconfig.vdf` probe for the scoped Steam game.
    pub steam_probe: Option<steam_sync::SteamProbeCache>,
    /// Effective Steam Launch Options sync status for the active scope.
    pub steam_sync: steam_sync::SteamSyncStatus,
    /// Inline 10-foot confirmation when closing Steam (`Some(0)` = Confirm, `Some(1)` = Cancel).
    pub steam_confirm: Option<usize>,
    /// Inline 10-foot Scope / Game picker opened with `Y` or by clicking the scope pill.
    pub scope_picker: Option<scope_picker::ScopePickerState>,
    /// Scroll handle keeping the controller-focused row inside the viewport.
    pub scroll: ScrollHandle,
    pub vkbasalt_status: VkBasaltStatus,
    pub frame_gen_status: FrameGenToolStatus,
    /// Whether Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer manifest exists on this Linux host.
    pub mesa_anti_lag_available: bool,
    /// Whether Feral GameMode's `gamemoderun` binary exists on `$PATH` on this Linux host.
    pub gamemode_available: bool,
    pub busy_label: Option<SharedString>,
    pub status_msg: Option<(SharedString, bool)>,
    pub _load_task: Option<Task<()>>,
    pub _steam_probe_task: Option<Task<()>>,
    pub _opti_probe_task: Option<Task<()>>,
    pub _install_task: Option<Task<()>>,
}

impl PerfStudioState {
    pub fn new(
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
            steam_probe: None,
            steam_sync: steam_sync::SteamSyncStatus::NotSteam,
            steam_confirm: None,
            scope_picker: None,
            scroll: ScrollHandle::new(),
            vkbasalt_status: VkBasaltStatus::default(),
            frame_gen_status: FrameGenToolStatus::default(),
            mesa_anti_lag_available: has_mesa_anti_lag_layer(),
            gamemode_available: irori_services::steam_launch_compose::cached_has_gamemode_bin(),
            busy_label: None,
            status_msg: None,
            _load_task: None,
            _steam_probe_task: None,
            _opti_probe_task: None,
            _install_task: None,
        }
    }
}

pub(crate) const STUDIO_FPS_CAPS: [Option<u32>; 11] = [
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
    Some(240),
];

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
pub(crate) const OPTI_DX12_UPSCALERS: [&str; 6] =
    ["auto", "xess", "fsr31", "fsr22", "fsr21", "dlss"];
pub(crate) const OPTI_DX11_UPSCALERS: [&str; 5] = ["auto", "xess", "fsr31", "fsr22", "dlss"];

/// Active OptiScaler FSR 4 path (`Off`, `RDNA 4 FP8`, `RDNA 2/3 INT8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptiFsr4Mode {
    Off,
    Rdna4,
    Rdna23,
}

impl OptiFsr4Mode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Rdna4, Self::Rdna23];

    pub fn step(self, delta: isize) -> Self {
        step_slice(&Self::ALL, self, delta)
    }
}

pub(crate) fn active_opti_fsr4(rdna4: bool, rdna23_env: bool, opti_i8: bool) -> OptiFsr4Mode {
    if rdna23_env || opti_i8 {
        OptiFsr4Mode::Rdna23
    } else if rdna4 {
        OptiFsr4Mode::Rdna4
    } else {
        OptiFsr4Mode::Off
    }
}

pub(crate) fn apply_opti_fsr4(mode: OptiFsr4Mode) -> (bool, bool, bool) {
    match mode {
        OptiFsr4Mode::Off => (false, false, false),
        OptiFsr4Mode::Rdna4 => (true, false, false),
        OptiFsr4Mode::Rdna23 => (false, true, true),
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

/// Cached filesystem check for Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer
/// manifest on Linux (zero subprocesses, evaluated once per process).
pub(crate) fn has_mesa_anti_lag_layer() -> bool {
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
    #[cfg(target_os = "linux")]
    {
        use std::path::PathBuf;
        use std::sync::OnceLock;
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(|| {
            let mut dirs = vec![
                PathBuf::from("/usr/share/vulkan/implicit_layer.d"),
                PathBuf::from("/usr/share/vulkan/explicit_layer.d"),
                PathBuf::from("/etc/vulkan/implicit_layer.d"),
                PathBuf::from("/etc/vulkan/explicit_layer.d"),
                PathBuf::from("/usr/local/share/vulkan/implicit_layer.d"),
                PathBuf::from("/usr/local/share/vulkan/explicit_layer.d"),
                PathBuf::from("/run/host/usr/share/vulkan/implicit_layer.d"),
            ];
            if let Some(home) = std::env::var_os("HOME") {
                let h = PathBuf::from(home);
                dirs.push(h.join(".local/share/vulkan/implicit_layer.d"));
                dirs.push(h.join(".local/share/vulkan/explicit_layer.d"));
            }
            for dir in dirs {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let lower = name.to_string_lossy().to_ascii_lowercase();
                    if lower.contains("anti_lag") && lower.ends_with(".json") {
                        return true;
                    }
                }
            }
            false
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perf_tab_wraps_in_both_directions() {
        assert_eq!(PerfTab::Hud.step_in(&PerfTab::ALL, 1), PerfTab::FrameGen);
        assert_eq!(PerfTab::Hud.step_in(&PerfTab::ALL, -1), PerfTab::System);
        assert_eq!(PerfTab::System.step_in(&PerfTab::ALL, 1), PerfTab::Hud);
        assert_eq!(PerfTab::visible(true), &[PerfTab::Hud, PerfTab::System]);
        assert_eq!(
            PerfTab::Hud.step_in(PerfTab::visible(true), 1),
            PerfTab::System
        );
        assert_eq!(
            PerfTab::System.step_in(PerfTab::visible(true), 1),
            PerfTab::Hud
        );
    }

    #[test]
    fn stepping_helpers_clamp_and_wrap() {
        assert_eq!(step_studio_fps_limit(None, 1), Some(30));
        assert_eq!(step_studio_fps_limit(Some(240), 1), None);
        assert_eq!(step_studio_fps_limit(None, -1), Some(240));

        assert!((step_font_scale(1.0, 1) - 1.15).abs() < 0.001);
        assert!((step_font_scale(1.50, 1) - 1.50).abs() < 0.001);
        assert!((step_font_scale(0.75, -1) - 0.75).abs() < 0.001);

        assert!((step_bg_alpha(0.5, 1) - 0.6).abs() < 0.001);
        assert!((step_bg_alpha(0.0, -1) - 0.0).abs() < 0.001);
        assert!((step_bg_alpha(1.0, 1) - 1.0).abs() < 0.001);

        assert_eq!(step_flow_scale(100, -1), 95);
        assert_eq!(step_flow_scale(25, -1), 25);
        assert_eq!(step_flow_scale(100, 1), 100);
        assert_eq!(step_percent_clamped(0, 5, -1), 0);
        assert_eq!(step_percent_clamped(95, 10, 1), 100);
        assert_eq!(step_opti_latency_flex(false, 0, 1), (true, 0));
        assert_eq!(step_opti_latency_flex(true, 0, 1), (true, 1));
        assert_eq!(step_opti_latency_flex(true, 1, 1), (false, 0));
        assert_eq!(step_str_slice(&OPTI_DX12_UPSCALERS, "auto", 1), "xess");
        assert_eq!(step_str_slice(&OPTI_DX12_UPSCALERS, "dlss", 1), "auto");
        assert_eq!(step_str_slice(&OPTI_DX11_UPSCALERS, "fsr22", 1), "dlss");
        assert_eq!(active_opti_fsr4(false, false, false), OptiFsr4Mode::Off);
        assert_eq!(active_opti_fsr4(true, false, false), OptiFsr4Mode::Rdna4);
        assert_eq!(active_opti_fsr4(false, false, true), OptiFsr4Mode::Rdna23);
        assert_eq!(apply_opti_fsr4(OptiFsr4Mode::Rdna23), (false, true, true));
        assert_eq!(OptiFsr4Mode::Rdna23.step(1), OptiFsr4Mode::Off);
        assert_eq!(step_gamescope_resolution("", "", 1), ("1280", "720"));
        assert_eq!(step_gamescope_resolution("1280", "720", 1), ("1600", "900"));
        assert_eq!(step_gamescope_resolution("2560", "1440", 1), ("", ""));
        assert_eq!(step_gamescope_resolution("", "", -1), ("2560", "1440"));
    }

    #[test]
    fn frame_gen_method_switching_and_row_filtering() {
        let mut lsfg = LsfgSettings::default();
        let mut afmf = AfmfSettings::default();
        let missing = FrameGenToolStatus::default();
        let installed = FrameGenToolStatus {
            lsfg_vk_installed: true,
            afmf_installed: true,
            ..Default::default()
        };

        assert_eq!(active_frame_gen_method(&lsfg, &afmf), FrameGenMethod::Off);
        assert_eq!(
            frame_gen_rows(&lsfg, &afmf, &missing),
            vec![PerfRow::FgMethod]
        );

        apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::LsfgVk);
        assert_eq!(
            active_frame_gen_method(&lsfg, &afmf),
            FrameGenMethod::LsfgVk
        );
        assert!(
            frame_gen_rows(&lsfg, &afmf, &missing)
                .contains(&PerfRow::FgInstall(FrameGenInstallKind::LsfgVk))
        );
        assert!(
            !frame_gen_rows(&lsfg, &afmf, &installed)
                .contains(&PerfRow::FgInstall(FrameGenInstallKind::LsfgVk))
        );

        apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::Mako);
        lsfg.adaptive_mode = true;
        lsfg.scaling_method = "fsr".into();
        let mako_rows = frame_gen_rows(&lsfg, &afmf, &installed);
        assert!(mako_rows.contains(&PerfRow::MakoTargetFps));
        assert!(!mako_rows.contains(&PerfRow::LsfgMultiplier));
        assert!(mako_rows.contains(&PerfRow::MakoScalingSharpness));

        apply_frame_gen_method(&mut lsfg, &mut afmf, FrameGenMethod::Afmf);
        assert!(!lsfg.enabled && afmf.enabled);
        assert!(
            frame_gen_rows(&lsfg, &afmf, &missing)
                .contains(&PerfRow::FgInstall(FrameGenInstallKind::Afmf))
        );
    }
}
