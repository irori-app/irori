//! Shared Big Picture enums, row identifiers, picker descriptors, and pure
//! formatting helpers used across `irori-bigpicture` core and its three
//! satellite crates (`irori-bp-overlay`, `irori-bp-tuning`, `irori-bp-store`).

use std::path::PathBuf;

use chrono::Timelike as _;
use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString};
use irori_core::{GameId, InstallPlatform};
use irori_reshade::ShaderPackId;
use irori_services::frame_gen::{FrameGenInstallKind, FrameGenToolStatus};
use irori_settings_schema::{AfmfSettings, HudPosition, HudPreset, HudVsync, LsfgSettings};
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
pub use irori_ui_dialogs::perf::perf_domain::{FrameGenMethod, OptiFsr4Mode, active_opti_fsr4};
pub use irori_ui_dialogs::perf::steam::{SteamProbeCache, SteamSyncStatus};
pub use irori_ui_dialogs::perf::{PerfConflict, PerfScope, PerfSnapshot, detect_conflicts};

use crate::row_helpers::{cycle_slice, label_only};

/// One entry in Big Picture's bottom controller/keyboard hint bar.
pub type Hint = (Vec<GamepadInput>, SharedString);

/// The current time in the interface language's usual clock format.
pub fn clock_text() -> SharedString {
    let now = chrono::Local::now();
    crate::text::clock(now.hour(), now.minute())
}

/// Step a clamped vertical list index on `Up` / `Down`.
pub fn step_index(ix: usize, len: usize, input: GamepadInput) -> Option<usize> {
    let last = len.saturating_sub(1);
    let cur = ix.min(last);
    match input {
        GamepadInput::Up => Some(cur.saturating_sub(1)),
        GamepadInput::Down => Some((cur + 1).min(last)),
        _ => None,
    }
}

/// Display title for `id` from the library model, falling back to `id.app_name`.
pub fn game_title_or_id(id: &GameId, cx: &App) -> String {
    irori_ui::models(cx)
        .library
        .read(cx)
        .snapshot
        .get(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
}

/// Live "Playing" badge text including elapsed session duration once >= 1 minute.
pub fn live_playing_label(id: &GameId, cx: &App) -> SharedString {
    let base = t("bigpicture.badge.playing");
    match irori_ui::backend(cx).playing_for(id) {
        Some(dur) if dur.as_secs() >= 60 => {
            format!("{base} · {}", crate::text::playtime(dur.as_secs() / 60)).into()
        }
        _ => base,
    }
}

/// Big Picture's top-level tabs, switched with the shoulder buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Home,
    Library,
}

impl Tab {
    pub const ALL: [Tab; 2] = [Tab::Home, Tab::Library];

    pub fn label(self) -> SharedString {
        t(match self {
            Tab::Home => "bigpicture.tab.home",
            Tab::Library => "bigpicture.tab.library",
        })
    }
}

/// Game page responsive breakpoint (`Wide` at 64 rem and above, `Narrow` below).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageLayout {
    Wide,
    Narrow,
}

impl PageLayout {
    pub fn of(width_rem: f32) -> Self {
        if width_rem >= 64.0 {
            Self::Wide
        } else {
            Self::Narrow
        }
    }
}

/// Navigation section in `PageView::Options`'s left rail.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OptionsTab {
    #[default]
    Manage,
    Compatibility,
    Saves,
    Controller,
    Cheats,
    Textures,
    Performance,
    DisplayScaling,
    FrameGen,
    PostFx,
}

impl OptionsTab {
    pub const ALL: [Self; 10] = [
        Self::Manage,
        Self::Compatibility,
        Self::Saves,
        Self::Controller,
        Self::Cheats,
        Self::Textures,
        Self::Performance,
        Self::DisplayScaling,
        Self::FrameGen,
        Self::PostFx,
    ];

    pub fn step(self, delta: isize) -> Self {
        cycle_slice(&Self::ALL, self, delta)
    }

    pub fn is_perf(self) -> bool {
        matches!(
            self,
            Self::Performance | Self::DisplayScaling | Self::FrameGen | Self::PostFx
        )
    }

    pub fn perf_tab(self) -> Option<PerfTab> {
        match self {
            Self::Performance => Some(PerfTab::Hud),
            Self::DisplayScaling => Some(PerfTab::Upscaling),
            Self::FrameGen => Some(PerfTab::FrameGen),
            Self::PostFx => Some(PerfTab::PostFx),
            Self::Manage
            | Self::Compatibility
            | Self::Saves
            | Self::Controller
            | Self::Cheats
            | Self::Textures => None,
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Manage => "bigpicture.options.tab.manage",
            Self::Compatibility => "bigpicture.options.tab.compatibility",
            Self::Saves => "bigpicture.options.tab.saves",
            Self::Controller => "bigpicture.options.tab.controller",
            Self::Cheats => "bigpicture.options.tab.cheats",
            Self::Textures => "bigpicture.options.tab.textures",
            Self::Performance => "bigpicture.perf.title",
            Self::DisplayScaling => "bigpicture.options.tab.display_scaling",
            Self::FrameGen => "bigpicture.perf.tab.framegen",
            Self::PostFx => "bigpicture.perf.tab.postfx",
        })
    }

    pub fn category_tag(self) -> SharedString {
        t(match self {
            Self::Manage => "bigpicture.options.tag.manage",
            Self::Compatibility => "bigpicture.options.tag.compatibility",
            Self::Saves => "bigpicture.options.tag.saves",
            Self::Controller => "bigpicture.options.tag.controller",
            Self::Cheats => "bigpicture.options.tag.cheats",
            Self::Textures => "bigpicture.options.tag.textures",
            Self::Performance => "bigpicture.options.tag.performance",
            Self::DisplayScaling => "bigpicture.options.tag.upscaling",
            Self::FrameGen => "bigpicture.options.tag.framegen",
            Self::PostFx => "bigpicture.options.tag.postfx",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Manage => IconName::SlidersHorizontal,
            Self::Compatibility => IconName::Cpu,
            Self::Saves => IconName::Cloud,
            Self::Controller => IconName::Gamepad2,
            Self::Cheats => IconName::Zap,
            Self::Textures => IconName::Images,
            Self::Performance => IconName::Gauge,
            Self::DisplayScaling => IconName::Maximize2,
            Self::FrameGen => IconName::Layers,
            Self::PostFx => IconName::Palette,
        }
    }
}

/// Where Home's focus is for single-strip and tabbed-grid layouts: on the
/// games, on the horizontal shelf/collection bar, or on Dock's bottom circular
/// action bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HomeFocus {
    #[default]
    Games,
    ShelfBar,
    DockBar(usize),
}

/// What covers the screen above the tabs and pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    Menu {
        ix: usize,
    },
    /// 10-foot Install options sheet (drive, platform, language, DLCs).
    InstallSheet {
        ix: usize,
    },
    /// 10-foot Manage Game sheet (Play status, Repair, Move, Import, Diagnostics, Mods).
    ManageGame {
        id: GameId,
        ix: usize,
    },
    /// Controller-driven 10-foot folder and drive picker.
    FilePicker,
    /// 10-foot settings transfer and Wine/Proton prefix backup/restore sheet.
    TransferSheet,
    /// Native 10-foot Mod Store & Steam Workshop browser.
    ModStore,
    /// Native 10-foot Media & Activity hub (stats, captures, achievements, journal).
    MediaActivity,
    /// Large 10-foot Performance Studio modal (HUD, Frame Gen, Post-FX, Upscaling, System).
    PerfStudio,
    /// Dedicated 2-column MangoHud customizer modal with pinned live preview.
    HudCustomizer,
    /// Centered translucent modal picker (Status, Compatibility tool, Sync, FPS limit,
    /// Save backup interval, Restore backup list & confirmation).
    Picker,
    /// "Uninstall “…”?" with Cancel (0), Uninstall (1), and RemoveArgs options (2..).
    Uninstall {
        id: GameId,
        choice: usize,
    },
    /// "Delete the theme “…”?" over the editor, the same way.
    DeleteTheme {
        id: String,
        choice: usize,
    },
    /// Steam-style centered Power menu (Sleep, Power off, Restart, Minimize, Exit, Quit, Cancel).
    PowerMenu {
        ix: usize,
    },
    /// 10-foot Display selector sheet.
    DisplaySheet,
    /// 10-foot Wi-Fi sheet with docked masked OSK.
    WifiSheet,
    /// 10-foot Bluetooth sheet with paired/nearby devices and battery pills.
    BluetoothSheet,
    /// Compose & Send in-game OSK modal.
    GameOsk,
    /// 10-foot Wine/Proton prefix browser and quick-switch sheet.
    Prefixes,
    /// "Power off this computer?" and the like, the same way.
    Power {
        action: irori_services::PowerAction,
        choice: usize,
    },
    /// Ranked executable picker when a game's executable is missing or
    /// ambiguous (or when switching manually with a controller).
    ChooseExecutable {
        id: GameId,
        title: String,
        candidates: Vec<irori_core::ExecutableCandidate>,
        loading: bool,
        ix: usize,
        /// `Some(verbose)` to immediately relaunch once the user picks one.
        retry_verbose: Option<bool>,
    },
}

/// A row in the Appearance editor sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditorRow {
    Looks,
    Layout,
    CoverShape,
    Theme,
    Accent,
    ExpandCover,
    Backdrop,
    BackdropBlur,
    BackdropOpacity,
    BackdropFit,
    AnimatedArtwork,
    HomeShelves,
    SoundPack,
    Reset,
    Delete,
}

impl EditorRow {
    pub fn id(self) -> SharedString {
        match self {
            EditorRow::HomeShelves => "bp-editor-home-shelves".into(),
            EditorRow::CoverShape => "bp-editor-cover-shape".into(),
            EditorRow::ExpandCover => "bp-editor-expand-cover".into(),
            EditorRow::BackdropBlur => "bp-editor-backdrop-blur".into(),
            EditorRow::BackdropOpacity => "bp-editor-backdrop-opacity".into(),
            EditorRow::BackdropFit => "bp-editor-backdrop-fit".into(),
            EditorRow::AnimatedArtwork => "bp-editor-animated-art".into(),
            EditorRow::SoundPack => "bp-editor-sound-pack".into(),
            other => format!("bp-editor-{other:?}").to_lowercase().into(),
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            EditorRow::Looks => "bigpicture.editor.looks",
            EditorRow::Layout => "bigpicture.editor.layout",
            EditorRow::CoverShape => "bigpicture.editor.cover_shape",
            EditorRow::Theme => "bigpicture.editor.colour_scheme",
            EditorRow::Accent => "bigpicture.editor.accent",
            EditorRow::ExpandCover => "bigpicture.editor.expand_cover",
            EditorRow::Backdrop => "bigpicture.editor.backdrop",
            EditorRow::BackdropBlur => "bigpicture.editor.backdrop_blur",
            EditorRow::BackdropOpacity => "bigpicture.editor.backdrop_opacity",
            EditorRow::BackdropFit => "bigpicture.editor.backdrop_fit",
            EditorRow::AnimatedArtwork => "bigpicture.editor.animated_art",
            EditorRow::HomeShelves => "bigpicture.editor.home_shelves",
            EditorRow::SoundPack => "bigpicture.editor.sound_pack",
            EditorRow::Reset => "bigpicture.editor.reset_defaults",
            EditorRow::Delete => "bigpicture.editor.delete",
        })
    }

    /// Whether activating this row opens the centered selector picker modal.
    pub fn is_picker(self) -> bool {
        !matches!(
            self,
            EditorRow::ExpandCover | EditorRow::SoundPack | EditorRow::Reset | EditorRow::Delete
        )
    }

    pub fn icon(self) -> Option<IconName> {
        match self {
            EditorRow::Looks => Some(IconName::Sparkles),
            EditorRow::SoundPack => Some(IconName::Volume2),
            EditorRow::Reset => Some(IconName::RotateCcw),
            EditorRow::Delete => Some(IconName::Trash),
            _ => None,
        }
    }
}

/// Selection mode of the 10-foot `FilePickerState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePickerMode {
    /// Pick an existing folder.
    Directory,
    /// Pick an existing file matching one of `extensions` (lowercase suffixes with leading dot).
    OpenFile { extensions: &'static [&'static str] },
    /// Choose a destination folder and editable filename (with OSK support).
    SaveFile {
        filename: String,
        extension: &'static str,
    },
}

/// What happens when the user confirms a folder or file in the 10-foot picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePickerTarget {
    /// Custom destination folder for the currently open 10-foot Install Sheet.
    InstallDir,
    /// Move an installed game to the selected base folder.
    MoveInstall(GameId),
    /// Import an already-installed game from the selected folder.
    ImportGame(GameId, InstallPlatform),
    /// Export per-game settings JSON to the chosen save file path.
    ExportGameSettings(GameId),
    /// Import per-game settings JSON from the chosen file path.
    ImportGameSettings(GameId),
    /// Back up a Wine/Proton prefix to the chosen `.tar.zst` save file path.
    BackupPrefix {
        prefix: PathBuf,
        skip_install_dirs: bool,
        skip_caches: bool,
        stop_running: bool,
    },
    /// Choose a `.tar.zst` archive to restore for `GameId`.
    RestorePrefixArchive(GameId),
    /// Choose a custom destination folder when restoring `archive` for `GameId`.
    RestorePrefixDest { id: GameId, archive: PathBuf },
    /// Pick a local preview video file for `GameId`.
    PreviewVideo(GameId),
    /// Pick a local theme music file for `GameId`.
    ThemeMusic(GameId),
    /// Pick a single audio file or folder for a collection.
    CollectionMusic(irori_services::CategoryRef),
    /// Pick a single audio file or folder for library-wide music.
    LibraryMusic,
    /// Pick a local folder containing custom UI sound pack `.wav` files.
    SoundPack,
    /// Pick a local `.zip`, `.7z`, or folder HD texture pack for `GameId`.
    TexturePack(GameId),
}

impl FilePickerTarget {
    pub fn allows_folder(&self) -> bool {
        !matches!(self, Self::PreviewVideo(_))
    }

    pub fn is_audio_folder(&self) -> bool {
        matches!(
            self,
            Self::ThemeMusic(_) | Self::CollectionMusic(_) | Self::LibraryMusic
        )
    }

    pub fn file_extensions(&self) -> &'static [&'static str] {
        match self {
            Self::PreviewVideo(_) => irori_settings_schema::settings::VIDEO_EXTENSIONS,
            Self::ThemeMusic(_) | Self::CollectionMusic(_) | Self::LibraryMusic => {
                irori_settings_schema::settings::AUDIO_EXTENSIONS
            }
            Self::TexturePack(_) => &["zip", "7z"],
            _ => &[],
        }
    }
}

/// Cached host binary check for `mangohud` on Linux (deterministic in tests).
pub fn has_mangohud_bin() -> bool {
    if crate::is_test_mode() {
        cfg!(target_os = "linux")
    } else {
        irori_ui_dialogs::perf::perf_probes::has_mangohud_bin()
    }
}

/// Cached host binary check for `gamescope` on Linux (deterministic in tests).
pub fn has_gamescope_bin() -> bool {
    if crate::is_test_mode() {
        cfg!(target_os = "linux")
    } else {
        irori_ui_dialogs::perf::perf_probes::has_gamescope_bin()
    }
}

/// Cached filesystem check for Mesa's `VK_LAYER_MESA_anti_lag` Vulkan layer manifest.
pub fn has_mesa_anti_lag_layer() -> bool {
    irori_ui_dialogs::perf::perf_probes::has_mesa_anti_lag_layer()
}

/// Top-level tabs in the Performance Studio, switched with `LB` / `RB`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PerfTab {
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
        cycle_slice(tabs, self, delta)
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

pub fn frame_gen_method_label(method: FrameGenMethod) -> SharedString {
    match method.brand_name() {
        Some(brand) => SharedString::new_static(brand),
        None => t("bigpicture.toggle.off"),
    }
}

pub fn active_frame_gen_method(lsfg: &LsfgSettings, afmf: &AfmfSettings) -> FrameGenMethod {
    irori_ui_dialogs::perf::perf_domain::active_frame_gen_method(lsfg, afmf, false)
}

pub fn apply_frame_gen_method(
    lsfg: &mut LsfgSettings,
    afmf: &mut AfmfSettings,
    method: FrameGenMethod,
) {
    irori_ui_dialogs::perf::perf_domain::apply_frame_gen_method(lsfg, afmf, None, method);
}

/// Frame generation methods available on the current GPU (keeping `current`
/// visible if already enabled).
pub fn visible_frame_gen_methods(
    status: &FrameGenToolStatus,
    current: FrameGenMethod,
) -> Vec<FrameGenMethod> {
    irori_ui_dialogs::perf::perf_domain::visible_frame_gen_methods(
        status.has_amd_gpu,
        status.has_nvidia_gpu,
        false,
        current,
    )
}

/// Interactive row in the Performance Studio left column and Game Page Options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PerfRow {
    SteamApply,
    RtssStatus,
    HudEnabled,
    HudPreset,
    HudPosition,
    HudCustomize,
    HudOrientation,
    FpsLimit,
    FpsLimitMethod,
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
    FgMethod,
    FgInstall(FrameGenInstallKind),
    LsfgModel,
    LsfgMultiplier,
    LsfgFlowScale,
    LsfgHdr,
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
    VkBasaltEnabled,
    VkCas,
    VkFxaa,
    VkSmaa,
    VkDls,
    ShaderPack(ShaderPackId),
    FxShader(String),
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
    OptiFgInput,
    OptiFgOutput,
    OptiMlfgRdna3,
    GameMode,
    AmdAntiLag,
    MesaGlthread,
    BgMute,
    BgFpsCap,
    BgPausePlaytime,
}

/// Value presentation of a single row in the Performance Studio or Game Page Options.
pub enum RowControl {
    Toggle(bool),
    DisabledToggle {
        on: bool,
        reason: SharedString,
    },
    Stepper {
        label: SharedString,
        /// Optional `0.0..=1.0` fill bar for numeric percentage controls.
        fill: Option<f32>,
    },
    Action {
        label: SharedString,
        installed: bool,
    },
}

pub fn vsync_label(vsync: HudVsync) -> SharedString {
    t(match vsync {
        HudVsync::Default => "bigpicture.perf.vsync_default",
        HudVsync::Off => "bigpicture.toggle.off",
        HudVsync::On => "bigpicture.toggle.on",
        HudVsync::Adaptive => "bigpicture.perf.vsync_adaptive",
        HudVsync::Mailbox => "bigpicture.perf.vsync_mailbox",
    })
}

pub fn hud_position_label(pos: HudPosition) -> SharedString {
    t(match pos {
        HudPosition::TopLeft => "bigpicture.perf.pos.top_left",
        HudPosition::TopCenter => "bigpicture.perf.pos.top_center",
        HudPosition::TopRight => "bigpicture.perf.pos.top_right",
        HudPosition::BottomLeft => "bigpicture.perf.pos.bottom_left",
        HudPosition::BottomCenter => "bigpicture.perf.pos.bottom_center",
        HudPosition::BottomRight => "bigpicture.perf.pos.bottom_right",
        HudPosition::MiddleLeft => "bigpicture.perf.pos.middle_left",
        HudPosition::MiddleRight => "bigpicture.perf.pos.middle_right",
    })
}

pub fn hud_preset_label(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "bigpicture.quick.hud_minimal",
        HudPreset::HorizontalCompact => "bigpicture.quick.hud_compact",
        HudPreset::BalancedGaming => "bigpicture.quick.hud_balanced",
        HudPreset::FullDiagnostics => "bigpicture.quick.hud_full",
        HudPreset::Custom => "bigpicture.perf.preset_custom_v",
        HudPreset::CustomHorizontal => "bigpicture.perf.preset_custom_h",
    })
}

pub fn hud_preset_desc(preset: HudPreset) -> SharedString {
    t(match preset {
        HudPreset::MinimalFps => "bigpicture.perf.preset_desc.minimal",
        HudPreset::HorizontalCompact => "bigpicture.perf.preset_desc.compact",
        HudPreset::BalancedGaming => "bigpicture.perf.preset_desc.balanced",
        HudPreset::FullDiagnostics => "bigpicture.perf.preset_desc.full",
        HudPreset::Custom | HudPreset::CustomHorizontal => "bigpicture.perf.preset_desc.custom",
    })
}

pub fn gamescope_resolution_label(width: &str, height: &str) -> SharedString {
    if let Some(preset) =
        irori_ui_dialogs::perf::perf_domain::gamescope_resolution_preset(width, height)
    {
        return SharedString::new_static(preset);
    }
    let (w, h) = (width.trim(), height.trim());
    if !w.is_empty() && !h.is_empty() {
        format!("{w}×{h}").into()
    } else {
        t("bigpicture.perf.auto")
    }
}

mod picker;
pub use picker::*;

pub fn fps_cap_label(cap: Option<u32>) -> SharedString {
    cap.map_or_else(
        || t("bigpicture.quick.fps_uncapped"),
        |fps| SharedString::from(format!("{fps} FPS")),
    )
}
