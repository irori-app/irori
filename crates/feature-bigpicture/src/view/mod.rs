//! The Big Picture screen: a fullscreen, controller-first launcher with two
//! tabs (Home's shelves and the Library grid), a page per game, the quick
//! menu and a bar of controller hints.
//!
//! Keyboard focus stays on the view's root; covers, chips and rows are a
//! virtual focus (`aria-activedescendant` style) driven by the gamepad
//! actions, which the keyboard reaches through the `BigPicture` key context.
//! Only the Library's search field takes real focus, and it sits outside that
//! context so typed letters stay letters.
//!
//! Rendering lives in one module per region: `backdrop` (the theme's
//! background, or the focused game's art, behind everything), `chrome` (top
//! bar and hints), `home` with a module per other Home layout (`spotlight`,
//! `cinema`, `wall`, `carousel`, `compact`), `library`, `page` (a game's
//! page), `log` (its log panel), `overlay`
//! (quick menu and confirmations), `editor` (the theme editor), `tile`
//! (covers), `commands` (what the backend runs), `system` (the computer's
//! power actions) and `sound` (the sound output). `look` holds the theme
//! and layout in use and the colours they give.

mod backdrop;
mod carousel;
pub(crate) mod chrome;
mod cinema;
mod commands;
mod compact;
mod editor;
mod file_picker;
pub(crate) mod glyphs;
mod home;
mod idle;
mod input;
mod install_sheet;
mod intro;
mod library;
mod log;
mod look;
mod manage_sheet;
pub(crate) mod media_activity;
mod mod_store;
mod mod_store_detail;
mod osk;
mod overlay;
mod page;
mod page_actions;
pub(crate) mod perf_studio;
pub(crate) mod picker;
mod power_menu;
mod sound;
mod spotlight;
mod system;
pub(crate) mod tab_rail;
mod tile;
mod uninstall_sheet;
mod wall;
mod welcome;

#[cfg(test)]
pub(crate) mod tests;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use chrono::Timelike as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, ScrollWheelEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};
use irori_core::{GameId, GameInfo, InstallPlatform};
use irori_ui::art::{GRID_IMAGE_BUDGET_BYTES, LruImageCache, art_store};
use irori_ui::i18n::t;
use irori_ui::models;
pub(crate) use look::{Colors, Look};

use crate::gamepad::{self, GamepadInput};
use crate::grid::FocusGrid;
use crate::layout::wheel::WheelTravel;
use crate::layout::{HomeLayout, Metrics};
use crate::model::{
    GameState, LibraryFilter, Row, Show, build_rows, filter_row_games, library_games, show_options,
};
use crate::theme::ShelfKind;
use irori_services::{LibrarySnapshot, UserData};

/// Focus must rest this long before the backdrop art follows it, so fast
/// scrolling does not fetch a hero image per cover passed.
const HERO_DELAY: Duration = Duration::from_millis(250);
/// Decoded cover images kept in memory.
const IMAGE_CACHE: usize = 48;
/// Dedicated hero backdrop slots (current + crossfade previous + 1 warm).
const HERO_IMAGE_CACHE: usize = 3;
/// Byte budget for full-viewport crisp hero backdrops (up to 3x 1080p BGRA).
const HERO_IMAGE_BUDGET_BYTES: usize = 24 * 1024 * 1024;

/// Big Picture's top-level tabs, switched with the shoulder buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Home,
    Library,
}

impl Tab {
    pub(crate) const ALL: [Tab; 2] = [Tab::Home, Tab::Library];

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Tab::Home => "bigpicture.tab.home",
            Tab::Library => "bigpicture.tab.library",
        })
    }
}

/// Active screen inside an open Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PageView {
    #[default]
    Hero,
    Options,
    Achievements,
    News,
}

/// Interactive focus zone on [`PageView::Hero`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HeroZone {
    #[default]
    ActionBar,
    Screenshots,
    AchievementsCard,
    About,
    NewsCard,
    Related,
    Details,
}

/// Navigation section in [`PageView::Options`]'s left rail.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum OptionsTab {
    #[default]
    Manage,
    Compatibility,
    Saves,
    Performance,
    DisplayScaling,
    FrameGen,
    PostFx,
}

impl OptionsTab {
    pub(crate) const ALL: [Self; 7] = [
        Self::Manage,
        Self::Compatibility,
        Self::Saves,
        Self::Performance,
        Self::DisplayScaling,
        Self::FrameGen,
        Self::PostFx,
    ];

    pub(crate) fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let ix = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(Self::Manage)
    }

    pub(crate) fn is_perf(self) -> bool {
        matches!(
            self,
            Self::Performance | Self::DisplayScaling | Self::FrameGen | Self::PostFx
        )
    }

    pub(crate) fn perf_tab(self) -> Option<perf_studio::PerfTab> {
        match self {
            Self::Performance => Some(perf_studio::PerfTab::Hud),
            Self::DisplayScaling => Some(perf_studio::PerfTab::Upscaling),
            Self::FrameGen => Some(perf_studio::PerfTab::FrameGen),
            Self::PostFx => Some(perf_studio::PerfTab::PostFx),
            Self::Manage | Self::Compatibility | Self::Saves => None,
        }
    }
}

/// Focus side inside [`PageView::Options`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum OptionsFocus {
    Rail,
    #[default]
    Content,
}

/// Focus side inside [`PageView::Achievements`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AchFocus {
    #[default]
    Grid,
    Rail,
}

/// Filter applied to [`PageView::News`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewsFilter {
    #[default]
    All,
    PatchNotes,
    News,
}

impl NewsFilter {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::PatchNotes, Self::News];

    pub(crate) fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let ix = Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(Self::All)
    }
}

/// Focus side inside [`PageView::News`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NewsFocus {
    #[default]
    Reader,
    List,
}

/// Filter applied to the full Achievements list in the Big Picture Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AchievementFilter {
    #[default]
    All,
    Unlocked,
    Locked,
}

impl AchievementFilter {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Unlocked, Self::Locked];

    pub(crate) fn step_wrap(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let ix = Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(Self::All)
    }
}

/// Sort order applied to the full Achievements list in the Big Picture Game Page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AchievementSort {
    #[default]
    Suggested,
    Rarest,
    Common,
    Points,
    Name,
}

impl AchievementSort {
    pub(crate) const ALL: [Self; 5] = [
        Self::Suggested,
        Self::Rarest,
        Self::Common,
        Self::Points,
        Self::Name,
    ];

    pub(crate) fn next(self) -> Self {
        let ix = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(ix + 1) % Self::ALL.len()]
    }

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Self::Suggested => "bigpicture.ach.sort_suggested",
            Self::Rarest => "bigpicture.ach.sort_rarest",
            Self::Common => "bigpicture.ach.sort_common",
            Self::Points => "bigpicture.ach.sort_points",
            Self::Name => "bigpicture.ach.sort_name",
        })
    }
}

/// The game page over the tabs.
pub(crate) struct GamePage {
    pub(crate) id: GameId,
    /// Active view inside the game page (`Hero`, `Options`, `Achievements`, `News`).
    pub(crate) view: PageView,
    /// Active focus zone on [`PageView::Hero`].
    pub(crate) zone: HeroZone,
    /// Focused button index on the Hero horizontal action bar.
    pub(crate) bar_ix: usize,
    /// Scroll handle for the Hero page body.
    pub(crate) hero_scroll: gpui_kit::ScrollHandle,
    /// Whether the "About this game" description is expanded.
    pub(crate) about_expanded: bool,
    /// Focused screenshot index inside the Hero screenshot strip.
    pub(crate) screenshot_ix: usize,
    /// Full-screen screenshot lightbox index when open.
    pub(crate) screenshot_lightbox: Option<usize>,
    /// Focused tile index inside Hero's "More like this" strip.
    pub(crate) related_ix: usize,
    /// Active section in [`PageView::Options`].
    pub(crate) opt_tab: OptionsTab,
    /// Whether controller focus is on the Options left rail or right content.
    pub(crate) opt_focus: OptionsFocus,
    /// Focused item index in the active Options section.
    pub(crate) opt_ix: usize,
    /// Scroll handle for the active Options content pane.
    pub(crate) opt_scroll: gpui_kit::ScrollHandle,
    /// Active filter in [`PageView::Achievements`].
    pub(crate) ach_filter: AchievementFilter,
    /// Active sort order in [`PageView::Achievements`].
    pub(crate) ach_sort: AchievementSort,
    /// Optional rarity filter toggled from the Achievements left rail.
    pub(crate) ach_rarity: Option<page::RarityTier>,
    /// Whether controller focus is in the Achievements grid or rarity rail.
    pub(crate) ach_focus: AchFocus,
    /// Focused rarity index in the Achievements left rail (`0..4`).
    pub(crate) ach_rail_ix: usize,
    /// Monotonic revision bumped whenever `extras.achievement_list` is replaced.
    pub(crate) ach_list_rev: u64,
    /// Cached filtered/grouped rows and summary counts for `v_virtual_list`.
    pub(crate) ach_cache: page::AchCache,
    /// Focused achievement card index in the filtered Achievements list.
    pub(crate) ach_ix: usize,
    /// Scroll handle keeping the focused achievement row inside the viewport.
    pub(crate) ach_scroll: gpui_kit::component::VirtualListScrollHandle,
    /// Hidden achievement IDs explicitly revealed by the user in this session.
    pub(crate) ach_revealed: HashSet<String>,
    /// Active filter in [`PageView::News`].
    pub(crate) news_filter: NewsFilter,
    /// Whether controller focus is on the News reader or left post list.
    pub(crate) news_focus: NewsFocus,
    /// Selected news index in the filtered News list.
    pub(crate) news_ix: usize,
    /// Scroll handle for the News left list.
    pub(crate) news_list_scroll: gpui_kit::ScrollHandle,
    /// Scroll handle for the News article reader.
    pub(crate) news_reader_scroll: gpui_kit::ScrollHandle,
    /// Platform the Install flow installs for, when chosen.
    pub(crate) platform: Option<InstallPlatform>,
    /// Launch without mods (Play Vanilla) for this game page.
    pub(crate) mods_vanilla: bool,
    /// Locally cached and asynchronously fetched page extras (compat, extra info,
    /// achievements, HLTB, news, related games, mods, wine builds, Ludusavi).
    pub(crate) extras: page::PageExtras,
    /// Background loader cancelled automatically when the page closes or switches.
    pub(crate) _load_task: Option<Task<()>>,
    /// Dedicated background task for Ludusavi install / backup / restore actions.
    pub(crate) ludusavi_busy: bool,
    pub(crate) _ludusavi_task: Option<Task<()>>,
}

impl GamePage {
    pub(crate) fn sync_ach_cache(&mut self) {
        self.ach_cache.sync(
            self.ach_list_rev,
            self.extras.achievement_list.as_ref(),
            self.ach_filter,
            self.ach_rarity,
            self.ach_sort,
        );
    }

    pub(crate) fn set_ach_rarity(&mut self, rarity: Option<page::RarityTier>) {
        self.ach_rarity = rarity;
        self.ach_ix = 0;
        self.sync_ach_cache();
        self.ach_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
    }

    pub(crate) fn set_ach_filter(&mut self, filter: AchievementFilter) {
        self.ach_filter = filter;
        self.ach_ix = 0;
        self.sync_ach_cache();
        self.ach_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
    }

    pub(crate) fn cycle_ach_sort(&mut self) {
        self.ach_sort = self.ach_sort.next();
        self.ach_ix = 0;
        self.sync_ach_cache();
        self.ach_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
    }

    pub(crate) fn scroll_to_ach(&self) {
        let target = self.ach_cache.scroll_target(self.ach_ix);
        let strategy = if self.ach_ix == 0 {
            gpui_kit::ScrollStrategy::Top
        } else {
            gpui_kit::ScrollStrategy::Nearest
        };
        self.ach_scroll.scroll_to_item(target, strategy);
    }

    fn set_extras(&mut self, extras: page::PageExtras) {
        self.ach_list_rev = self.ach_list_rev.wrapping_add(1);
        self.extras = extras;
        self.sync_ach_cache();
    }
}

/// What covers the screen above the tabs and pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Overlay {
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

/// Where Home's focus is for single-strip layouts (`Cinema`, `Spotlight`,
/// `Carousel`): on the games strip, or on the horizontal shelf/collection bar
/// above it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HomeFocus {
    #[default]
    Games,
    ShelfBar,
}

/// Whether `layout` uses the horizontal shelf/collection rail navigated by
/// pressing Up from the games strip and Left/Right along the rail.
pub(super) fn uses_shelf_rail(layout: HomeLayout) -> bool {
    matches!(
        layout,
        HomeLayout::Cinema | HomeLayout::Spotlight | HomeLayout::Carousel
    )
}

/// Where the Library tab's focus is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryFocus {
    Chips(usize),
    Grid,
}

/// In-place search state for the active Home shelf or user collection.
struct HomeSearch {
    input: Entity<InputState>,
    query: String,
    /// Shelf/collection id (`RowKind::id()`) currently being filtered.
    row_id: Option<SharedString>,
    /// Cached filtered games for `row_id`.
    games: Vec<Arc<GameInfo>>,
    /// Inline keyboard search bar is open on Home.
    searching: bool,
    /// Controller virtual keyboard is open on Home.
    osk: Option<crate::osk::OskState>,
}

/// The Library tab's state: filter, the games it yields (derived when the
/// library, user data or filter change), focus, keyboard search and controller
/// on-screen keyboard.
struct LibraryTab {
    filter: LibraryFilter,
    games: Vec<Arc<GameInfo>>,
    key: Option<(u64, usize, usize, LibraryFilter)>,
    focus: LibraryFocus,
    ix: usize,
    search: Entity<InputState>,
    searching: bool,
    osk: Option<crate::osk::OskState>,
}

/// The Big Picture view (route [`irori_ui::Route::BigPicture`]). Owns its
/// shelves and Library list (derived from the models when they change), the
/// focus, the open page and overlay, and the window's fullscreen state while
/// it lives: it enters fullscreen when created and restores the previous
/// state when released.
pub struct BigPictureView {
    pub(crate) focus: FocusHandle,
    /// The theme and layout in use, the user's themes and the editor.
    look: Look,
    tab: Tab,
    pub(crate) page: Option<GamePage>,
    /// Pages show the game's log in place of its details (Show log).
    show_log: bool,
    log: Option<log::LogPanel>,
    log_filter: log::LogFilter,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) quick_tab: crate::quick_access::QuickTab,
    pub(crate) uninstall_opts: irori_core::RemoveArgs,
    pub(crate) install_sheet: Option<install_sheet::InstallSheetState>,
    pub(crate) file_picker: Option<file_picker::FilePickerState>,
    pub(crate) mod_store: Option<mod_store::ModStoreState>,
    pub(crate) media_activity: Option<media_activity::MediaActivityState>,
    pub(crate) last_mod_store_game: Option<GameId>,
    pub(crate) perf_studio: Option<perf_studio::PerfStudioState>,
    pub(crate) hud_customizer: Option<perf_studio::hud_customizer::HudCustomizerState>,
    pub(crate) picker: Option<picker::PickerState>,
    applied_zoom: Option<f32>,
    last_viewport_h: f32,
    rows: Vec<Row>,
    rows_key: Option<(u64, usize, u32, Vec<ShelfKind>)>,
    /// The Library tab's Show choices, per library revision and user data:
    /// working them out reads every game, too much for each typed letter.
    show_options: Option<(ShowKey, Rc<Vec<Show>>)>,
    show_option_computes: usize,
    grid: FocusGrid,
    home_focus: HomeFocus,
    home_search: HomeSearch,
    last_input_source: gamepad::InputSource,
    library: LibraryTab,
    /// Wheel travel not yet turned into a focus move.
    wheel: WheelTravel,
    /// The cover under the mouse (its element id), which shows its button.
    hovered_cover: Option<SharedString>,
    pending: HashSet<GameId>,
    /// The power actions the system allows, asked when the menu opens.
    power: Vec<irori_services::PowerAction>,
    /// The power action under way (games stopping first).
    power_pending: Option<irori_services::PowerAction>,
    /// The sound outputs, read when the menu opens.
    outputs: sound::Outputs,
    /// A switch of the sound output is under way.
    pub(crate) switching_output: bool,
    /// An on-demand RomM sync is running.
    syncing_romm: bool,
    image_cache: Entity<LruImageCache>,
    hero_image_cache: Entity<LruImageCache>,
    /// Last `Background::Picture` rendered as `ImageSource::Image`; removed
    /// from GPUI's global asset table when replaced or when Big Picture closes.
    active_picture: Option<Arc<gpui_kit::Image>>,
    /// The game whose art is behind everything, the one it replaced (fading
    /// out), and a counter that restarts the crossfade.
    hero: Option<Arc<GameInfo>>,
    hero_prev: Option<Arc<GameInfo>>,
    hero_gen: u64,
    hero_task: Option<Task<()>>,
    _clock_task: Task<()>,
    /// The idle screen and its timer.
    idle: idle::Idle,
    /// Startup splash animation and boot jingle, shown on fresh Big Picture entry.
    pub(crate) intro: Option<intro::IntroState>,
    /// First-run controller welcome flow, shown until completed or skipped.
    welcome: Option<welcome::WelcomeState>,
    /// Focused action on the controller-navigable empty state.
    empty_ix: usize,
    /// Addable ROM folders discovered off the UI thread for Welcome / Empty.
    found_roms: Vec<std::path::PathBuf>,
    /// Whether adding discovered ROM folders is currently running.
    adding_roms: bool,
    /// Linux `EVIOCGRAB` held while Big Picture is focused over a running game,
    /// so navigation presses do not leak into the background game.
    pub(crate) bg_grab: Option<crate::gamepad::grab::Grab>,
    /// True after a next-launch enhancer (LSFG/AFMF/vkBasalt) was changed while
    /// a game is running, surfacing 1-click Save & Restart in Quick Access.
    pub(crate) enhancer_restart_needed: bool,
    /// Games already known to be in [`irori_core::StatusKind::Playing`] so
    /// newly launched games automatically return Big Picture to Home and focus
    /// the running cover without fighting the user when they open its page later.
    known_playing: HashSet<GameId>,
    /// Short guard window after returning from a running game (`Select + Start`)
    /// during which stray `Start` presses will not open the Quick Access sidebar.
    menu_guard_until: Option<std::time::Instant>,
    /// Tracks window activation transitions so losing focus (e.g. Alt+Tab back
    /// into a game) automatically restores background-muted game audio.
    was_window_active: bool,
    /// True while `on_input` is routing a gamepad/keyboard action so semantic
    /// cues triggered by deep handlers coalesce into a single sound per input.
    in_gamepad_input: bool,
    /// Optional high-priority semantic cue set by a handler during `on_input`.
    explicit_cue: Option<crate::nav_sound::Cue>,
    language: irori_ui::i18n::LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

/// A library revision and the user data it was read with, by identity.
type ShowKey = (u64, usize, usize);

/// Page focus snapshot inside [`NavKey`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageNavKey {
    id: GameId,
    view: PageView,
    zone: HeroZone,
    bar_ix: usize,
    opt_tab: OptionsTab,
    opt_focus: OptionsFocus,
    opt_ix: usize,
    ach_focus: AchFocus,
    ach_rail_ix: usize,
    ach_ix: usize,
    news_focus: NewsFocus,
    news_ix: usize,
    lightbox: Option<usize>,
}

/// Where the focus is and what is open, for the navigation sounds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NavKey {
    tab: Tab,
    quick_tab: crate::quick_access::QuickTab,
    page: Option<PageNavKey>,
    flags: (bool, bool, bool),
    overlay: Option<Overlay>,
    picker_ix: Option<usize>,
    welcome: Option<welcome::WelcomeState>,
    empty_ix: usize,
    grid: FocusGrid,
    home_focus: HomeFocus,
    library_focus: LibraryFocus,
    library_ix: usize,
}

/// Snapshot of modal/keyboard/tab state for transition-aware tactile cues.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct NavSnap {
    pub(super) osk_or_search: bool,
    pub(super) has_overlay: bool,
    pub(super) overlay_is_modal: bool,
    pub(super) perf_tab: Option<perf_studio::PerfTab>,
}

/// Choose the tactile sound for a gamepad/keyboard input by comparing state
/// before and after routing:
/// - opening/closing the virtual keyboard or search bar -> `KeyboardOpen` / `MenuClose`
/// - opening/closing the sidebar or a modal overlay -> `MenuOpen` / `MenuClose`
/// - switching tabs or Performance Studio panes -> `Tab`
/// - moving focus -> `Move`; hitting a boundary/edge -> `Bump`
/// - closing a page/panel -> `Back`; confirming an item -> `Confirm`
pub(super) fn resolve_nav_cue(
    input: GamepadInput,
    before: &NavSnap,
    after: &NavSnap,
    changed: bool,
    editing: bool,
) -> Option<crate::nav_sound::Cue> {
    use crate::nav_sound::Cue;
    if !before.osk_or_search && after.osk_or_search {
        return Some(Cue::KeyboardOpen);
    }
    if before.osk_or_search && !after.osk_or_search {
        return Some(Cue::MenuClose);
    }
    if (!before.has_overlay && after.has_overlay)
        || (!before.overlay_is_modal && after.overlay_is_modal)
    {
        return Some(Cue::MenuOpen);
    }
    if before.has_overlay && !after.has_overlay {
        return Some(Cue::MenuClose);
    }
    if before.perf_tab.is_some() && after.perf_tab.is_some() && before.perf_tab != after.perf_tab {
        return Some(Cue::Tab);
    }
    match input {
        GamepadInput::Confirm | GamepadInput::Alt => Some(Cue::Confirm),
        GamepadInput::Search | GamepadInput::Menu | GamepadInput::Guide if changed => {
            Some(Cue::MenuOpen)
        }
        GamepadInput::Back if changed => Some(Cue::Back),
        GamepadInput::PrevPage | GamepadInput::NextPage if changed => Some(Cue::Tab),
        input if input.is_directional() && (changed || editing) => Some(Cue::Move),
        input if input.is_directional() => Some(Cue::Bump),
        _ => None,
    }
}

/// The current time in the interface language's usual clock format.
pub(crate) fn clock_text() -> SharedString {
    let now = chrono::Local::now();
    crate::text::clock(now.hour(), now.minute())
}

impl BigPictureView {
    /// Build the view, enter fullscreen (remembering the previous state)
    /// unless `bigPictureFullscreen` is off, and take keyboard focus.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let m = models(cx).clone();
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("bigpicture.search.placeholder")));
        let home_search_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("bigpicture.search.placeholder")));
        let mut subscriptions = vec![
            cx.observe(&m.library, |this, _, cx| {
                this.refresh(cx);
                cx.notify();
            }),
            cx.observe(&m.settings, |this, settings, cx| {
                let ui = settings.read(cx).app.ui.clone();
                let zoom = ui.big_picture_zoom_for(this.last_viewport_h);
                this.applied_zoom = Some(zoom);
                irori_ui::theme::set_zoom(Some(zoom), cx);
                this.look.follow_settings(&ui);
                this.refresh(cx);
                this.schedule_idle(cx);
                cx.notify();
            }),
            cx.observe(&m.statuses, |this, statuses, cx| {
                let current: HashSet<GameId> = statuses.read(cx).playing().cloned().collect();
                let newly_started = current
                    .iter()
                    .find(|id| !this.known_playing.contains(*id))
                    .cloned();
                this.known_playing = current;
                if let Some(id) = newly_started
                    && !this.show_log
                {
                    this.return_home_for_running_game(id, cx);
                }
                cx.notify();
            }),
            cx.observe(&m.downloads, |_, _, cx| cx.notify()),
            cx.observe(&m.now_playing, |_, _, cx| cx.notify()),
            cx.observe(&art_store(cx), |_, _, cx| cx.notify()),
            cx.observe_global::<crate::ShowGame>(|this, cx| this.show_requested_game(cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                if this.was_window_active && !active {
                    let b = irori_ui::backend(cx);
                    if !b.running_games().is_empty() {
                        let bg = b.clone();
                        b.spawn(async move {
                            bg.restore_minimized_games_on_blur().await;
                        });
                    }
                }
                this.was_window_active = active;
            }),
            cx.on_focus_lost(window, |this, window, cx| {
                if !this.library.searching
                    && !this.home_search.searching
                    && !this.log_filter.editing
                {
                    this.focus.focus(window, cx);
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.refresh(cx),
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            this.close_search(window, cx)
                        }
                        _ => {}
                    }
                    cx.notify();
                },
            ),
            cx.subscribe_in(
                &home_search_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => {
                            this.sync_home_search(cx);
                            this.after_focus_change(cx);
                        }
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            this.close_home_search_input(window, cx);
                        }
                        _ => {}
                    }
                    cx.notify();
                },
            ),
        ];
        if let Some(pad) = gamepad::model(cx) {
            subscriptions.push(cx.observe(&pad, |_, _, cx| cx.notify()));
        }
        let (log_filter, log_filter_subscription) = log::LogFilter::new(window, cx);
        subscriptions.push(log_filter_subscription);

        // Big Picture's own interface size, for TVs and ultrawides, while it shows.
        let initial_h = f32::from(window.viewport_size().height).max(720.0);
        let initial_zoom = m.settings.read(cx).app.ui.big_picture_zoom_for(initial_h);
        irori_ui::theme::set_zoom(Some(initial_zoom), cx);
        cx.on_release(|_, cx| irori_ui::theme::set_zoom(None, cx))
            .detach();

        // Fullscreen unless the user keeps Big Picture in the window; only a
        // state Big Picture changed is put back. Standalone sessions always
        // stay fullscreen even if the user visits Stores or Emulators.
        let standalone = irori_core::platform::in_standalone_session();
        let restore_fullscreen = window.is_fullscreen();
        if !restore_fullscreen && (standalone || m.settings.read(cx).app.ui.big_picture_fullscreen)
        {
            window.toggle_fullscreen();
            if !standalone {
                cx.on_release_in(window, move |_, window, _| {
                    if window.is_fullscreen() != restore_fullscreen {
                        window.toggle_fullscreen();
                    }
                })
                .detach();
            }
        }

        let clock_task = cx.spawn(async move |this, cx| {
            loop {
                let second = chrono::Local::now().second() as u64;
                cx.background_executor()
                    .timer(Duration::from_secs(60 - second.min(59)))
                    .await;
                let updated = this.update(cx, |_, cx| cx.notify());
                if updated.is_err() {
                    break;
                }
            }
        });

        focus.focus(window, cx);
        let look = Look::new(&m.settings.read(cx).app.ui);
        let window_handle = window.window_handle();
        cx.on_release(move |this: &mut Self, cx| {
            crate::session::save(
                crate::session::BigPictureSession {
                    tab: this.tab,
                    grid: this.grid.clone(),
                    home_focus: this.home_focus,
                    library_filter: this.library.filter.clone(),
                    library_ix: this.library.ix,
                    page_id: this.page.as_ref().map(|p| p.id.clone()),
                    show_log: this.show_log,
                },
                cx,
            );
            if let Some(img) = this.active_picture.take() {
                irori_ui::art::drop_image_asset_in(img, window_handle, cx);
            }
            if let Some(intro) = this.intro.take() {
                intro.cleanup(cx);
            }
            let b = irori_ui::backend(cx);
            if !b.running_games().is_empty() {
                let bg = b.clone();
                b.spawn(async move {
                    bg.restore_minimized_games_on_blur().await;
                });
            }
        })
        .detach();
        let mut this = Self {
            focus,
            look,
            tab: Tab::Home,
            page: None,
            show_log: false,
            log: None,
            log_filter,
            overlay: None,
            quick_tab: crate::quick_access::QuickTab::Menu,
            uninstall_opts: irori_core::RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
            install_sheet: None,
            file_picker: None,
            mod_store: None,
            media_activity: None,
            last_mod_store_game: None,
            perf_studio: None,
            hud_customizer: None,
            picker: None,
            applied_zoom: Some(initial_zoom),
            last_viewport_h: initial_h,
            rows: Vec::new(),
            rows_key: None,
            grid: FocusGrid::default(),
            home_focus: HomeFocus::Games,
            home_search: HomeSearch {
                input: home_search_input,
                query: String::new(),
                row_id: None,
                games: Vec::new(),
                searching: false,
                osk: None,
            },
            last_input_source: gamepad::InputSource::Keyboard,
            library: LibraryTab {
                filter: LibraryFilter::default(),
                games: Vec::new(),
                key: None,
                focus: LibraryFocus::Grid,
                ix: 0,
                search,
                searching: false,
                osk: None,
            },
            wheel: WheelTravel::default(),
            hovered_cover: None,
            show_options: None,
            show_option_computes: 0,
            pending: HashSet::new(),
            power: Vec::new(),
            power_pending: None,
            outputs: Default::default(),
            switching_output: false,
            syncing_romm: false,
            image_cache: LruImageCache::with_budget(IMAGE_CACHE, GRID_IMAGE_BUDGET_BYTES, cx),
            hero_image_cache: LruImageCache::with_budget(
                HERO_IMAGE_CACHE,
                HERO_IMAGE_BUDGET_BYTES,
                cx,
            ),
            active_picture: None,
            hero: None,
            hero_prev: None,
            hero_gen: 0,
            hero_task: None,
            _clock_task: clock_task,
            idle: idle::Idle::new(),
            intro: None,
            welcome: welcome::should_show_welcome().then(welcome::WelcomeState::default),
            empty_ix: 0,
            found_roms: Vec::new(),
            adding_roms: false,
            bg_grab: None,
            enhancer_restart_needed: false,
            known_playing: {
                let mut known: HashSet<GameId> = m.statuses.read(cx).playing().cloned().collect();
                known.extend(irori_ui::backend(cx).running_games());
                known
            },
            menu_guard_until: None,
            was_window_active: window.is_window_active(),
            in_gamepad_input: false,
            explicit_cue: None,
            language: irori_ui::i18n::LanguageStamp::new(),
            _subscriptions: subscriptions,
        };
        if this.welcome.is_some() || m.library.read(cx).snapshot.games.is_empty() {
            this.probe_rom_folders(window, cx);
        }
        this.load_user_themes(window, cx);
        this.refresh_power(cx);
        this.refresh_outputs(cx);
        // Warm the cached achievement index off the UI thread so the Library
        // "With achievements" filter and focused game trophy badges populate
        // immediately without blocking render frames.
        let ach_backend = irori_ui::backend(cx);
        let ach_task = irori_ui::state::run_infallible(cx, async move {
            let _ = ach_backend.achievement_index().await;
        });
        cx.spawn(async move |this, cx| {
            let _ = ach_task.await;
            let _ = this.update(cx, |this, cx| {
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        if let Some(saved) = crate::session::load(cx) {
            this.tab = saved.tab;
            this.grid = saved.grid;
            this.home_focus = saved.home_focus;
            this.show_log = saved.show_log;
            let saved_query = saved.library_filter.query.clone();
            this.library.filter = saved.library_filter;
            this.library.ix = saved.library_ix;
            if !saved_query.is_empty() {
                this.library
                    .search
                    .update(cx, |s, cx| s.set_value(saved_query, window, cx));
            }
            this.refresh(cx);
            if let Some(page_id) = saved.page_id
                && this.find_game(&page_id).is_some()
            {
                this.open_page(page_id, cx);
            }
        } else {
            this.refresh(cx);
        }
        this.show_requested_game(cx);
        this.hero = this.focused_game().cloned();
        this.schedule_idle(cx);
        if irori_ui::backend(cx).running_games().is_empty() {
            this.start_intro(window, cx);
        }
        this
    }

    /// Release cover, hero backdrop, and theme picture textures from the active
    /// window's GPU sprite atlas before leaving `Route::BigPicture`.
    pub fn clear_image_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.image_cache
            .update(cx, |images, cx| images.clear(Some(window), cx));
        self.hero_image_cache
            .update(cx, |images, cx| images.clear(Some(window), cx));
        if let Some(img) = self.active_picture.take() {
            irori_ui::art::drop_image_asset(img, Some(window), cx);
        }
    }

    /// Return Big Picture to Home and focus a newly started game so the user
    /// lands on a clear home view with its live running indicator whenever they
    /// switch back from the game.
    pub(crate) fn return_home_for_running_game(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.page = None;
        self.overlay = None;
        self.picker = None;
        self.hud_customizer = None;
        self.perf_studio = None;
        self.install_sheet = None;
        self.file_picker = None;
        self.mod_store = None;
        self.media_activity = None;
        self.tab = Tab::Home;
        self.home_focus = HomeFocus::Games;
        self.refresh(cx);
        let found = self.rows.iter().enumerate().find_map(|(row, r)| {
            r.games
                .iter()
                .position(|g| g.id() == id)
                .map(|col| (row, col))
        });
        if let Some((row, col)) = found {
            let lens = self.lens();
            self.grid.set(row, col, &lens);
        }
        self.after_focus_change(cx);
    }

    /// Open the page of the game asked for through [`crate::show_game`],
    /// focusing it on Home when a shelf has it.
    fn show_requested_game(&mut self, cx: &mut Context<Self>) {
        let Some(id) = crate::take_shown_game(cx) else {
            return;
        };
        let found = self.rows.iter().enumerate().find_map(|(row, r)| {
            r.games
                .iter()
                .position(|g| g.id() == id)
                .map(|col| (row, col))
        });
        if let Some((row, col)) = found {
            let lens = self.lens();
            self.grid.set(row, col, &lens);
            self.tab = Tab::Home;
        }
        self.open_page(id, cx);
    }

    /// The focused game: the page's game, else the focused cover of the tab.
    pub(crate) fn focused_game(&self) -> Option<&Arc<GameInfo>> {
        if let Some(page) = &self.page {
            return self.find_game(&page.id);
        }
        self.tab_game()
    }

    /// The focused cover of the current tab.
    fn tab_game(&self) -> Option<&Arc<GameInfo>> {
        match self.tab {
            Tab::Home => {
                let (row, col) = self.home_focused()?;
                self.home_games(row).get(col)
            }
            Tab::Library => self.library.games.get(self.library.ix),
        }
    }

    /// Index of the Home row currently pinned by an active Home search, if any.
    pub(super) fn active_home_search_row(&self) -> Option<usize> {
        let active = !self.home_search.query.is_empty()
            || self.home_search.osk.is_some()
            || self.home_search.searching;
        if !active {
            return None;
        }
        let id = self.home_search.row_id.as_ref()?;
        self.rows.iter().position(|r| r.kind.id() == *id)
    }

    /// Games shown on Home row `row_ix` (filtered when Home search is active
    /// on that row, otherwise the full shelf/collection).
    pub(super) fn home_games(&self, row_ix: usize) -> &[Arc<GameInfo>] {
        if self.active_home_search_row() == Some(row_ix) && !self.home_search.query.is_empty() {
            return &self.home_search.games;
        }
        self.rows
            .get(row_ix)
            .map_or(&[], |row| row.games.as_slice())
    }

    /// Focused `(row, col)` on Home, keeping the active search collection
    /// pinned even while a query matches zero games.
    pub(super) fn home_focused(&self) -> Option<(usize, usize)> {
        if let Some(row_ix) = self.active_home_search_row() {
            let len = self.home_games(row_ix).len();
            let col = self.grid.column(row_ix).min(len.saturating_sub(1));
            return Some((row_ix, col));
        }
        self.grid.focused(&self.lens())
    }

    /// Title of the Home shelf/collection currently being searched.
    pub(super) fn home_search_row_title(&self) -> Option<SharedString> {
        let row_ix = self
            .active_home_search_row()
            .or_else(|| self.home_focused().map(|(r, _)| r))?;
        self.rows.get(row_ix).map(|r| r.kind.title())
    }

    /// Recompute the filtered Home row games from `home_search.input`.
    pub(super) fn sync_home_search(&mut self, cx: &App) {
        self.home_search.query = self.home_search.input.read(cx).value().trim().to_string();
        if let Some(id) = self.home_search.row_id.as_ref()
            && let Some(row_ix) = self.rows.iter().position(|r| r.kind.id() == *id)
        {
            self.home_search.games =
                filter_row_games(&self.rows[row_ix].games, &self.home_search.query);
            let lens = self.lens();
            if !self.home_search.games.is_empty() {
                let col = self
                    .grid
                    .column(row_ix)
                    .min(self.home_search.games.len().saturating_sub(1));
                self.grid.set(row_ix, col, &lens);
            }
        } else {
            self.home_search.row_id = None;
            self.home_search.games.clear();
        }
    }

    /// Clear Home collection search state and reset its text input.
    pub(super) fn clear_home_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_active = !self.home_search.query.is_empty()
            || self.home_search.row_id.is_some()
            || self.home_search.searching
            || self.home_search.osk.is_some();
        if !was_active {
            return;
        }
        self.home_search.query.clear();
        self.home_search.row_id = None;
        self.home_search.games.clear();
        self.home_search.searching = false;
        self.home_search.osk = None;
        self.home_search
            .input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.after_focus_change(cx);
    }

    fn reset_home_search_state(&mut self) {
        self.home_search.query.clear();
        self.home_search.row_id = None;
        self.home_search.games.clear();
        self.home_search.searching = false;
        self.home_search.osk = None;
    }

    /// Open search scoped to the currently focused Home shelf/collection.
    fn open_home_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row_ix, _)) = self.home_focused() else {
            return;
        };
        let row_id = self.rows[row_ix].kind.id();
        let row_title = self.rows[row_ix].kind.title();
        if self.home_search.row_id.as_ref() != Some(&row_id) {
            self.home_search.query.clear();
            self.home_search.row_id = Some(row_id);
            self.home_search
                .input
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
        let placeholder = irori_ui::i18n::t_args(
            "bigpicture.search.in_collection",
            &[("name", row_title.as_str())],
        );
        self.home_search
            .input
            .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        self.sync_home_search(cx);
        self.home_focus = HomeFocus::Games;
        let from_controller = self.last_input_source == gamepad::InputSource::Controller;
        if from_controller {
            self.home_search.searching = false;
            self.home_search.osk = Some(crate::osk::OskState::default());
        } else {
            self.home_search.osk = None;
            self.home_search.searching = true;
            self.home_search
                .input
                .update(cx, |s, cx| s.focus(window, cx));
        }
        self.after_focus_change(cx);
    }

    pub(super) fn close_home_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.home_search.searching {
            return;
        }
        self.home_search.searching = false;
        if self.home_search.query.is_empty() {
            self.home_search.row_id = None;
            self.home_search.games.clear();
        }
        self.focus.focus(window, cx);
        self.after_focus_change(cx);
    }

    /// A game by id, from the library or (for one hidden meanwhile) the
    /// lists Big Picture holds.
    pub(crate) fn find_game(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        self.rows
            .iter()
            .flat_map(|r| r.games.iter())
            .chain(self.library.games.iter())
            .find(|g| g.id() == *id)
    }

    fn sync_zoom(&mut self, window: &Window, cx: &mut App) {
        let h = f32::from(window.viewport_size().height);
        if h <= 0.0 {
            return;
        }
        self.last_viewport_h = h;
        let zoom = models(cx).settings.read(cx).app.ui.big_picture_zoom_for(h);
        if self.applied_zoom.is_none_or(|z| (z - zoom).abs() > 0.001) {
            self.applied_zoom = Some(zoom);
            irori_ui::theme::set_zoom(Some(zoom), cx);
        }
    }

    pub(super) fn page_game(&self, cx: &App) -> Option<Arc<GameInfo>> {
        let id = &self.page.as_ref()?.id;
        models(cx)
            .library
            .read(cx)
            .snapshot
            .enriched(id)
            .or_else(|| self.find_game(id).cloned())
    }

    /// Whether the game page is open.
    #[cfg(test)]
    pub(crate) fn is_page_open(&self) -> bool {
        self.page.is_some()
    }

    /// Whether the quick menu or a confirmation is open.
    #[cfg(test)]
    pub(crate) fn is_overlay_open(&self) -> bool {
        self.overlay.is_some()
    }

    fn lens(&self) -> Vec<usize> {
        (0..self.rows.len())
            .map(|i| self.home_games(i).len())
            .collect()
    }

    pub(super) fn metrics(&self, window: &Window) -> Metrics {
        let rem = window.rem_size();
        let size = irori_ui::style::visible_size(window);
        Metrics::styled(
            size.width / rem,
            size.height / rem,
            self.look.theme().covers,
        )
    }

    /// Rebuild the shelves and the Library list when their inputs changed,
    /// keeping focus on the same game when it still exists.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let m = models(cx);
        let (snapshot, user, categories) = {
            let lib = m.library.read(cx);
            (
                lib.snapshot.clone(),
                lib.user.clone(),
                lib.categories.clone(),
            )
        };
        let max_recent = m.settings.read(cx).app.max_recent_games;
        // The category index is new whenever the user data is, and with new
        // HowLongToBeat times or a new day.
        let user_ptr = Arc::as_ptr(&categories) as usize;

        let shelves = self.look.theme().shelves.clone();
        let key = (snapshot.revision, user_ptr, max_recent, shelves);
        if self.rows_key.as_ref() != Some(&key) {
            let previous = self.grid.focused(&self.lens()).and_then(|(r, c)| {
                Some((
                    self.rows.get(r)?.kind.clone(),
                    self.rows.get(r)?.games.get(c)?.id(),
                ))
            });
            self.rows = build_rows(&snapshot, &user, max_recent as usize, &key.3, &categories);
            self.rows_key = Some(key);
            let lens = self.lens();
            self.grid.clamp(&lens);
            if let Some((kind, id)) = previous
                && let Some(row) = self.rows.iter().position(|r| r.kind == kind)
                && let Some(col) = self.rows[row].games.iter().position(|g| g.id() == id)
            {
                self.grid.set(row, col, &lens);
            }
            self.sync_home_search(cx);
        }

        let achievements = irori_ui::backend(cx).cached_achievement_index();
        let ach_ptr = Arc::as_ptr(&achievements) as usize;
        let options = self.show_options(&snapshot, &user, &achievements);
        let lib = &mut self.library;
        lib.filter.query = lib.search.read(cx).value().trim().to_string();
        if !options.contains(&lib.filter.show) {
            lib.filter.show = Default::default();
        }
        let key = (snapshot.revision, user_ptr, ach_ptr, lib.filter.clone());
        if lib.key.as_ref() != Some(&key) {
            let previous = lib.games.get(lib.ix).map(|g| g.id());
            lib.games = library_games(&snapshot, &user, &achievements, &lib.filter);
            lib.key = Some(key);
            lib.ix = previous
                .and_then(|id| lib.games.iter().position(|g| g.id() == id))
                .unwrap_or(0);
        }

        if self.hero.is_none() {
            self.hero = self.focused_game().cloned();
        }
    }

    /// The Library tab's Show choices for this library.
    fn show_options(
        &mut self,
        snapshot: &LibrarySnapshot,
        user: &Arc<UserData>,
        achievements: &Arc<irori_services::AchievementIndex>,
    ) -> Rc<Vec<Show>> {
        let key = (
            snapshot.revision,
            Arc::as_ptr(user) as usize,
            Arc::as_ptr(achievements) as usize,
        );
        if let Some((k, options)) = &self.show_options
            && *k == key
        {
            return options.clone();
        }
        let options = Rc::new(show_options(snapshot, user, achievements));
        self.show_options = Some((key, options.clone()));
        self.show_option_computes += 1;
        options
    }

    /// How many times the Show choices were worked out.
    #[cfg(test)]
    pub(crate) fn show_option_computes(&self) -> usize {
        self.show_option_computes
    }

    pub(super) fn page_state(&self, game: &GameInfo, cx: &App) -> GameState {
        let mut state = Self::game_state(game, cx);
        if let Some(page) = &self.page
            && page.id == game.id()
        {
            state.needs_prepare =
                page.extras.needs_prepare || !page.extras.matched_bundled.is_empty();
        }
        state
    }

    /// Sync Linux controller isolation (`EVIOCGRAB`) while Big Picture is the
    /// active window in front of a running game.
    pub(crate) fn sync_background_grab(&mut self, window: &Window, cx: &App) {
        let should_grab =
            window.is_window_active() && !irori_ui::backend(cx).running_games().is_empty();
        if should_grab {
            if self.bg_grab.is_none() {
                self.bg_grab = crate::gamepad::start_grab(cx);
            }
        } else if self.bg_grab.is_some() {
            self.bg_grab = None;
        }
    }

    fn on_resume_running_game_chord(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = irori_ui::backend(cx).running_games().into_iter().next() else {
            return;
        };
        self.overlay = None;
        self.perf_studio = None;
        self.picker = None;
        self.media_activity = None;
        self.mod_store = None;
        self.bg_grab = None;
        self.resume_running_game(id, window, cx);
        cx.notify();
    }
}

impl Focusable for BigPictureView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BigPictureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if crate::overlay::take_pending_ingame_return(cx) {
            self.intro = None;
            self.menu_guard_until = Some(std::time::Instant::now() + Duration::from_millis(900));
            if let Some(running_id) = crate::overlay::running_game(cx)
                .or_else(|| irori_ui::backend(cx).running_games().into_iter().next())
            {
                self.return_home_for_running_game(running_id, cx);
            } else {
                self.page = None;
                self.overlay = None;
                self.picker = None;
                self.hud_customizer = None;
                self.perf_studio = None;
                self.media_activity = None;
                self.mod_store = None;
                self.tab = Tab::Home;
                self.home_focus = HomeFocus::Games;
                self.after_focus_change(cx);
            }
            self.focus.focus(window, cx);
        }
        self.sync_zoom(window, cx);
        self.sync_background_grab(window, cx);
        if let Some((msg, is_err)) = self
            .perf_studio
            .as_mut()
            .and_then(|st| st.pending_toast.take())
        {
            use gpui_kit::component::WindowExt as _;
            use gpui_kit::component::notification::Notification;
            let toast = if is_err {
                Notification::warning(msg)
            } else {
                Notification::success(msg)
            };
            window.push_notification(toast, cx);
        }
        if self.language.changed() {
            self.library.search.update(cx, |s, cx| {
                s.set_placeholder(t("bigpicture.search.placeholder"), window, cx);
            });
        }
        let c = Colors::of(cx, self.look.theme());
        let metrics = self.metrics(window);
        let font = self.look.theme().font.family(&cx.theme().mono_font_family);
        let empty = models(cx).library.read(cx).snapshot.games.is_empty();
        if empty || self.page.is_none() {
            self.sync_log(None, cx);
        }
        let content = if let Some(welcome) = self.render_welcome(c, metrics, cx) {
            welcome
        } else if empty {
            self.render_empty_screen(c, metrics, cx)
        } else if self.page.is_some() {
            self.render_page(c, metrics, window, cx)
        } else {
            let tab = match self.tab {
                Tab::Home => match self.look.layout() {
                    HomeLayout::Shelves => self.render_home(c, metrics, window, cx),
                    HomeLayout::Spotlight => self.render_spotlight(c, metrics, window, cx),
                    HomeLayout::Cinema => self.render_cinema(c, metrics, window, cx),
                    HomeLayout::Wall => self.render_wall(c, metrics, window, cx),
                    HomeLayout::Carousel => self.render_carousel(c, metrics, window, cx),
                    HomeLayout::Compact => self.render_compact(c, metrics, window, cx),
                },
                Tab::Library => self.render_library(c, metrics, window, cx),
            };
            // A tab (or the tab under a closed page) rises in as it appears,
            // and again when Home changes layout; it keeps its id while
            // showing, so this plays once.
            if irori_ui::style::reduce_motion(cx) {
                tab
            } else {
                irori_ui::motion::rise_in(
                    SharedString::from(format!(
                        "bp-tab-{:?}-{}",
                        self.tab,
                        self.look.layout().id()
                    )),
                    v_flex().flex_1().min_h_0().size_full().child(tab),
                    12.,
                )
            }
        };
        let backdrop = self.render_backdrop(c, window, cx);
        div()
            .image_cache(self.image_cache.clone())
            .id("big-picture-root")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(c.background)
            .text_color(c.foreground)
            .font_family(font)
            .child(
                div()
                    .id("big-picture")
                    .role(Role::Application)
                    .aria_label(t("bigpicture.title"))
                    .key_context(crate::CONTEXT)
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event, _, cx| {
                        if this.intro.is_some() {
                            if intro::is_skip_key(event) {
                                this.try_skip_intro(cx);
                            }
                            if !gamepad::is_synthesizing() {
                                cx.stop_propagation();
                            }
                        }
                    }))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .on_action(cx.listener(|this, _: &gamepad::Up, w, cx| {
                        this.on_input(GamepadInput::Up, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Down, w, cx| {
                        this.on_input(GamepadInput::Down, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Left, w, cx| {
                        this.on_input(GamepadInput::Left, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Right, w, cx| {
                        this.on_input(GamepadInput::Right, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Confirm, w, cx| {
                        this.on_input(GamepadInput::Confirm, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Back, w, cx| {
                        this.on_input(GamepadInput::Back, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Alt, w, cx| {
                        this.on_input(GamepadInput::Alt, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Search, w, cx| {
                        this.on_input(GamepadInput::Search, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Menu, w, cx| {
                        this.on_input(GamepadInput::Menu, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::PrevPage, w, cx| {
                        this.on_input(GamepadInput::PrevPage, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::ResumeRunningGame, w, cx| {
                        this.on_resume_running_game_chord(w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::NextPage, w, cx| {
                        this.on_input(GamepadInput::NextPage, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::PrevTrigger, w, cx| {
                        this.on_input(GamepadInput::PrevTrigger, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::NextTrigger, w, cx| {
                        this.on_input(GamepadInput::NextTrigger, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &gamepad::Guide, w, cx| {
                        this.on_input(GamepadInput::Guide, w, cx)
                    }))
                    .capture_key_down(|event, _, _| {
                        if !gamepad::is_synthesizing()
                            && !event.keystroke.key.eq_ignore_ascii_case("f24")
                        {
                            gamepad::set_last_input_source(gamepad::InputSource::Keyboard);
                        }
                    })
                    .on_scroll_wheel(
                        cx.listener(|this, e: &ScrollWheelEvent, w, cx| this.on_wheel(e, w, cx)),
                    )
                    .on_mouse_move(cx.listener(|this, _: &gpui_kit::MouseMoveEvent, _, cx| {
                        this.note_input(cx);
                    }))
                    .child(backdrop)
                    .child(
                        v_flex()
                            .absolute()
                            .inset_0()
                            .size_full()
                            .child(self.render_top_bar(c, metrics, cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_hidden()
                                    .child(content),
                            )
                            .child(self.render_hints(c, metrics, cx)),
                    )
                    .when_some(self.render_page_lightbox(c, window, cx), |d, lb| {
                        d.child(lb)
                    })
                    .when_some(self.render_editor(c, metrics, cx), |d, editor| {
                        d.child(editor)
                    })
                    .when_some(self.render_overlay(c, metrics, cx), |d, overlay| {
                        d.child(overlay)
                    })
                    .when_some(self.render_osk(c, metrics, cx), |d, osk| d.child(osk)),
            )
            .when(self.library.searching, |d| {
                d.child(self.render_search(c, metrics, cx))
            })
            .when(self.home_search.searching, |d| {
                d.child(self.render_home_search(c, metrics, cx))
            })
            .when(self.log_filter.editing, |d| {
                d.child(self.render_log_filter(c, metrics, cx))
            })
            .when_some(self.render_idle(c, cx), |d, idle| d.child(idle))
            .when_some(self.render_intro(window, cx), |d, intro| d.child(intro))
    }
}
