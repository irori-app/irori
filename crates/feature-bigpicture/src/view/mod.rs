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
//! page), `log` (its log panel) and `settings` (its settings), `overlay`
//! (quick menu and confirmations), `editor` (the theme editor), `tile`
//! (covers), `commands` (what the backend runs), `system` (the computer's
//! power actions) and `sound` (the sound output). `look` holds the theme
//! and layout in use and the colours they give.

mod backdrop;
mod carousel;
mod chrome;
mod cinema;
mod commands;
mod compact;
mod editor;
mod home;
mod idle;
mod library;
mod log;
mod look;
mod osk;
mod overlay;
mod page;
mod settings;
mod sound;
mod spotlight;
mod system;
mod tile;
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
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::i18n::t;
use irori_ui::models;
use look::{Colors, Look};

use crate::gamepad::{self, GamepadInput};
use crate::grid::FocusGrid;
use crate::layout::home::{Dir, grid_move, wall_step};
use crate::layout::wheel::{WheelTravel, WheelView};
use crate::layout::{GridStep, HomeLayout, Metrics, grid_step};
use crate::model::{
    Chip, GameAction, GameState, LibraryFilter, PagePaneTab, PageRow, Row, Show, StatusFilter,
    build_rows, cover_action, cycle, disabled_reason, filter_row_games, install_platforms,
    library_games, main_action, page_rows, show_options,
};
use crate::theme::ShelfKind;
use irori_services::{LibrarySnapshot, UserData};

/// Focus must rest this long before the backdrop art follows it, so fast
/// scrolling does not fetch a hero image per cover passed.
const HERO_DELAY: Duration = Duration::from_millis(250);
/// Decoded cover images kept in memory.
const IMAGE_CACHE: usize = 128;

/// Big Picture's top-level tabs, switched with the shoulder buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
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

/// The game page over the tabs.
struct GamePage {
    id: GameId,
    /// Focused row.
    ix: usize,
    /// Platform the Install row installs for, when chosen.
    platform: Option<InstallPlatform>,
    /// Launch without mods (Play Vanilla) for this game page.
    mods_vanilla: bool,
    /// Whether individual installed mods are expanded inline under `Mods`.
    mods_expanded: bool,
    /// Active info tab in the right preview pane (when the game log is off).
    pane_tab: PagePaneTab,
    /// Locally cached compat, achievements, HLTB, override count, and mods
    /// loaded off the UI thread so `render` never blocks on disk or network I/O.
    extras: page::PageExtras,
    /// Background loader cancelled automatically when the page closes or switches.
    _load_task: Option<Task<()>>,
}

/// What covers the screen above the tabs and pages.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Overlay {
    Menu {
        ix: usize,
    },
    /// "Uninstall “…”?" with Cancel (0) or Uninstall (1) focused.
    Uninstall {
        id: GameId,
        choice: usize,
    },
    /// "Delete the theme “…”?" over the editor, the same way.
    DeleteTheme {
        id: String,
        choice: usize,
    },
    /// "Power off this computer?" and the like, the same way.
    Power {
        action: irori_services::PowerAction,
        choice: usize,
    },
}

/// Where Home's focus is for single-strip layouts (`Cinema`, `Spotlight`,
/// `Carousel`): on the games strip, or on the horizontal shelf/collection bar
/// above it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum HomeFocus {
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
    key: Option<(u64, usize, LibraryFilter)>,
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
    focus: FocusHandle,
    /// The theme and layout in use, the user's themes and the editor.
    look: Look,
    tab: Tab,
    page: Option<GamePage>,
    /// Pages show the game's log in place of its details (Show log).
    show_log: bool,
    log: Option<log::LogPanel>,
    /// The page's game settings, open over it.
    settings: Option<settings::SettingsPanel>,
    log_filter: log::LogFilter,
    overlay: Option<Overlay>,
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
    switching_output: bool,
    image_cache: Entity<LruImageCache>,
    /// The game whose art is behind everything, the one it replaced (fading
    /// out), and a counter that restarts the crossfade.
    hero: Option<Arc<GameInfo>>,
    hero_prev: Option<Arc<GameInfo>>,
    hero_gen: u64,
    hero_task: Option<Task<()>>,
    _clock_task: Task<()>,
    /// The idle screen and its timer.
    idle: idle::Idle,
    /// First-run controller welcome flow, shown until completed or skipped.
    welcome: Option<welcome::WelcomeState>,
    /// Focused action on the controller-navigable empty state.
    empty_ix: usize,
    /// Addable ROM folders discovered off the UI thread for Welcome / Empty.
    found_roms: Vec<std::path::PathBuf>,
    /// Whether adding discovered ROM folders is currently running.
    adding_roms: bool,
    language: irori_ui::i18n::LanguageStamp,
    _editor_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

/// A library revision and the user data it was read with, by identity.
type ShowKey = (u64, usize);

/// Where the focus is and what is open, for the navigation sounds.
type NavKey = (
    Tab,
    Option<(GameId, usize, PagePaneTab)>,
    (bool, bool, bool, bool),
    Option<Overlay>,
    Option<welcome::WelcomeState>,
    usize,
    FocusGrid,
    HomeFocus,
    LibraryFocus,
    usize,
);

/// The sound an input makes: a move or a tab change only when it moved
/// something (a direction at an edge is silent), opening and playing always,
/// closing when something closed. The theme editor's rows aren't followed,
/// so its directions always sound.
fn nav_cue(input: GamepadInput, changed: bool, editing: bool) -> Option<crate::nav_sound::Cue> {
    use crate::nav_sound::Cue;
    match input {
        GamepadInput::Confirm | GamepadInput::Alt => Some(Cue::Confirm),
        GamepadInput::Search | GamepadInput::Menu if changed => Some(Cue::Confirm),
        GamepadInput::Back if changed => Some(Cue::Back),
        GamepadInput::PrevPage | GamepadInput::NextPage if changed => Some(Cue::Tab),
        input if input.is_directional() && (changed || editing) => Some(Cue::Move),
        _ => None,
    }
}

/// The current time in the interface language's usual clock format.
fn clock_text() -> SharedString {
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
                irori_ui::theme::set_zoom(Some(ui.big_picture_zoom()), cx);
                this.look.follow_settings(&ui);
                this.refresh_page_overrides(cx);
                this.refresh(cx);
                this.schedule_idle(cx);
                cx.notify();
            }),
            cx.observe(&m.statuses, |_, _, cx| cx.notify()),
            cx.observe(&m.downloads, |_, _, cx| cx.notify()),
            cx.observe(&art_store(cx), |_, _, cx| cx.notify()),
            cx.observe_global::<crate::ShowGame>(|this, cx| this.show_requested_game(cx)),
            cx.on_focus_lost(window, |this, window, cx| {
                let naming = this.look.editor.as_ref().is_some_and(|e| e.naming);
                if !this.library.searching
                    && !this.home_search.searching
                    && !naming
                    && this.settings.is_none()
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

        // Big Picture's own interface size, for TVs, while it shows.
        irori_ui::theme::set_zoom(Some(m.settings.read(cx).app.ui.big_picture_zoom()), cx);
        cx.on_release(|_, cx| irori_ui::theme::set_zoom(None, cx))
            .detach();

        // Fullscreen unless the user keeps Big Picture in the window; only a
        // state Big Picture changed is put back.
        let restore_fullscreen = window.is_fullscreen();
        if !restore_fullscreen && m.settings.read(cx).app.ui.big_picture_fullscreen {
            window.toggle_fullscreen();
            cx.on_release_in(window, move |_, window, _| {
                if window.is_fullscreen() != restore_fullscreen {
                    window.toggle_fullscreen();
                }
            })
            .detach();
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
        let mut this = Self {
            focus,
            look,
            tab: Tab::Home,
            page: None,
            show_log: false,
            log: None,
            settings: None,
            log_filter,
            overlay: None,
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
            image_cache: LruImageCache::new(IMAGE_CACHE, cx),
            hero: None,
            hero_prev: None,
            hero_gen: 0,
            hero_task: None,
            _clock_task: clock_task,
            idle: idle::Idle::new(),
            welcome: welcome::should_show_welcome().then(welcome::WelcomeState::default),
            empty_ix: 0,
            found_roms: Vec::new(),
            adding_roms: false,
            language: irori_ui::i18n::LanguageStamp::new(),
            _editor_subscription: None,
            _subscriptions: subscriptions,
        };
        if this.welcome.is_some() || m.library.read(cx).snapshot.games.is_empty() {
            this.probe_rom_folders(window, cx);
        }
        this.load_user_themes(window, cx);
        this.refresh_power(cx);
        this.refresh_outputs(cx);
        this.refresh(cx);
        this.show_requested_game(cx);
        this.hero = this.focused_game().cloned();
        this.schedule_idle(cx);
        this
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
    pub fn focused_game(&self) -> Option<&Arc<GameInfo>> {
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
    fn find_game(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        self.rows
            .iter()
            .flat_map(|r| r.games.iter())
            .chain(self.library.games.iter())
            .find(|g| g.id() == *id)
    }

    fn page_game(&self, cx: &App) -> Option<Arc<GameInfo>> {
        let id = &self.page.as_ref()?.id;
        models(cx)
            .library
            .read(cx)
            .snapshot
            .get(id)
            .cloned()
            .or_else(|| self.find_game(id).cloned())
    }

    /// Whether the game page is open.
    pub fn is_page_open(&self) -> bool {
        self.page.is_some()
    }

    /// Whether the quick menu or a confirmation is open.
    pub fn is_overlay_open(&self) -> bool {
        self.overlay.is_some()
    }

    fn lens(&self) -> Vec<usize> {
        (0..self.rows.len())
            .map(|i| self.home_games(i).len())
            .collect()
    }

    fn metrics(&self, window: &Window) -> Metrics {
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

        let options = self.show_options(&snapshot, &user);
        let lib = &mut self.library;
        lib.filter.query = lib.search.read(cx).value().trim().to_string();
        if !options.contains(&lib.filter.show) {
            lib.filter.show = Default::default();
        }
        let key = (snapshot.revision, user_ptr, lib.filter.clone());
        if lib.key.as_ref() != Some(&key) {
            let previous = lib.games.get(lib.ix).map(|g| g.id());
            lib.games = library_games(&snapshot, &user, &lib.filter);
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
    fn show_options(&mut self, snapshot: &LibrarySnapshot, user: &Arc<UserData>) -> Rc<Vec<Show>> {
        let key = (snapshot.revision, Arc::as_ptr(user) as usize);
        if let Some((k, options)) = &self.show_options
            && *k == key
        {
            return options.clone();
        }
        let options = Rc::new(show_options(snapshot, user));
        self.show_options = Some((key, options.clone()));
        self.show_option_computes += 1;
        options
    }

    /// How many times the Show choices were worked out.
    #[cfg(test)]
    pub(crate) fn show_option_computes(&self) -> usize {
        self.show_option_computes
    }

    fn game_state(game: &GameInfo, cx: &App) -> GameState {
        let m = models(cx);
        let id = game.id();
        let lib = m.library.read(cx);
        let statuses = m.statuses.read(cx);
        GameState {
            installed: game.is_installed,
            installable: game.installable,
            playing: statuses.is_playing(&id),
            busy: statuses.kind(&id).filter(|k| k.is_busy()),
            in_queue: m.downloads.read(cx).queue.active.iter().any(|i| i.id == id),
            has_update: lib.has_update(&id),
            favourite: lib.is_favourite(&id),
            hidden: lib.is_hidden(&id),
            external: !id.runner.manages_installs(),
            needs_prepare: false,
        }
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

    fn current_page_rows(&self, game: &GameInfo, cx: &App) -> Vec<PageRow> {
        let state = self.page_state(game, cx);
        let (mods_count, mods_expanded) = self.page_mods_state();
        page_rows(
            state,
            install_platforms(game).len(),
            self.show_log,
            mods_count,
            mods_expanded,
        )
    }

    // ---- input ---------------------------------------------------------

    /// What a navigation sound follows: where the focus is and what is
    /// open.
    fn nav_key(&self) -> NavKey {
        (
            self.tab,
            self.page.as_ref().map(|p| (p.id.clone(), p.ix, p.pane_tab)),
            (
                self.show_log,
                self.settings.is_some(),
                self.look.editor.is_some(),
                self.active_osk().is_some(),
            ),
            self.overlay.clone(),
            self.welcome,
            self.empty_ix,
            self.grid.clone(),
            self.home_focus,
            self.library.focus,
            self.library.ix,
        )
    }

    fn on_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        // An input that wakes Big Picture from the idle screen does nothing
        // else.
        if self.note_input(cx) {
            return;
        }
        self.last_input_source = gamepad::last_input_source();
        let before = self.nav_key();
        let editing = self.look.editor.is_some() || self.library.osk.is_some();
        self.route_input(input, window, cx);
        if let Some(cue) = nav_cue(input, before != self.nav_key(), editing) {
            crate::nav_sound::play(cue, cx);
        }
    }

    fn route_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        if input == GamepadInput::Guide {
            self.overlay = None;
            crate::exit_big_picture(cx);
            return;
        }
        if self.welcome.is_some() {
            self.welcome_input(input, window, cx);
        } else if self.settings.is_some() {
            // The settings have the keyboard; an input reaching the root
            // (after a click on the top bar) goes back to them.
            if input == GamepadInput::Back {
                self.close_settings(window, cx);
            } else {
                self.focus_settings(window, cx);
            }
        } else if let Some(overlay) = self.overlay.clone() {
            self.overlay_input(overlay, input, window, cx);
        } else if self.look.editor.is_some() {
            self.editor_input(input, window, cx);
        } else if self.active_osk().is_some() {
            self.osk_input(input, window, cx);
        } else if input == GamepadInput::Menu {
            self.open_menu(cx);
        } else if models(cx).library.read(cx).snapshot.games.is_empty() {
            self.empty_input(input, window, cx);
        } else if self.page.is_some() {
            self.page_input(input, window, cx);
        } else if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            let ix = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0);
            let len = Tab::ALL.len();
            let next = if input == GamepadInput::NextPage {
                (ix + 1) % len
            } else {
                (ix + len - 1) % len
            };
            self.set_tab(Tab::ALL[next], cx);
        } else {
            match self.tab {
                Tab::Home => self.home_input(input, window, cx),
                Tab::Library => self.library_input(input, window, cx),
            }
        }
    }

    /// Open the quick menu, asking again what the system allows and which
    /// sound outputs there are.
    fn open_menu(&mut self, cx: &mut Context<Self>) {
        self.overlay = Some(Overlay::Menu { ix: 0 });
        self.refresh_power(cx);
        self.refresh_outputs(cx);
        cx.notify();
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.home_focus = HomeFocus::Games;
            self.library.osk = None;
            self.reset_home_search_state();
            self.after_focus_change(cx);
        }
    }

    fn home_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        if input == GamepadInput::Search {
            self.open_home_search(window, cx);
            return;
        }
        let layout = self.look.layout();
        if uses_shelf_rail(layout) {
            match self.home_focus {
                HomeFocus::ShelfBar => {
                    match input {
                        GamepadInput::Left => {
                            self.clear_home_search(window, cx);
                            let lens = self.lens();
                            if self.grid.apply(crate::grid::GridMove::Up, &lens) {
                                self.after_focus_change(cx);
                            }
                        }
                        GamepadInput::Right => {
                            self.clear_home_search(window, cx);
                            let lens = self.lens();
                            if self.grid.apply(crate::grid::GridMove::Down, &lens) {
                                self.after_focus_change(cx);
                            }
                        }
                        GamepadInput::Down | GamepadInput::Confirm | GamepadInput::Back => {
                            self.home_focus = HomeFocus::Games;
                            cx.notify();
                        }
                        _ => {}
                    }
                    return;
                }
                HomeFocus::Games => match input {
                    GamepadInput::Up => {
                        if self.rows.len() > 1 {
                            self.home_focus = HomeFocus::ShelfBar;
                            cx.notify();
                        }
                        return;
                    }
                    GamepadInput::Down => return,
                    _ => {}
                },
            }
        }

        let dir = match input {
            GamepadInput::Up => Dir::Up,
            GamepadInput::Down => Dir::Down,
            GamepadInput::Left => Dir::Left,
            GamepadInput::Right => Dir::Right,
            GamepadInput::Confirm => {
                if let Some(id) = self.tab_game().map(|g| g.id()) {
                    self.open_page(id, cx);
                }
                return;
            }
            GamepadInput::Alt => {
                self.quick_action(window, cx);
                return;
            }
            GamepadInput::Back => {
                if !self.home_search.query.is_empty() || self.home_search.row_id.is_some() {
                    self.clear_home_search(window, cx);
                } else {
                    crate::exit_big_picture(cx);
                }
                return;
            }
            _ => return,
        };
        let prev_row = self.home_focused().map(|(r, _)| r);
        let lens = self.lens();
        let moved = if layout == HomeLayout::Wall {
            let cols = self.metrics(window).wall().cols;
            match self
                .grid
                .focused(&lens)
                .and_then(|focus| wall_step(&lens, cols, focus, dir))
            {
                Some((row, col)) => {
                    self.grid.set(row, col, &lens);
                    true
                }
                None => false,
            }
        } else {
            self.grid.apply(grid_move(layout, dir), &lens)
        };
        if moved {
            if self.grid.focused(&lens).map(|(r, _)| r) != prev_row {
                self.clear_home_search(window, cx);
            }
            self.after_focus_change(cx);
        }
    }

    fn library_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        if input == GamepadInput::Search {
            let from_controller = self.last_input_source == gamepad::InputSource::Controller;
            self.activate_chip(Chip::Search, from_controller, window, cx);
            return;
        }
        let len = self.library.games.len();
        match self.library.focus {
            LibraryFocus::Chips(chip) => match input {
                GamepadInput::Left => {
                    self.set_library_focus(LibraryFocus::Chips(chip.saturating_sub(1)), cx)
                }
                GamepadInput::Right => self.set_library_focus(
                    LibraryFocus::Chips((chip + 1).min(Chip::ALL.len() - 1)),
                    cx,
                ),
                GamepadInput::Down if len > 0 => self.set_library_focus(LibraryFocus::Grid, cx),
                GamepadInput::Confirm | GamepadInput::Alt => {
                    let from_controller =
                        self.last_input_source == gamepad::InputSource::Controller;
                    self.activate_chip(
                        Chip::ALL[chip.min(Chip::ALL.len() - 1)],
                        from_controller,
                        window,
                        cx,
                    )
                }
                GamepadInput::Back if len > 0 => self.set_library_focus(LibraryFocus::Grid, cx),
                GamepadInput::Back => self.set_tab(Tab::Home, cx),
                _ => {}
            },
            LibraryFocus::Grid => {
                let cols = self.metrics(window).grid_cols;
                let step = match input {
                    GamepadInput::Up => GridStep::Up,
                    GamepadInput::Down => GridStep::Down,
                    GamepadInput::Left => GridStep::Left,
                    GamepadInput::Right => GridStep::Right,
                    GamepadInput::Confirm => {
                        if let Some(id) = self.tab_game().map(|g| g.id()) {
                            self.open_page(id, cx);
                        }
                        return;
                    }
                    GamepadInput::Alt => {
                        self.quick_action(window, cx);
                        return;
                    }
                    GamepadInput::Back => {
                        self.set_tab(Tab::Home, cx);
                        return;
                    }
                    _ => return,
                };
                match grid_step(self.library.ix, len, cols, step) {
                    Some(ix) => {
                        self.library.ix = ix;
                        self.after_focus_change(cx);
                    }
                    None if step == GridStep::Up || len == 0 => {
                        self.set_library_focus(LibraryFocus::Chips(0), cx)
                    }
                    None => {}
                }
            }
        }
    }

    fn set_library_focus(&mut self, focus: LibraryFocus, cx: &mut Context<Self>) {
        if self.library.games.is_empty() && focus == LibraryFocus::Grid {
            return;
        }
        self.library.focus = focus;
        cx.notify();
    }

    /// Confirm on a chip: the next value of Show, Sort or Install, or search
    /// (on-screen virtual keyboard when activated from a controller, else the
    /// native keyboard search field).
    fn activate_chip(
        &mut self,
        chip: Chip,
        from_controller: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.focus =
            LibraryFocus::Chips(Chip::ALL.iter().position(|c| *c == chip).unwrap_or(0));
        match chip {
            Chip::Show => {
                let (snapshot, user) = {
                    let lib = models(cx).library.read(cx);
                    (lib.snapshot.clone(), lib.user.clone())
                };
                let options = self.show_options(&snapshot, &user);
                let filter = &mut self.library.filter;
                filter.show = cycle(&options, filter.show);
            }
            Chip::Sort => {
                let filter = &mut self.library.filter;
                filter.sort = cycle(&crate::model::Sort::ALL, filter.sort)
            }
            Chip::Status => {
                let filter = &mut self.library.filter;
                filter.status = cycle(&StatusFilter::ALL, filter.status)
            }
            Chip::Search => {
                if from_controller {
                    self.open_osk(cx);
                } else {
                    self.library.osk = None;
                    self.library.searching = true;
                    self.library.search.update(cx, |s, cx| s.focus(window, cx));
                }
            }
        }
        // `refresh` keeps the focused game when the new list still has it.
        self.refresh(cx);
        self.after_focus_change(cx);
    }

    /// Leave the search field for the grid (or the chips when nothing
    /// matches).
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.searching {
            return;
        }
        self.library.searching = false;
        self.focus.focus(window, cx);
        self.library.focus = if self.library.games.is_empty() {
            LibraryFocus::Chips(Chip::ALL.len() - 1)
        } else {
            LibraryFocus::Grid
        };
        cx.notify();
    }

    fn page_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.page_game(cx) else {
            self.page = None;
            cx.notify();
            return;
        };
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            if self.log.is_some() {
                // The shoulders (Page Up and Down) page through the log.
                self.scroll_log_page(input == GamepadInput::NextPage, cx);
            } else if let Some(page) = &mut self.page {
                let step = if input == GamepadInput::NextPage {
                    1
                } else {
                    -1
                };
                page.pane_tab = page.pane_tab.step(step);
                cx.notify();
            }
            return;
        }
        let state = self.page_state(&game, cx);
        let rows = self.current_page_rows(&game, cx);
        let Some(page) = &mut self.page else {
            return;
        };
        let ix = page.ix.min(rows.len().saturating_sub(1));
        match input {
            GamepadInput::Up => page.ix = ix.saturating_sub(1),
            GamepadInput::Down => page.ix = (ix + 1).min(rows.len().saturating_sub(1)),
            GamepadInput::Left | GamepadInput::Right => {
                let forward = input == GamepadInput::Right;
                if let Some(row) = rows.get(ix).copied().filter(|r| r.has_value()) {
                    self.change_value(row, &game, forward, cx);
                }
            }
            GamepadInput::Confirm => {
                if let Some(row) = rows.get(ix).copied() {
                    self.activate_row(row, game, window, cx);
                }
            }
            GamepadInput::Alt => {
                let main = main_action(state);
                self.activate_action(main, game, window, cx);
            }
            GamepadInput::Back => self.page = None,
            _ => {}
        }
        self.after_focus_change(cx);
    }

    fn open_page(&mut self, id: GameId, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let defaults = models(cx).settings.read(cx).app.game.clone();
        let initial_extras = page::PageExtras {
            compat: None,
            achievements: None,
            hltb_main_hours: b.hltb_times().hours.get(&id.key()).copied(),
            overrides_count: b
                .settings
                .cached_overrides(&id)
                .map(|o| page::count_effective_overrides(&defaults, &o)),
            mods: Default::default(),
            needs_prepare: false,
            matched_bundled: Vec::new(),
        };
        let game = models(cx)
            .library
            .read(cx)
            .snapshot
            .get(&id)
            .cloned()
            .or_else(|| self.find_game(&id).cloned());
        let load_task = Self::load_page_extras(id.clone(), game.clone(), cx);
        self.page = Some(GamePage {
            id,
            ix: 0,
            platform: None,
            mods_vanilla: false,
            mods_expanded: false,
            pane_tab: PagePaneTab::Overview,
            extras: initial_extras,
            _load_task: Some(load_task),
        });
        if let Some(game) = game
            && self.hero.as_ref().map(|h| h.id()) != Some(game.id())
        {
            self.hero_task = None;
            self.hero_prev = self.hero.take();
            self.hero = Some(game);
            self.hero_gen += 1;
        }
        self.after_focus_change(cx);
    }

    fn set_pane_tab(&mut self, tab: PagePaneTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.page {
            page.pane_tab = tab;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn refresh_page_overrides(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.page else { return };
        if let Some(overrides) = irori_ui::backend(cx).settings.cached_overrides(&page.id) {
            let defaults = models(cx).settings.read(cx).app.game.clone();
            page.extras.overrides_count =
                Some(page::count_effective_overrides(&defaults, &overrides));
        }
    }

    /// Load locally cached compat, achievements, HLTB, and per-game settings
    /// overrides off the UI thread (zero network calls).
    fn load_page_extras(
        id: GameId,
        game: Option<Arc<GameInfo>>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let b = irori_ui::backend(cx);
        let defaults = models(cx).settings.read(cx).app.game.clone();
        let (key, read_id) = (id.key(), id.clone());
        let read_task = irori_ui::run(cx, async move {
            let compat = match game.as_ref() {
                Some(g) => b
                    .cached_compat(g)
                    .await
                    .flatten()
                    .map(|c| page::CachedCompat {
                        protondb: c
                            .protondb
                            .map(|t| t.label())
                            .filter(|l| !matches!(*l, "Pending" | "Unknown")),
                        steam_deck: c.steam_deck.map(|d| d.label()).filter(|l| *l != "Unknown"),
                    }),
                None => None,
            };
            let achievements = b.achievement_index().await.games.get(&key).cloned();
            let b_set = b.clone();
            let mods_id = read_id.clone();
            let prep_id = read_id.clone();
            let overrides_count = b
                .spawn_blocking(move || b_set.settings.overrides(&read_id))
                .await
                .ok()
                .map(|o| page::count_effective_overrides(&defaults, &o));
            let b_mods = b.clone();
            let mods = b
                .spawn_blocking(move || b_mods.game_mods_summary(&mods_id))
                .await
                .unwrap_or_default();
            let offer = b.first_launch_offer(&prep_id).await;
            let needs_prepare = offer.should_prompt;
            let matched_bundled = offer
                .matched_bundled
                .into_iter()
                .map(|r| r.rel_path)
                .collect();
            let hltb_main_hours = b.hltb_times().hours.get(&key).copied();
            Ok(page::PageExtras {
                compat,
                achievements,
                hltb_main_hours,
                overrides_count,
                mods,
                needs_prepare,
                matched_bundled,
            })
        });
        cx.spawn(async move |this, cx| {
            if let Ok(extras) = read_task.await {
                let _ = this.update(cx, |this, cx| {
                    let prev_row = this.page.as_ref().and_then(|page| {
                        (page.id == id && page.ix > 0).then(|| {
                            this.page_game(cx)
                                .and_then(|g| this.current_page_rows(&g, cx).get(page.ix).copied())
                        })?
                    });
                    if let Some(page) = &mut this.page
                        && page.id == id
                    {
                        page.extras = extras;
                        let new_ix = prev_row.and_then(|prev| {
                            let game = this.page_game(cx)?;
                            this.current_page_rows(&game, cx)
                                .iter()
                                .position(|r| *r == prev)
                        });
                        if let Some(ix) = new_ix
                            && let Some(page) = &mut this.page
                        {
                            page.ix = ix;
                        }
                        cx.notify();
                    }
                });
            }
        })
    }

    /// Alt on a cover: the focused game's main command without opening its
    /// page (see [`Self::cover_command`]).
    fn quick_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = self.tab_game().cloned() {
            self.cover_command(game, window, cx);
        }
    }

    pub(super) fn page_mods_state(&self) -> (usize, bool) {
        self.page
            .as_ref()
            .map(|p| {
                let count = p.extras.mods.items.len();
                (count, p.mods_expanded && count > 1)
            })
            .unwrap_or((0, false))
    }

    /// Play, or install with defaults, as [`cover_action`] allows; anything
    /// else opens the page.
    fn cover_command(&mut self, game: Arc<GameInfo>, window: &mut Window, cx: &mut Context<Self>) {
        match cover_action(Self::game_state(&game, cx)) {
            Some(action) => self.run_game_action(action, game, None, false, window, cx),
            None => self.open_page(game.id(), cx),
        }
    }

    fn overlay_input(
        &mut self,
        overlay: Overlay,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match overlay {
            Overlay::Power { action, choice } => match input {
                GamepadInput::Up
                | GamepadInput::Down
                | GamepadInput::Left
                | GamepadInput::Right => {
                    self.overlay = Some(Overlay::Power {
                        action,
                        choice: 1 - choice.min(1),
                    });
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if choice == 1 {
                        // The question stays, busy, until the games stopped.
                        self.power(action, window, cx);
                    } else {
                        self.overlay = None;
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
                _ => {}
            },
            Overlay::DeleteTheme { id, choice } => match input {
                GamepadInput::Up
                | GamepadInput::Down
                | GamepadInput::Left
                | GamepadInput::Right => {
                    self.overlay = Some(Overlay::DeleteTheme {
                        id,
                        choice: 1 - choice.min(1),
                    });
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    self.overlay = None;
                    if choice == 1 {
                        self.delete_theme(id, window, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
                _ => {}
            },
            Overlay::Uninstall { id, choice } => match input {
                GamepadInput::Up
                | GamepadInput::Down
                | GamepadInput::Left
                | GamepadInput::Right => {
                    self.overlay = Some(Overlay::Uninstall {
                        id,
                        choice: 1 - choice.min(1),
                    });
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    self.overlay = None;
                    if choice == 1 {
                        self.uninstall(id, window, cx);
                    }
                }
                GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
                _ => {}
            },
            Overlay::Menu { ix } => {
                let items = self.menu(cx);
                let last = items.len().saturating_sub(1);
                match input {
                    GamepadInput::Up => {
                        self.overlay = Some(Overlay::Menu {
                            ix: ix.saturating_sub(1),
                        })
                    }
                    GamepadInput::Down => {
                        self.overlay = Some(Overlay::Menu {
                            ix: (ix + 1).min(last),
                        })
                    }
                    GamepadInput::Confirm | GamepadInput::Alt => {
                        if let Some(item) = items.get(ix) {
                            self.activate_menu_item(*item, window, cx);
                        }
                    }
                    GamepadInput::Left | GamepadInput::Right
                        if items.get(ix) == Some(&crate::model::MenuItem::SoundOutput) =>
                    {
                        let step = if input == GamepadInput::Right { 1 } else { -1 };
                        self.switch_output(step, window, cx);
                    }
                    GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    /// Activate a row of the game page (Enter or a click).
    fn activate_row(
        &mut self,
        row: PageRow,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            PageRow::Action(action) => self.activate_action(action, game, window, cx),
            PageRow::Mods => {
                let expandable = self
                    .page
                    .as_ref()
                    .is_some_and(|p| p.extras.mods.items.len() > 1);
                if expandable {
                    if let Some(page) = &mut self.page {
                        page.mods_expanded = !page.mods_expanded;
                    }
                    cx.notify();
                } else {
                    self.change_value(PageRow::Mods, &game, true, cx);
                }
            }
            PageRow::Platform
            | PageRow::ModItem(_)
            | PageRow::Favourite
            | PageRow::Log
            | PageRow::LogErrors
            | PageRow::Hidden => self.change_value(row, &game, true, cx),
            PageRow::LogFilter => self.open_log_filter(window, cx),
            PageRow::Settings => self.open_game_settings(game.id(), window, cx),
        }
    }

    fn activate_action(
        &mut self,
        action: GameAction,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = Self::game_state(&game, cx);
        if let Some(reason) = disabled_reason(action, state) {
            use gpui_kit::component::WindowExt as _;
            use gpui_kit::component::notification::Notification;
            window.push_notification(Notification::warning(reason).title(game.title.clone()), cx);
            return;
        }
        if action == GameAction::Uninstall {
            self.overlay = Some(Overlay::Uninstall {
                id: game.id(),
                choice: 0,
            });
            cx.notify();
            return;
        }
        let page_for_game = self.page.as_ref().filter(|p| p.id == game.id());
        let platform = page_for_game.and_then(|p| p.platform);
        let vanilla = page_for_game.is_some_and(|p| p.mods_vanilla);
        self.run_game_action(action, game, platform, vanilla, window, cx);
    }

    /// Left/Right (or Enter) on a row with a value.
    pub(super) fn change_value(
        &mut self,
        row: PageRow,
        game: &Arc<GameInfo>,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let state = Self::game_state(game, cx);
        match row {
            PageRow::Favourite => self.set_favourite(game.id(), !state.favourite, cx),
            PageRow::Hidden => self.set_hidden(game.id(), !state.hidden, cx),
            PageRow::Log => self.show_log = !self.show_log,
            PageRow::LogErrors => self.log_filter.errors_only = !self.log_filter.errors_only,
            PageRow::ModItem(mod_ix) => {
                let toggle_req: Option<(GameId, String, bool)> = {
                    let Some(page) = &mut self.page else {
                        return;
                    };
                    let Some(item) = page.extras.mods.items.get_mut(mod_ix) else {
                        return;
                    };
                    item.enabled = !item.enabled;
                    let next_enabled = item.enabled;
                    let mod_id = item.id.clone();
                    page.extras.mods.enabled_mods =
                        page.extras.mods.items.iter().filter(|m| m.enabled).count();
                    if next_enabled {
                        page.mods_vanilla = false;
                    }
                    Some((page.id.clone(), mod_id, next_enabled))
                };
                if let Some((id, mod_id, next_enabled)) = toggle_req {
                    let b = irori_ui::backend(cx);
                    let target_id = id.clone();
                    let task = irori_ui::run(cx, async move {
                        let res = b.set_mod_enabled(&target_id, &mod_id, next_enabled).await;
                        let b_mods = b.clone();
                        let summary_id = target_id.clone();
                        let summary = b
                            .spawn_blocking(move || b_mods.game_mods_summary(&summary_id))
                            .await
                            .unwrap_or_default();
                        res.map(|()| summary)
                    });
                    cx.spawn(async move |this, cx| {
                        let res = task.await;
                        if let Ok(summary) = res {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(page) = &mut this.page
                                    && page.id == id
                                {
                                    page.extras.mods = summary;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
            }
            PageRow::Mods => {
                let switch_to: Option<(GameId, String)> = {
                    let Some(page) = &mut self.page else {
                        return;
                    };
                    let profiles = &page.extras.mods.profiles;
                    if profiles.len() <= 1 {
                        page.mods_vanilla = !page.mods_vanilla;
                        None
                    } else {
                        // Cycle through [profile_0, ..., profile_n-1, Vanilla].
                        let slots = profiles.len() + 1;
                        let current = if page.mods_vanilla {
                            profiles.len()
                        } else {
                            profiles
                                .iter()
                                .position(|(id, _)| id == &page.extras.mods.active_profile_id)
                                .unwrap_or(0)
                        };
                        let next = if forward {
                            (current + 1) % slots
                        } else {
                            (current + slots - 1) % slots
                        };
                        if next == profiles.len() {
                            page.mods_vanilla = true;
                            None
                        } else {
                            let target_id = profiles[next].0.clone();
                            page.mods_vanilla = false;
                            page.extras.mods.active_profile_id = target_id.clone();
                            Some((page.id.clone(), target_id))
                        }
                    }
                };
                if let Some((id, profile_id)) = switch_to {
                    let b = irori_ui::backend(cx);
                    let switch_id = id.clone();
                    let task = irori_ui::run(cx, async move {
                        b.switch_mod_profile(&switch_id, profile_id).await?;
                        let b_mods = b.clone();
                        let summary_id = switch_id.clone();
                        Ok(
                            b.spawn_blocking(move || b_mods.game_mods_summary(&summary_id))
                                .await
                                .unwrap_or_default(),
                        )
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(summary) = task.await {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(page) = &mut this.page
                                    && page.id == id
                                {
                                    page.extras.mods = summary;
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
            }
            PageRow::Platform => {
                let platforms = install_platforms(game);
                let Some(page) = &mut self.page else {
                    return;
                };
                let current = page
                    .platform
                    .unwrap_or_else(|| crate::model::default_platform(game));
                let ix = platforms.iter().position(|p| *p == current).unwrap_or(0);
                let len = platforms.len().max(1);
                let next = if forward {
                    (ix + 1) % len
                } else {
                    (ix + len - 1) % len
                };
                page.platform = platforms.get(next).copied();
            }
            _ => {}
        }
        cx.notify();
    }

    fn after_focus_change(&mut self, cx: &mut Context<Self>) {
        self.schedule_hero(cx);
        cx.notify();
    }

    /// Follow the focus with the backdrop once it rests (see [`HERO_DELAY`]).
    fn schedule_hero(&mut self, cx: &mut Context<Self>) {
        let target = self.focused_game().map(|g| g.id());
        if self.hero.as_ref().map(|g| g.id()) == target {
            self.hero_task = None;
            return;
        }
        self.hero_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HERO_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                let next = this.focused_game().cloned();
                this.hero_prev = this.hero.take();
                this.hero = next;
                this.hero_gen += 1;
                cx.notify();
            });
        }));
    }

    /// Wheel or touchpad travel, turned into the moves the controller
    /// makes (see [`crate::layout::wheel`]), so the view scrolls by the
    /// spring that follows the focus and never past an end. On a game's
    /// page and in the quick menu it moves through their rows (vertical
    /// only: sideways there would change a row's value).
    fn on_wheel(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.look.editor.is_some() || self.settings.is_some() {
            return;
        }
        let view = if self.page.is_some() || self.overlay.is_some() {
            WheelView::Rows
        } else {
            match self.tab {
                Tab::Home => WheelView::Home(self.look.layout()),
                Tab::Library => WheelView::Grid,
            }
        };
        let delta = event.delta.pixel_delta(window.line_height());
        for dir in self
            .wheel
            .feed(view, f32::from(delta.x), f32::from(delta.y))
        {
            if view == WheelView::Grid && self.library.focus != LibraryFocus::Grid {
                break;
            }
            let input = match dir {
                Dir::Up => GamepadInput::Up,
                Dir::Down => GamepadInput::Down,
                Dir::Left => GamepadInput::Left,
                Dir::Right => GamepadInput::Right,
            };
            self.on_input(input, window, cx);
        }
    }
}

impl Focusable for BigPictureView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BigPictureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        if self
            .settings
            .as_ref()
            .is_some_and(|s| self.page.as_ref().is_none_or(|p| p.id != s.id))
        {
            // The page under them closed (its game went away).
            self.settings = None;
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
            irori_ui::motion::rise_in(
                SharedString::from(format!("bp-tab-{:?}-{}", self.tab, self.look.layout().id())),
                div().size_full().child(tab),
                12.,
            )
        };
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
                    .on_action(cx.listener(|this, _: &gamepad::NextPage, w, cx| {
                        this.on_input(GamepadInput::NextPage, w, cx)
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
                    .child(self.render_backdrop(c, window, cx))
                    .child(
                        v_flex()
                            .absolute()
                            .inset_0()
                            .size_full()
                            .child(self.render_top_bar(c, metrics, cx))
                            .child(div().flex_1().min_h_0().w_full().child(content))
                            .child(self.render_hints(c, metrics, cx)),
                    )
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
            .when_some(self.render_settings(c, metrics, cx), |d, settings| {
                d.child(settings)
            })
            .when_some(self.render_idle(c, cx), |d, idle| d.child(idle))
    }
}
