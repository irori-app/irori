//! Modal picker types, Wine sync choices, controller profile labels, and
//! slider/choice enumerations shared across Big Picture core and satellites.

use gpui_kit::SharedString;
use irori_core::{GameId, InstallPlatform};
use irori_reshade::{ExistingDllKind, ShaderPackId};
use irori_settings_schema::{
    GameSettings,
    controller_prefs::{
        ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, GameRemapPreset,
    },
};
use irori_ui::i18n::{t, t_args};

use super::{EditorRow, PerfRow, PerfSnapshot, label_only};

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
    DlssSwap,
    DlssAntiCheatConfirm {
        game_title: String,
        anticheat: String,
        action: DlssPickerAction,
    },
    EndSession {
        id: GameId,
        started: std::time::Instant,
        restart: bool,
    },
    GeneratorSwitch(Box<GeneratorSwitch>),
    SteamManaged,
    SteamReopen,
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

/// Only settings affected by choosing one frame generator over another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorSettings {
    pub lsfg: irori_settings_schema::LsfgSettings,
    pub afmf: irori_settings_schema::AfmfSettings,
    pub output: String,
    pub mlfg: bool,
}

impl GeneratorSettings {
    pub fn read(game: &GameSettings) -> Self {
        Self {
            lsfg: game.lsfg.clone(),
            afmf: game.afmf.clone(),
            output: game.optiscaler.fg_output.clone(),
            mlfg: game.optiscaler.force_mlfg_rdna3,
        }
    }
    pub fn write(self, game: &mut GameSettings) {
        game.lsfg = self.lsfg;
        game.afmf = self.afmf;
        game.optiscaler.fg_output = self.output;
        game.optiscaler.force_mlfg_rdna3 = self.mlfg;
    }
    pub fn label(&self) -> SharedString {
        let method = super::active_frame_gen_method(&self.lsfg, &self.afmf);
        let output = self.output.trim();
        let opti = self.mlfg
            || !(output.is_empty()
                || output.eq_ignore_ascii_case("auto")
                || output.eq_ignore_ascii_case("nofg"));
        match (method, opti) {
            (super::FrameGenMethod::Off, true) => "OptiFG".into(),
            (_, true) => format!("{} + OptiFG", super::frame_gen_method_label(method)).into(),
            (_, false) => super::frame_gen_method_label(method),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DlssPickerAction {
    ToggleEnabled(bool),
    ApplySlot {
        rel_path: std::path::PathBuf,
        library_id: Option<String>,
    },
    RestoreOriginal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorSwitch {
    pub game: GameId,
    pub before: GeneratorSettings,
    pub after: GeneratorSettings,
    pub applied: bool,
}
