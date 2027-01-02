//! Shared option identifiers, row metadata and performance grouping for
//! per-game settings. Input dispatch and mutations stay in the host view.

use crate::types::{OptionsTab, PerfConflict, PerfRow};
use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;

pub mod descriptors;
pub mod layout;
pub mod panels;
pub mod rows;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionItem {
    // Manage
    PlayWithLogs,
    PrepareGame,
    UpdateGame,
    ShowLiveLog,
    LogErrorsOnly,
    LogFilter,
    SyncRomm,
    Mods,
    VerifyRepair,
    MoveInstall,
    ImportExisting,
    RefreshDetails,
    ThemeMusic,
    ThemeMainTrack,
    ExportSettings,
    ImportSettings,
    CopySettingsFrom,
    Diagnostics,
    HideFromLibrary,
    Uninstall,
    // Compatibility
    CompatTool,
    Nvapi,
    WineD3d,
    Sync,
    WaylandDriver,
    Wow64,
    BackupPrefix,
    RestorePrefix,
    // Saves
    AutoSyncCloud,
    InstallLudusavi,
    CheckLudusaviAgain,
    BackupNow,
    RestoreBackup,
    AutoBackupAfterSession,
    BackupWhilePlaying,
    // Controller
    ControllerProfile,
    ControllerCreatePreset,
    ControllerStudio,
    VirtualXboxPad,
    ScControllerProfile,
    // Cheats & Patches (emulation)
    CheatFilter,
    CheatUpdateOfficial,
    CheatToggle(String),
    // HD Texture Packs (emulation)
    TextureCancel,
    TextureRefresh,
    TextureInstallLocal,
    TextureRemove,
    TextureInstallRemote(String),
    // Performance (reuses perf_studio rows for PerfScope::Game)
    Perf(PerfRow),
}

impl OptionItem {
    pub fn controller_options(sc_available: bool, cx: &gpui_kit::App) -> Vec<Self> {
        let mut items = vec![Self::ControllerProfile, Self::ControllerCreatePreset];
        if cx
            .try_global::<irori_ui::hooks::Hooks>()
            .is_some_and(|h| h.controller_studio.is_some())
        {
            items.push(Self::ControllerStudio);
        }
        if cfg!(target_os = "linux") {
            items.push(Self::VirtualXboxPad);
        }
        if sc_available {
            items.push(Self::ScControllerProfile);
        }
        items
    }

    pub fn open_controller_studio(
        id: irori_core::GameId,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        if let Some(open) = cx
            .try_global::<irori_ui::hooks::Hooks>()
            .and_then(|h| h.controller_studio.clone())
        {
            open(id, window, cx);
        }
    }
}

pub enum ControlDisplay {
    Action {
        danger: bool,
        busy: bool,
        badge: Option<(SharedString, bool)>,
    },
    Switch(bool),
    Picker {
        label: SharedString,
        fill: Option<f32>,
    },
    DisabledSwitch {
        on: bool,
        reason: SharedString,
    },
    ModalLink(SharedString),
}

pub struct RowView {
    pub icon: IconName,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub control: ControlDisplay,
    pub section: Option<SharedString>,
}

impl RowView {
    pub fn new(
        icon: IconName,
        title: SharedString,
        subtitle: Option<SharedString>,
        control: ControlDisplay,
    ) -> Self {
        Self {
            icon,
            title,
            subtitle,
            control,
            section: None,
        }
    }
}

pub fn options_perf_section(
    tab: OptionsTab,
    row: &PerfRow,
    prev: Option<&PerfRow>,
) -> Option<SharedString> {
    match tab {
        OptionsTab::Performance => match row {
            PerfRow::FpsLimit if prev.is_none() => {
                Some(t("bigpicture.options.section.frame_pacing"))
            }
            PerfRow::GameMode | PerfRow::AmdAntiLag | PerfRow::MesaGlthread
                if matches!(
                    prev,
                    None | Some(PerfRow::FpsLimit | PerfRow::FpsLimitMethod | PerfRow::Vsync)
                ) =>
            {
                Some(t("bigpicture.perf.tab.system"))
            }
            PerfRow::RtssStatus | PerfRow::HudEnabled
                if !matches!(prev, Some(PerfRow::RtssStatus)) =>
            {
                Some(t("bigpicture.options.section.overlay"))
            }
            _ => None,
        },
        OptionsTab::DisplayScaling => match row {
            PerfRow::GamescopeEnabled => Some(SharedString::new_static("Gamescope")),
            PerfRow::OptiInstall => Some(SharedString::new_static("OptiScaler")),
            PerfRow::OptiFsr4Mode | PerfRow::XessUpgrade
                if !matches!(prev, Some(PerfRow::OptiFsr4Mode)) =>
            {
                Some(t("bigpicture.options.section.proton_upscalers"))
            }
            _ => None,
        },
        OptionsTab::FrameGen => match row {
            PerfRow::FgMethod => Some(t("bigpicture.perf.tab.framegen")),
            PerfRow::OptiFgInput => Some(t("bigpicture.options.section.optifg")),
            _ => None,
        },
        OptionsTab::PostFx => match row {
            PerfRow::VkBasaltEnabled => Some(SharedString::new_static("vkBasalt")),
            PerfRow::ShaderPack(_) if !matches!(prev, Some(PerfRow::ShaderPack(_))) => {
                Some(t("bigpicture.perf.section.packs"))
            }
            PerfRow::FxShader(_) if !matches!(prev, Some(PerfRow::FxShader(_))) => {
                Some(t("bigpicture.perf.section.shaders"))
            }
            _ => None,
        },
        OptionsTab::Manage
        | OptionsTab::Compatibility
        | OptionsTab::Saves
        | OptionsTab::Controller
        | OptionsTab::Cheats
        | OptionsTab::Textures => None,
    }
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
        PerfRow::FpsLimit => IconName::Gauge,
        PerfRow::FpsLimitMethod | PerfRow::BgFpsCap => IconName::Timer,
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
        PerfRow::RtssStatus => IconName::Activity,
        PerfRow::FgInstall(_) | PerfRow::ShaderPack(_) | PerfRow::OptiInstall => IconName::Download,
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
