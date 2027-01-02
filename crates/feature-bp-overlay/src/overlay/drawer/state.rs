//! Pure state, drill-down stack, and row model for the in-game overlay drawer.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameId;
use irori_ui::i18n::t;

/// Top-level tabs inside the in-game overlay drawer, switched with `LB` / `RB`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum DrawerTab {
    #[default]
    Menu,
    Performance,
    Audio,
    Controllers,
    System,
}

impl DrawerTab {
    pub const ALL: [Self; 5] = [
        Self::Menu,
        Self::Performance,
        Self::Audio,
        Self::Controllers,
        Self::System,
    ];

    pub fn step(self, delta: isize) -> Self {
        let ix = Self::ALL.iter().position(|&tab| tab == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        let next = (ix + delta).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(self)
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Menu => "bigpicture.overlay.drawer.session",
            Self::Performance => "bigpicture.quick.tab.performance",
            Self::Audio => "bigpicture.quick.tab.audio",
            Self::Controllers => "bigpicture.quick.tab.controllers",
            Self::System => "bigpicture.overlay.drawer.tab.system",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Menu => IconName::LayoutGrid,
            Self::Performance => IconName::Gauge,
            Self::Audio => IconName::Volume2,
            Self::Controllers => IconName::Gamepad2,
            Self::System => IconName::SlidersHorizontal,
        }
    }
}

/// Purpose when the in-game on-screen keyboard (`DrawerPane::Keyboard`) is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OskPurpose {
    /// Type and copy text (clipboard / quick text entry over the game).
    QuickText,
    /// Write a new journal note attached to the running game.
    NewNote,
}

/// Active view on the overlay drawer's drill-down navigation stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawerPane {
    Root(DrawerTab),
    EndSession(bool),
    NativePanel,
    QuickTrial,
    Studio(super::studio::Page),
    HudFps,
    OptiScaler,
    FrameGen,
    PostFx,
    Achievements,
    Notes,
    Captures,
    Favorites,
    AudioOutputs,
    Microphone,
    DisplayModes,
    Keyboard(OskPurpose),
}

impl DrawerPane {
    pub fn title(self) -> SharedString {
        match self {
            Self::Root(tab) => tab.label(),
            Self::EndSession(restart) => t(if restart {
                "bigpicture.perf.relaunch_game"
            } else {
                "bigpicture.overlay.drawer.stop_game"
            }),
            Self::NativePanel => t("bigpicture.overlay.drawer.native"),
            Self::QuickTrial => t("bigpicture.overlay.drawer.quick_trial"),
            Self::Studio(page) => page.title(),
            Self::HudFps => t("bigpicture.perf.tab.hud"),
            Self::OptiScaler => SharedString::new_static("OptiScaler"),
            Self::FrameGen => t("bigpicture.perf.tab.framegen"),
            Self::PostFx => t("bigpicture.perf.tab.postfx"),
            Self::Achievements => t("bigpicture.page.tab.achievements"),
            Self::Notes => t("bigpicture.overlay.drawer.notes"),
            Self::Captures => t("bigpicture.overlay.drawer.captures"),
            Self::Favorites => t("bigpicture.overlay.drawer.edit_favorites"),
            Self::Microphone => t("bigpicture.overlay.drawer.microphone"),
            Self::AudioOutputs => t("bigpicture.overlay.drawer.audio_outputs"),
            Self::DisplayModes => t("bigpicture.display.modes_button"),
            Self::Keyboard(OskPurpose::QuickText) => t("bigpicture.overlay.drawer.keyboard"),
            Self::Keyboard(OskPurpose::NewNote) => t("bigpicture.overlay.drawer.new_note"),
        }
    }

    pub fn is_root(self) -> bool {
        matches!(self, Self::Root(_))
    }

    pub fn is_keyboard(self) -> bool {
        matches!(self, Self::Keyboard(_))
    }
}

/// Drill-down navigation stack preserving per-level focused row indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawerStack {
    entries: Vec<(DrawerPane, usize)>,
}

impl Default for DrawerStack {
    fn default() -> Self {
        Self::new(DrawerTab::Menu)
    }
}

impl DrawerStack {
    pub fn new(tab: DrawerTab) -> Self {
        Self {
            entries: vec![(DrawerPane::Root(tab), 0)],
        }
    }

    pub fn current(&self) -> DrawerPane {
        self.entries
            .last()
            .map_or(DrawerPane::Root(DrawerTab::Menu), |(pane, _)| *pane)
    }

    pub fn focused_row(&self) -> usize {
        self.entries.last().map_or(0, |(_, ix)| *ix)
    }

    pub fn set_focused_row(&mut self, ix: usize) {
        if let Some((_, cur)) = self.entries.last_mut() {
            *cur = ix;
        }
    }

    pub fn clamp_focus(&mut self, row_count: usize) {
        if let Some((_, cur)) = self.entries.last_mut() {
            *cur = (*cur).min(row_count.saturating_sub(1));
        }
    }

    pub fn move_focus(&mut self, delta: isize, row_count: usize) -> bool {
        if row_count == 0 {
            return false;
        }
        let cur = self.focused_row().min(row_count.saturating_sub(1));
        let next = (cur as isize + delta).clamp(0, row_count.saturating_sub(1) as isize) as usize;
        if next == cur {
            return false;
        }
        self.set_focused_row(next);
        true
    }

    pub fn root_tab(&self) -> DrawerTab {
        match self.entries.first() {
            Some((DrawerPane::Root(tab), _)) => *tab,
            _ => DrawerTab::Menu,
        }
    }

    pub fn set_root_tab(&mut self, tab: DrawerTab) {
        self.entries.clear();
        self.entries.push((DrawerPane::Root(tab), 0));
    }

    pub fn push(&mut self, pane: DrawerPane) {
        self.entries.push((pane, 0));
    }

    /// Pop one drill-down level; returns `false` if already at the root pane.
    pub fn pop(&mut self) -> bool {
        if self.entries.len() <= 1 {
            return false;
        }
        self.entries.pop();
        true
    }

    #[cfg(test)]
    pub fn depth(&self) -> usize {
        self.entries.len()
    }
}

/// Interactive row inside any non-OSK pane of the in-game overlay drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawerRow {
    // Menu -> Now playing
    Resume,
    QuickBar,
    Panel(super::panel::Control),
    EditFavorites,
    Favorite(super::favorites::Favorite),
    OpenKeyboard,
    OpenAchievements,
    OpenNotes,
    OpenCaptures,
    SaveClip,
    MarkMoment,
    TakeScreenshot,
    StopGame,
    CancelEnd,
    ConfirmEnd,
    Plan(super::profiles::Action),
    OpenTrial,
    TrialFps,
    TrialHud,
    ApplyTrial,
    SessionFps,
    SessionHud,
    UndoSession,
    PromoteHome,
    PromoteLibrary,
    PromoteMods,

    // Performance root + drill-downs
    PerfHudToggle,
    PerfHudPreset,
    PerfFpsLimit,
    OpenHudFps,
    PerfHudOrientation,
    PerfHudPosition,
    GsFpsLimit,
    GsScalingFilter,
    GsSharpness,
    GsAllowTearing,
    OpenOptiScaler,
    OptiDx12Upscaler,
    OptiDx11Upscaler,
    OptiFsr4Mode,
    OptiReflex,
    OpenFrameGen,
    FgMethod,
    FgLsfgMultiplier,
    Studio(super::studio::Control),
    Quick(super::perf_quick::QuickSetting),
    OpenPostFx,
    VkBasaltToggle,
    VkBasaltCas,
    VkBasaltFxaa,
    VkBasaltSmaa,
    SaveAndRestart(GameId),

    // Audio
    MediaPlayPause,
    MediaVolume,
    MediaSwitchPlayer,
    GameVolume,
    SystemVolume,
    OpenAudioOutputs,
    OpenMicrophone,
    InputVolume,
    SelectDevice {
        input: bool,
        id: String,
        name: String,
        active: bool,
    },

    // Controllers
    GlyphStyle,
    ConfirmButton,
    HidePointer,
    ControllerProfileInfo,
    DisconnectController {
        address: String,
        label: String,
    },

    // Notes / Captures actions
    AddNote,
    TogglePhysicalKeyboard,

    // System
    Brightness,
    GamescopeIntegration,
    PauseGameOnSleep,
    OfflineMode,
    OverlaySide,
    OverlayTrigger,
    DisplaySummary,
    SelectDisplayMode {
        connector: String,
        mode: irori_services::displays::DisplayMode,
        active: bool,
    },
    RevertDisplayMode,
    KeepDisplayMode,
    OpenBigPicture,
}

/// Visual section header inserted before specific groups of rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionHeader {
    Favorites,
    Navigation,
    Tools,
    LiveTuning,
    Profile,
    Danger,
    RequiresRestart,
    Simulation,
    Media,
    AudioLevels,
    ControllerSettings,
    SessionSystem,
}

impl SectionHeader {
    pub fn label(self) -> SharedString {
        t(match self {
            Self::Favorites => "bigpicture.overlay.drawer.shortcuts",
            Self::Navigation => "bigpicture.overlay.drawer.section.navigation",
            Self::Tools => "bigpicture.overlay.drawer.tools",
            Self::LiveTuning => "bigpicture.quick.this_session",
            Self::Profile => "bigpicture.quick.profile",
            Self::Danger => "bigpicture.options.section.danger",
            Self::RequiresRestart => "bigpicture.overlay.drawer.section.requires_restart",
            Self::Simulation => "bigpicture.perf.preview",
            Self::Media => "bigpicture.overlay.drawer.section.media",
            Self::AudioLevels => "bigpicture.overlay.drawer.section.audio",
            Self::ControllerSettings => "bigpicture.quick.tab.controllers",
            Self::SessionSystem => "bigpicture.overlay.drawer.tab.system",
        })
    }
}

/// One row item with an optional section heading rendered above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawerItem {
    pub section: Option<SectionHeader>,
    pub row: DrawerRow,
}

impl DrawerItem {
    pub fn plain(row: DrawerRow) -> Self {
        Self { section: None, row }
    }

    pub fn headed(section: SectionHeader, row: DrawerRow) -> Self {
        Self {
            section: Some(section),
            row,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_tab_steps_around_all_five_tabs() {
        assert_eq!(DrawerTab::Menu.step(1), DrawerTab::Performance);
        assert_eq!(DrawerTab::Menu.step(-1), DrawerTab::System);
        assert_eq!(DrawerTab::System.step(1), DrawerTab::Menu);
        assert_eq!(DrawerTab::Audio.step(-1), DrawerTab::Performance);
    }

    #[test]
    fn drawer_stack_preserves_focus_across_drill_downs() {
        let mut stack = DrawerStack::new(DrawerTab::Performance);
        assert_eq!(stack.current(), DrawerPane::Root(DrawerTab::Performance));
        assert!(stack.move_focus(1, 5));
        assert!(stack.move_focus(1, 5));
        assert_eq!(stack.focused_row(), 2);

        stack.push(DrawerPane::OptiScaler);
        assert_eq!(stack.current(), DrawerPane::OptiScaler);
        assert_eq!(stack.focused_row(), 0);
        assert_eq!(stack.depth(), 2);
        assert!(stack.move_focus(1, 3));
        assert_eq!(stack.focused_row(), 1);

        assert!(stack.pop());
        assert_eq!(stack.current(), DrawerPane::Root(DrawerTab::Performance));
        assert_eq!(stack.focused_row(), 2, "restores parent row index");
        assert!(!stack.pop(), "cannot pop below root");

        stack.set_root_tab(DrawerTab::Audio);
        assert_eq!(stack.current(), DrawerPane::Root(DrawerTab::Audio));
        assert_eq!(stack.focused_row(), 0);
    }

    #[test]
    fn move_focus_clamps_cleanly_at_boundaries_and_empty_lists() {
        let mut stack = DrawerStack::new(DrawerTab::Menu);
        assert!(!stack.move_focus(-1, 4));
        assert!(!stack.move_focus(1, 0));
        assert!(stack.move_focus(10, 4));
        assert_eq!(stack.focused_row(), 3);
        assert!(!stack.move_focus(1, 4));
        stack.clamp_focus(2);
        assert_eq!(stack.focused_row(), 1);
    }
}
