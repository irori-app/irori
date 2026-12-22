//! Centered translucent 10-foot modal picker (`Overlay::Picker`) used for
//! Play Status, Compatibility tool, Sync method, FPS limit, VSync, Save
//! backup interval, and Ludusavi backup selection + confirmation.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::SliderState;
use gpui_kit::{Entity, Hsla, ScrollHandle, SharedString, Subscription};
use irori_core::controller_prefs::{
    ControllerPrefs, DEFAULT_GAME_PROFILE_ID, GAME_PROFILE_OFF, GameRemapPreset,
};
use irori_core::{GameId, GameSettings, InstallPlatform};
use irori_services::PlayStatus;
use irori_services_media_tuning::vkbasalt_packs::ShaderPackId;
use irori_ui::i18n::{t, t_args};

use super::Overlay;
use super::editor::EditorRow;
use super::perf_studio::PerfRow;
use super::perf_studio::actions::PerfSnapshot;
use super::row_helpers::label_only;

mod extra_choices;
mod input;
mod modals;
mod options;
mod perf_choice;
mod render;

pub(crate) use perf_choice::PerfChoiceRow;

pub(crate) fn controller_profile_display_name(
    prefs: &ControllerPrefs,
    profile_id: &str,
) -> SharedString {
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

pub(crate) fn preset_label(preset: GameRemapPreset) -> SharedString {
    t(match preset {
        GameRemapPreset::Standard => "bigpicture.options.preset_standard",
        GameRemapPreset::NintendoSwap => "bigpicture.options.preset_nintendo",
        GameRemapPreset::Souls => "bigpicture.options.preset_souls",
        GameRemapPreset::BumperJumper => "bigpicture.options.preset_bumper_jumper",
    })
}

pub(crate) fn preset_desc(preset: GameRemapPreset) -> SharedString {
    t(match preset {
        GameRemapPreset::Standard => "bigpicture.options.preset_standard_desc",
        GameRemapPreset::NintendoSwap => "bigpicture.options.preset_nintendo_desc",
        GameRemapPreset::Souls => "bigpicture.options.preset_souls_desc",
        GameRemapPreset::BumperJumper => "bigpicture.options.preset_bumper_jumper_desc",
    })
}

/// Save auto-backup interval slots in minutes (`0` = Never).
pub(crate) const SAVE_INTERVALS: [u32; 5] = [0, 15, 30, 60, 120];

/// Wine synchronization mode collapsed into a single console-friendly choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncMethod {
    Ntsync,
    Fsync,
    Esync,
    Off,
}

impl SyncMethod {
    pub(crate) const ALL: [Self; 4] = [Self::Ntsync, Self::Fsync, Self::Esync, Self::Off];

    pub(crate) fn from_settings(gs: &GameSettings) -> Self {
        match (gs.ntsync, gs.enable_fsync, gs.enable_esync) {
            (true, _, _) => Self::Ntsync,
            (_, true, _) => Self::Fsync,
            (_, _, true) => Self::Esync,
            _ => Self::Off,
        }
    }

    pub(crate) fn apply(self, gs: &mut GameSettings) {
        (gs.ntsync, gs.enable_fsync, gs.enable_esync) = match self {
            Self::Ntsync => (true, true, true),
            Self::Fsync => (false, true, true),
            Self::Esync => (false, false, true),
            Self::Off => (false, false, false),
        };
    }

    pub(crate) fn label(self) -> SharedString {
        match self {
            Self::Ntsync => SharedString::new_static("NTSync"),
            Self::Fsync => SharedString::new_static("Fsync"),
            Self::Esync => SharedString::new_static("Esync"),
            Self::Off => t("bigpicture.toggle.off"),
        }
    }

    pub(crate) fn description(self) -> SharedString {
        t(match self {
            Self::Ntsync => "bigpicture.options.sync_ntsync_desc",
            Self::Fsync => "bigpicture.options.sync_fsync_desc",
            Self::Esync => "bigpicture.options.sync_esync_desc",
            Self::Off => "bigpicture.options.sync_off_desc",
        })
    }
}

pub(crate) fn save_interval_label(minutes: u32) -> SharedString {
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
pub(crate) fn format_backup_when(rfc3339: &str) -> SharedString {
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
pub(crate) enum PerfSliderRow {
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
    pub(crate) fn from_perf_row(row: &PerfRow) -> Option<Self> {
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

    pub(crate) fn bounds(self) -> (u32, u32) {
        match self {
            Self::FontScale => (75, 150),
            Self::LsfgFlowScale => (25, 100),
            _ => (0, 100),
        }
    }

    pub(crate) fn presets(self) -> &'static [u32] {
        match self {
            Self::FontScale => &[75, 90, 100, 115, 130, 150],
            Self::LsfgFlowScale => &[25, 50, 75, 100],
            _ => &[0, 25, 50, 75, 100],
        }
    }

    pub(crate) fn current_value(self, snap: &PerfSnapshot) -> u32 {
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

    pub(crate) fn title(self) -> SharedString {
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
pub(crate) enum QuickChoiceRow {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallChoiceRow {
    Platform,
    Language,
    Branch,
}

/// Discrete multi-choice controls in Performance tabs that open the centered
/// selection modal when clicked or confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickerKind {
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
        kind: irori_services_media_tuning::ExistingDllKind,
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

pub(crate) struct SliderModalState {
    pub(crate) row: PerfSliderRow,
    pub(crate) initial: u32,
    pub(crate) value: u32,
    pub(crate) state: Entity<SliderState>,
    pub(crate) _sub: Subscription,
}

pub(crate) struct PickerState {
    pub(crate) kind: PickerKind,
    pub(crate) ix: usize,
    pub(crate) scroll: ScrollHandle,
    pub(crate) slider: Option<SliderModalState>,
    /// Parent overlay to restore when this picker closes (e.g. `PerfStudio`,
    /// `HudCustomizer`, `Overlay::Menu`, `InstallSheet`, `ManageGame`).
    pub(crate) return_overlay: Option<Overlay>,
}

#[derive(Default)]
pub(super) struct PickerOption {
    pub(super) label: SharedString,
    subtitle: Option<SharedString>,
    badge: Option<SharedString>,
    dot: Option<Hsla>,
    selected: bool,
    locked: bool,
}

pub(super) fn play_status_desc(status: Option<PlayStatus>) -> SharedString {
    t(match status {
        None => "bigpicture.picker.status_none_desc",
        Some(PlayStatus::Playing) => "bigpicture.picker.status_playing_desc",
        Some(PlayStatus::Beaten) => "bigpicture.picker.status_beaten_desc",
        Some(PlayStatus::PlanToPlay) => "bigpicture.picker.status_plan_desc",
        Some(PlayStatus::OnHold) => "bigpicture.picker.status_on_hold_desc",
        Some(PlayStatus::Abandoned) => "bigpicture.picker.status_abandoned_desc",
        Some(PlayStatus::NotPlayed) => "bigpicture.picker.status_not_played_desc",
    })
}
