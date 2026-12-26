//! Modal picker types, Wine sync choices, controller profile labels, and
//! slider/choice enumerations shared across Big Picture core and satellites.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, GameRemapPreset,
};
use irori_core::{GameId, GameSettings, InstallPlatform};
use irori_reshade::{ExistingDllKind, ShaderPackId};
use irori_ui::i18n::{t, t_args};

use super::{EditorRow, PerfConflict, PerfRow, PerfSnapshot, label_only};

pub fn controller_profile_display_name(prefs: &ControllerPrefs, profile_id: &str) -> SharedString {
    if profile_id.is_empty() || profile_id == DEFAULT_GAME_PROFILE_ID {
        t("bigpicture.quick.remap_default")
    } else if profile_id == GAME_PROFILE_OFF {
        t("bigpicture.toggle.off")
    } else {
        prefs
            .game_profile(profile_id)
            .map(|p| SharedString::from(p.name.clone()))
            .unwrap_or_else(|| SharedString::from(profile_id.to_owned()))
    }
}

pub fn preset_label(preset: GameRemapPreset) -> SharedString {
    t(match preset {
        GameRemapPreset::Standard => "bigpicture.options.preset_standard",
        GameRemapPreset::NintendoSwap => "bigpicture.options.preset_nintendo",
        GameRemapPreset::Souls => "bigpicture.options.preset_souls",
        GameRemapPreset::BumperJumper => "bigpicture.options.preset_bumper_jumper",
    })
}

pub fn preset_desc(preset: GameRemapPreset) -> SharedString {
    t(match preset {
        GameRemapPreset::Standard => "bigpicture.options.preset_standard_desc",
        GameRemapPreset::NintendoSwap => "bigpicture.options.preset_nintendo_desc",
        GameRemapPreset::Souls => "bigpicture.options.preset_souls_desc",
        GameRemapPreset::BumperJumper => "bigpicture.options.preset_bumper_jumper_desc",
    })
}

/// Save auto-backup interval slots in minutes (`0` = Never).
pub const SAVE_INTERVALS: [u32; 5] = [0, 15, 30, 60, 120];

/// Wine synchronization mode collapsed into a single console-friendly choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMethod {
    Ntsync,
    Fsync,
    Esync,
    Off,
}

impl SyncMethod {
    pub const ALL: [Self; 4] = [Self::Ntsync, Self::Fsync, Self::Esync, Self::Off];

    pub fn from_settings(gs: &GameSettings) -> Self {
        match (gs.ntsync, gs.enable_fsync, gs.enable_esync) {
            (true, _, _) => Self::Ntsync,
            (_, true, _) => Self::Fsync,
            (_, _, true) => Self::Esync,
            _ => Self::Off,
        }
    }

    pub fn apply(self, gs: &mut GameSettings) {
        (gs.ntsync, gs.enable_fsync, gs.enable_esync) = match self {
            Self::Ntsync => (true, true, true),
            Self::Fsync => (false, true, true),
            Self::Esync => (false, false, true),
            Self::Off => (false, false, false),
        };
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::Ntsync => SharedString::new_static("NTSync"),
            Self::Fsync => SharedString::new_static("Fsync"),
            Self::Esync => SharedString::new_static("Esync"),
            Self::Off => t("bigpicture.toggle.off"),
        }
    }

    pub fn description(self) -> SharedString {
        t(match self {
            Self::Ntsync => "bigpicture.options.sync_ntsync_desc",
            Self::Fsync => "bigpicture.options.sync_fsync_desc",
            Self::Esync => "bigpicture.options.sync_esync_desc",
            Self::Off => "bigpicture.options.sync_off_desc",
        })
    }
}

pub fn save_interval_label(minutes: u32) -> SharedString {
    match minutes {
        0 => t("bigpicture.options.save_interval_never"),
        15 => t("bigpicture.options.save_interval_15m"),
        30 => t("bigpicture.options.save_interval_30m"),
        60 => t("bigpicture.options.save_interval_1h"),
        120 => t("bigpicture.options.save_interval_2h"),
        other => t_args(
            "bigpicture.options.save_interval_mins",
            &[("minutes", &other.to_string())],
        ),
    }
}

/// Format a Ludusavi RFC 3339 backup timestamp as local date & time (`YYYY-MM-DD HH:MM`).
pub fn format_backup_when(rfc3339: &str) -> SharedString {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d · %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| rfc3339.to_string())
        .into()
}

/// Continuous percentage controls in Performance tabs that open the centered
/// interactive Slider modal (`0-100%`, `75-150%`, or `25-100%`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfSliderRow {
    VkCas,
    VkFxaa,
    VkSmaa,
    VkDls,
    FontScale,
    BgAlpha,
    LsfgFlowScale,
    MakoScalingSharpness,
    MediaVolume,
}

impl PerfSliderRow {
    pub fn from_perf_row(row: &PerfRow) -> Option<Self> {
        Some(match row {
            PerfRow::VkCas => Self::VkCas,
            PerfRow::VkFxaa => Self::VkFxaa,
            PerfRow::VkSmaa => Self::VkSmaa,
            PerfRow::VkDls => Self::VkDls,
            PerfRow::FontScale => Self::FontScale,
            PerfRow::BgAlpha => Self::BgAlpha,
            PerfRow::LsfgFlowScale => Self::LsfgFlowScale,
            PerfRow::MakoScalingSharpness => Self::MakoScalingSharpness,
            _ => return None,
        })
    }

    pub fn bounds(self) -> (u32, u32) {
        match self {
            Self::FontScale => (75, 150),
            Self::LsfgFlowScale => (25, 100),
            _ => (0, 100),
        }
    }

    pub fn presets(self) -> &'static [u32] {
        match self {
            Self::FontScale => &[75, 90, 100, 115, 130, 150],
            Self::LsfgFlowScale => &[25, 50, 75, 100],
            _ => &[0, 25, 50, 75, 100],
        }
    }

    pub fn current_value(self, snap: &PerfSnapshot) -> u32 {
        let (min, max) = self.bounds();
        let raw = match self {
            Self::VkCas => u32::from(snap.vkbasalt.cas),
            Self::VkFxaa => u32::from(snap.vkbasalt.fxaa),
            Self::VkSmaa => u32::from(snap.vkbasalt.smaa),
            Self::VkDls => u32::from(snap.vkbasalt.dls),
            Self::FontScale => (snap.hud_profile.font_scale * 100.0).round().max(0.0) as u32,
            Self::BgAlpha => (snap.hud_profile.background_alpha * 100.0).round().max(0.0) as u32,
            Self::LsfgFlowScale => match snap.lsfg.flow_scale {
                0 => 100,
                v => u32::from(v),
            },
            Self::MakoScalingSharpness => u32::from(snap.lsfg.scaling_sharpness),
            Self::MediaVolume => 100,
        };
        raw.clamp(min, max)
    }

    pub fn title(self) -> SharedString {
        let key = match self {
            Self::VkCas => "bigpicture.perf.vk_cas",
            Self::VkFxaa => "bigpicture.perf.vk_fxaa",
            Self::VkSmaa => "bigpicture.perf.vk_smaa",
            Self::VkDls => "bigpicture.perf.vk_dls",
            Self::FontScale => "bigpicture.perf.font_size",
            Self::BgAlpha => "bigpicture.perf.opacity",
            Self::LsfgFlowScale => "bigpicture.perf.flow_scale",
            Self::MakoScalingSharpness => "bigpicture.perf.sharpness",
            Self::MediaVolume => return label_only("bigpicture.media.volume", "value"),
        };
        t(key)
    }
}

/// Discrete multi-choice controls in Quick Access sidebar that open `Overlay::Picker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickChoiceRow {
    AudioOutput,
    InterfaceSize,
    NavSounds,
    StartupIntro,
    LaunchSplash,
    GlyphStyle,
    ConfirmButton,
    GameRemapProfile,
    Layout,
}

/// Discrete multi-choice controls in `Overlay::InstallSheet` that open `Overlay::Picker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstallChoiceRow {
    Platform,
    Language,
    Branch,
}

/// Discrete multi-choice controls in Performance tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfChoiceRow {
    FpsLimit,
    Vsync,
    FpsLimitMethod,
    HudPreset,
    HudPosition,
    HudOrientation,
    FgMethod,
    LsfgModel,
    LsfgMultiplier,
    LsfgHdr,
    MakoTargetFps,
    MakoScalingMethod,
    AfmfMode,
    AfmfSearch,
    AfmfMinFps,
    GamescopeUpscale,
    GamescopeResolution,
    GamescopeWindow,
    OptiProxyDll,
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiFsr4Mode,
    OptiChannel,
    OptiReflex,
    OptiLowLatency,
    OptiLatencyFlex,
    OptiSpoofDxgi,
    OptiSpoofStreamline,
    OptiFgInput,
    OptiFgOutput,
    BgFpsCap,
}

/// Centered selection modal kind (`Overlay::Picker`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerKind {
    PlayStatus {
        id: GameId,
    },
    CompatTool {
        id: GameId,
    },
    SyncMethod {
        id: GameId,
    },
    FpsLimit {
        id: GameId,
    },
    Vsync {
        id: GameId,
    },
    SaveInterval {
        id: GameId,
    },
    GameControllerProfile {
        id: GameId,
    },
    ControllerPreset {
        id: GameId,
    },
    VirtualXboxPad {
        id: GameId,
    },
    ScControllerProfile {
        id: GameId,
    },
    RestoreList {
        id: GameId,
    },
    RestoreConfirm {
        id: GameId,
        backup_ix: usize,
    },
    ThemeMainTrack {
        id: GameId,
        tracks: Vec<String>,
    },
    PerfChoice {
        row: PerfChoiceRow,
    },
    QuickChoice {
        row: QuickChoiceRow,
    },
    EditorChoice {
        row: EditorRow,
    },
    InstallChoice {
        row: InstallChoiceRow,
    },
    Slider {
        row: PerfSliderRow,
    },
    ShaderPackAction {
        pack: ShaderPackId,
    },
    OptiscalerAction,
    OptiscalerOverwrite {
        file: String,
        kind: ExistingDllKind,
    },
    SteamApplyConfirm {
        exit_after: bool,
    },
    SwitchRunningGame {
        running: GameId,
        next: GameId,
        platform: Option<InstallPlatform>,
        vanilla: bool,
        with_log: bool,
    },
}

pub fn conflict_message(conflict: PerfConflict) -> SharedString {
    t(match conflict {
        PerfConflict::GamescopeAndFrameGen => "bigpicture.perf.conflict.gamescope_fg",
        PerfConflict::FrameGenUncapped => "bigpicture.perf.conflict.fg_uncapped",
        PerfConflict::LsfgMissingDll => "bigpicture.perf.conflict.lsfg_dll",
        PerfConflict::MakoNotInstalled => "bigpicture.perf.conflict.mako_missing",
    })
}

pub fn perf_row_icon(row: &PerfRow) -> IconName {
    match row {
        PerfRow::SteamApply => IconName::RefreshCw,
        PerfRow::HudEnabled | PerfRow::MetricFps | PerfRow::MetricFps1Low => IconName::Gauge,
        PerfRow::MetricFrametimeGraph => IconName::ChartColumn,
        PerfRow::FpsLimit
        | PerfRow::FpsLimitMethod
        | PerfRow::RtssFramePacing
        | PerfRow::RtssMaxPrecision
        | PerfRow::BgFpsCap => IconName::Timer,
        PerfRow::Vsync => IconName::RefreshCw,
        PerfRow::MetricGpu => IconName::Gpu,
        PerfRow::MetricCpu => IconName::Cpu,
        PerfRow::MetricRam => IconName::MemoryStick,
        PerfRow::MetricBattery => IconName::BatteryFull,
        PerfRow::HudPreset
        | PerfRow::HudPosition
        | PerfRow::HudCustomize
        | PerfRow::HudOrientation
        | PerfRow::FontScale
        | PerfRow::BgAlpha => IconName::SlidersHorizontal,
        PerfRow::FgMethod
        | PerfRow::LsfgModel
        | PerfRow::LsfgMultiplier
        | PerfRow::LsfgFlowScale
        | PerfRow::LsfgHdr
        | PerfRow::LsfgPerfMode
        | PerfRow::MakoAdaptive
        | PerfRow::MakoTargetFps
        | PerfRow::MakoScalingMethod
        | PerfRow::MakoScalingSharpness
        | PerfRow::MakoUltraPerf
        | PerfRow::AfmfMode
        | PerfRow::AfmfSearch
        | PerfRow::AfmfPacing
        | PerfRow::AfmfMinFps
        | PerfRow::AfmfHudDetect
        | PerfRow::OptiFgInput
        | PerfRow::OptiFgOutput
        | PerfRow::OptiMlfgRdna3 => IconName::Layers,
        PerfRow::RtssInstall
        | PerfRow::FgInstall(_)
        | PerfRow::ShaderPack(_)
        | PerfRow::OptiInstall => IconName::Download,
        PerfRow::VkBasaltEnabled
        | PerfRow::VkCas
        | PerfRow::VkFxaa
        | PerfRow::VkSmaa
        | PerfRow::VkDls
        | PerfRow::FxShader(_) => IconName::Palette,
        PerfRow::GamescopeEnabled
        | PerfRow::GamescopeUpscale
        | PerfRow::GamescopeResolution
        | PerfRow::GamescopeHdr
        | PerfRow::GamescopeWindow
        | PerfRow::OptiProxyDll
        | PerfRow::OptiPatcher
        | PerfRow::OptiDx12Upscaler
        | PerfRow::OptiDx11Upscaler
        | PerfRow::OptiFsr4Mode
        | PerfRow::XessUpgrade
        | PerfRow::OptiChannel
        | PerfRow::OptiReflex
        | PerfRow::OptiLowLatency
        | PerfRow::OptiLatencyFlex
        | PerfRow::OptiSpoofDxgi
        | PerfRow::OptiSpoofStreamline => IconName::Maximize2,
        PerfRow::GameMode | PerfRow::AmdAntiLag | PerfRow::MesaGlthread => IconName::Flame,
        PerfRow::BgMute => IconName::VolumeX,
        PerfRow::BgPausePlaytime => IconName::Pause,
    }
}

pub fn perf_row_subtitle(row: &PerfRow) -> Option<SharedString> {
    let key = match row {
        PerfRow::HudEnabled => "bigpicture.options.desc.hud_enabled",
        PerfRow::HudCustomize => "bigpicture.perf.customize_hud_desc",
        PerfRow::MetricFps => "bigpicture.options.desc.fps_counter",
        PerfRow::MetricFrametimeGraph => "bigpicture.options.desc.frametime_graph",
        PerfRow::FpsLimit => "bigpicture.options.fps_limit_desc",
        PerfRow::FpsLimitMethod => "bigpicture.perf.fps_method_desc",
        PerfRow::Vsync => "bigpicture.options.vsync_desc",
        PerfRow::GameMode => "bigpicture.options.desc.gamemode",
        PerfRow::OptiProxyDll => "bigpicture.perf.opti_proxy_dll_desc",
        PerfRow::OptiPatcher => "bigpicture.perf.opti_patcher_desc",
        PerfRow::OptiLowLatency => "bigpicture.perf.opti_low_latency_desc",
        PerfRow::OptiSpoofDxgi => "bigpicture.perf.opti_spoof_dxgi_desc",
        PerfRow::OptiSpoofStreamline => "bigpicture.perf.opti_spoof_streamline_desc",
        PerfRow::OptiFgInput => "bigpicture.perf.opti_fg_input_desc",
        PerfRow::OptiFgOutput => "bigpicture.perf.opti_fg_output_desc",
        PerfRow::OptiMlfgRdna3 => "bigpicture.perf.opti_mlfg_rdna3_desc",
        _ => return None,
    };
    Some(t(key))
}
