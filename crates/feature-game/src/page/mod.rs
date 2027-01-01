//! The game page (`Route::Game`), over the game's art blurred across the
//! whole page: the title and a details line, then three columns: the cover
//! with the primary action, tools, rating and quick facts; the screenshots,
//! tabs, play history and related games; and the details table. Narrower
//! pages fold the details under the play history, then stack everything. A
//! slim bar keeps the primary action in reach once it scrolls away.
//!
//! The library shows the same page without leaving the library
//! ([`GamePage::embedded`]): whole beside its Focus view's covers, or as a
//! summary in the grid's drawer (`drawer`).

mod about_card;
mod achievements;
mod age_rating;
pub(crate) mod compat;
mod copies;
mod details;
mod drawer;
mod ext_slots;
mod extras;
mod focus_body;
mod focus_screenshots;
mod game_modes;
mod hero;
mod info;
mod journal;
mod kpi;
mod left_off;
mod menu;
mod news;
mod overlay;
pub(crate) mod pc_check;
mod prepare_strip;
mod reception;
mod related;
mod sandbox;
mod screenshots;
mod timeline;
mod trailer;
mod ui;

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window, canvas, div, px,
    rems,
};
use irori_core::{Achievement, ExtraInfo, GameId, GameInfo, LaunchOption};
use irori_services::LaunchParams;
use irori_ui::art::{GAME_PAGE_IMAGE_BUDGET_BYTES, LruImageCache, art_store};
use irori_ui::components::{
    ArtBackdrop, BackdropInk, EmptyState, hero_seam_fade, prefetch_hero_art,
};
use irori_ui::hooks::GamePanel;
use irori_ui::i18n::t;
use irori_ui::pack_theme::regions::{Block, Header, Page};
use irori_ui::{Route, backend, models, navigate};

use crate::choice::{Choice, ChoiceSelect, choice_select, set_choices};
use crate::hooks::CompatibilityInfo;
use crate::load::Load;
use crate::state::{ActionInputs, PrimaryAction};
use crate::{
    BackToGame, CancelLaunch, NextInfoTab, OpenGameLog, OpenGameSettingsAction, PrevInfoTab,
    RunPrimaryAction, ToggleFavourite, ToggleTrailer, TroubleshootLaunch, ops,
};

mod geometry;
pub(super) use geometry::{
    PAGE_DEFAULT_WIDTH_REM, ULTRAWIDE_REM, main_column_rem, page_pad_x_rem, side_column_rem,
};

pub use achievements::AchievementFilter;
#[cfg(test)]
pub(crate) use menu::{MenuOptions, build_menu};
pub use menu::{game_menu, recent_game_menu};
use overlay::EosOverlayPanel;

/// Key context of the game page; bindings are registered by [`crate::init`].
pub const GAME_PAGE_CONTEXT: &str = "GamePage";

/// Events the shell may react to.
#[derive(Debug, Clone, PartialEq)]
pub enum GamePageEvent {
    /// The game's title became known or changed.
    TitleChanged(SharedString),
    /// Open the metadata editor (`irori_library::open_edit_game_dialog`).
    RequestEdit(GameId),
    /// Open standalone `MetadataFetcher` (`irori_library::open_metadata_fetch_dialog`).
    RequestMetadataFetch(GameId),
    /// Open "Add game" pre-filled from a ROM (`irori_library::open_play_as_pc_game_dialog`).
    RequestPlayAsPcGame(GameId),
    /// Open category assignment (`irori_library::open_categories_dialog`).
    RequestCategories,
    /// A game-mode chip was chosen: show the library's games of that mode
    /// (`irori_library::show_game_mode`).
    ShowGameMode(irori_core::GameMode),
    /// A Steam tag chip was chosen: show the library's games with that tag
    /// (`irori_library::show_tag`).
    ShowTag(SharedString),
    /// A related game was clicked inside Focus mode: select it in-place in
    /// the Focus sidebar (`irori_library::select_focus_game`).
    SelectInFocus(GameId),
}

/// A small uppercase label over the page ("SCREENSHOTS", "DETAILS"), in
/// `color`: the backdrop's or a panel's muted ink.
pub(crate) fn caption(text: impl Into<SharedString>, color: Hsla) -> Div {
    let text: SharedString = text.into();
    div()
        .text_xs()
        .font_bold()
        .text_color(color)
        .child(SharedString::from(text.to_uppercase()))
}

pub(crate) use irori_ui::components::overview::{panel, section_title};

/// Section of the info area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoTab {
    About,
    Achievements,
    Dlc,
    Compatibility,
    Requirements,
    News,
    Changelog,
    Extras,
    Mods,
}

/// Game page for one game. Owns the page's async data; live state (status,
/// queue, library entry) comes from the shared models.
pub struct GamePage {
    /// Game page for one game.
    id: GameId,
    panel: Option<GamePanel>,
    focus: FocusHandle,
    game: Option<Arc<GameInfo>>,
    extra: Load<ExtraInfo>,
    achievements: Load<Arc<Vec<Achievement>>>,
    /// Offline installers and goodies, fetched when the Extras tab opens.
    extras: Load<Arc<Vec<irori_core::ExtraFile>>>,
    /// Steam announcements, fetched lazily when the News tab opens.
    news: Load<Option<irori_services_discover::GameNewsResult>>,
    news_filter: Option<irori_services_discover::NewsKind>,
    news_expanded: HashSet<String>,
    news_show_all: bool,
    news_video: Entity<irori_ui_dialogs::rich_text::NewsVideoHost>,
    achievement_filter: AchievementFilter,
    achievement_rarity: Option<achievements::RarityTier>,
    achievement_sort: achievements::AchievementSort,
    /// The achievements list's search.
    achievement_query: Entity<InputState>,
    /// The journal's search field.
    journal_query: Entity<InputState>,
    achievement_view: achievements::RowsCache,
    /// Hidden achievements the user chose to see.
    achievement_reveal: achievements::Reveal,
    launch_options: Vec<LaunchOption>,
    launch_select: Entity<ChoiceSelect>,
    selected_option: Option<LaunchOption>,
    compat: Load<CompatibilityInfo>,
    ext_slots: ext_slots::ExtSlotsState,
    slot_focus: FocusHandle,
    layout: Option<Page>,
    scene_rem: Option<f32>,
    badge_progress: Option<(usize, Option<usize>)>,
    scene_motion: irori_ui::pack_theme::scenes::motion::layout::LayoutMotion,
    scene_watch: Option<Box<[Subscription; 3]>>,
    header_rem: Option<f32>,
    /// Fast-path ProtonDB + Steam Deck summary from cache or `fetch_compat`.
    compat_generation: u64,
    quick_compat: Option<crate::compat_source::QuickSteamCompat>,
    /// Steam reception (reviews, players now); `Ready(None)` if not on Steam.
    reception: Load<Option<irori_services::steam_reception::SteamReception>>,
    this_pc: Option<irori_extras::pc_check::ThisPc>,
    pc_check: Option<irori_extras::pc_check::PcCheck>,
    steam_link: irori_services::SteamLink,
    extra_rev: u64,
    achievement_rev: u64,
    achievement_request: u64,
    _achievement_interest: irori_services::achievements::AchievementInterest,
    launchbox_ready: bool,
    ra_game_id: Option<u64>,
    overlay: Option<Entity<EosOverlayPanel>>,
    setup: Option<gpui_kit::AnyView>,
    mods: Option<gpui_kit::AnyView>,
    files_available: bool,
    shortcuts_exist: Option<bool>,
    measured_size: Option<u64>,
    /// Games that may be other copies of this one, as of the last library change.
    possible_copies: Vec<Arc<GameInfo>>,
    tab: InfoTab,
    pending_tab: Option<InfoTab>,
    tab_chosen: bool,
    /// Commands in flight, keyed by command name (for loading states).
    pending: HashSet<&'static str>,
    image_cache: Entity<LruImageCache>,
    was_installed: bool,
    was_playing: bool,
    was_preparing: bool,
    /// Pre-computed off the UI thread: whether first-launch preparation is pending.
    needs_prepare: bool,
    bundled_redists: Vec<irori_services::troubleshoot::BundledRedist>,
    bundled_dismissed: bool,
    install_display: prepare_strip::InstallDisplayCache,
    install_display_gen: u64,
    scroll: ScrollHandle,
    /// Where the primary action ends in the scrolled content; past it the sticky bar shows.
    header_height: Rc<Cell<Pixels>>,
    /// Width of the page, measured each frame for responsive layouts.
    page_width: Rc<Cell<Pixels>>,
    /// Bottom edge of "More actions" in window coordinates for dropdown sizing.
    more_anchor_bottom: Rc<Cell<Option<Pixels>>>,
    /// The About card's full description height, as last laid out.
    about_height: Rc<Cell<Option<Pixels>>>,
    /// Whether the About card shows its whole description.
    about_expanded: bool,
    /// Whether the sticky bar showed at the last check.
    sticky: bool,
    /// The whole changelog is shown, not just its latest entries.
    changelog_expanded: bool,
    /// The trailer player, made once the store page names trailers.
    trailer: Option<Entity<irori_ui_dialogs::trailer::TrailerPlayer>>,
    /// Index currently selected in `trailer`.
    trailer_index: usize,
    /// Whether the inline trailer stage is expanded inside Focus's screenshot strip.
    focus_trailer_expanded: bool,
    /// Every Steam tag chip is shown, not just the strongest.
    tags_expanded: bool,
    /// Index of the screenshot open in the viewer.
    viewer: Option<usize>,
    viewer_focus: FocusHandle,
    /// The viewer's filmstrip, scrolled to keep the open screenshot in view.
    viewer_strip: ScrollHandle,
    /// The play history.
    timeline: timeline::TimelineView,
    related: related::RelatedCache,
    /// Text colours over the backdrop, as of the last render.
    ink: BackdropInk,
    /// The game's sandbox setting, read when settings change.
    sandbox: irori_settings_schema::SandboxSettings,
    /// The sandbox card shows what the game can and can't reach.
    sandbox_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GamePageEvent> for GamePage {}

impl Focusable for GamePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

mod lookup;
use lookup::{lookup_game, steam_link_of};
/// Resolve the blurred backdrop art URL for Full Game Page, Drawer, or Focus
/// mode. Full Game Page and Drawer unify on `game.hero_art()` while Focus
/// preserves [`irori_ui::components::library_backdrop_url`].
pub(crate) fn page_backdrop_art(
    panel: Option<GamePanel>,
    game: &GameInfo,
    ui: &irori_settings_schema::settings::UiPrefs,
    cx: &App,
) -> Option<String> {
    if irori_ui::theme::reduce_transparency(cx) {
        return None;
    }
    match panel {
        None => game.hero_art().map(str::to_owned),
        Some(GamePanel::Drawer) => (!ui.library_info_panel_solid)
            .then(|| game.hero_art().map(str::to_owned))
            .flatten(),
        Some(GamePanel::Focus) => (!ui.library_info_panel_solid)
            .then(|| irori_ui::components::library_backdrop_url(ui, Some(game), cx))
            .flatten(),
    }
}

impl GamePage {
    /// Create the page for `id` and start loading its data.
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(id, None, None, window, cx)
    }

    /// The page for `id` inside the library (`GamePanel::Focus` draws no backdrop).
    pub fn embedded(
        id: GameId,
        panel: GamePanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(id, Some(panel), None, window, cx)
    }

    /// Like [`Self::embedded`], reusing a shared bounded [`LruImageCache`] so
    /// switching games in the drawer or Focus view stays warm on repeat views
    /// without duplicating the decoded-image budget.
    pub fn embedded_with_cache(
        id: GameId,
        panel: GamePanel,
        image_cache: Option<Entity<LruImageCache>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(id, Some(panel), image_cache, window, cx)
    }

    fn build(
        id: GameId,
        panel: Option<GamePanel>,
        shared_cache: Option<Entity<LruImageCache>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let m = models(cx).clone();
        let game = lookup_game(&id, cx);
        let launch_select = choice_select(Vec::new(), None, window, cx);
        let make_query = |key: &str, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(t(key)));
            let sub = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            (input, sub)
        };
        let (achievement_query, ach_sub) = make_query("game.achievements.search", window, cx);
        let (journal_query, journal_sub) = make_query("game.journal.search", window, cx);
        let mut subscriptions = vec![
            ach_sub,
            journal_sub,
            cx.observe_in(&m.library, window, |this, _, window, cx| {
                this.on_library_changed(window, cx)
            }),
            cx.observe_in(&m.statuses, window, |this, _, window, cx| {
                this.on_status_changed(window, cx)
            }),
            cx.observe(&m.downloads, |_, _, cx| cx.notify()),
            cx.observe_in(&m.sessions, window, |this, _, window, cx| {
                if this.played_last(cx) {
                    this.load_timeline(window, cx);
                }
            }),
            cx.observe(&m.accounts, |_, _, cx| cx.notify()),
            cx.observe_in(&m.settings, window, |this, _, window, cx| {
                this.sandbox = sandbox::configured(&this.id, cx);
                this.possible_copies = backend(cx).metadata.possible_copies(&this.id);
                this.load_install_state(window, cx);
                this.load_install_display_cache(window, cx);
                this.load_ra_game_id(true, window, cx);
                this.sync_ext_slots(window, cx);
                cx.notify()
            }),
            cx.observe(&art_store(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &launch_select,
                window,
                |this, _, e: &SelectEvent<Vec<Choice>>, _, cx| {
                    let SelectEvent::Confirm(Some(v)) = e else {
                        return;
                    };
                    this.choose_launch_option(v.as_ref(), cx);
                },
            ),
        ];
        if let Some(hints) = irori_ui::controller_hint::model(cx) {
            subscriptions.push(cx.observe(&hints, |_, _, cx| cx.notify()));
        }
        let focus = cx.focus_handle();
        if panel.is_none() {
            window.focus(&focus, cx);
        }
        let was_installed = game.as_ref().is_some_and(|g| g.is_installed);
        let steam_link = steam_link_of(game.as_ref(), cx);
        let extra_rev = m.library.read(cx).extra_revision(&id);
        let interest = backend(cx).watch_achievement_progress(&id);
        let achievement_rev = m.library.read(cx).achievement_revision(&id);
        let launchbox_ready =
            id.runner == irori_core::Runner::Emulation && backend(cx).metadata.launchbox_pc_ready();
        let news_video = cx.new(irori_ui_dialogs::rich_text::NewsVideoHost::new);
        subscriptions.push(cx.observe(&news_video, |_, _, cx| cx.notify()));
        let pending_tab = if panel.is_none() {
            info::take_pending_tab(&id, cx)
        } else {
            None
        };
        let image_cache = shared_cache
            .unwrap_or_else(|| LruImageCache::with_budget(48, GAME_PAGE_IMAGE_BUDGET_BYTES, cx));
        if panel == Some(GamePanel::Drawer) {
            prefetch_hero_art(game.as_ref(), drawer::HERO_WIDTH, &image_cache, cx);
        }
        let install_display = prepare_strip::InstallDisplayCache {
            hidden_detail_rows: crate::detail_rows::effective_hidden(&id, cx),
            ..Default::default()
        };
        let mut this = Self {
            id,
            panel,
            focus,
            game,
            extra: Load::Idle,
            achievements: Load::Idle,
            extras: Load::Idle,
            news: Load::Idle,
            news_filter: None,
            news_expanded: HashSet::new(),
            news_show_all: false,
            news_video,
            achievement_filter: AchievementFilter::All,
            achievement_rarity: None,
            achievement_sort: achievements::AchievementSort::default(),
            achievement_query,
            journal_query,
            achievement_view: achievements::RowsCache::default(),
            achievement_reveal: achievements::Reveal::default(),
            launch_options: Vec::new(),
            launch_select,
            selected_option: None,
            compat: Load::Idle,
            ext_slots: ext_slots::ExtSlotsState::default(),
            slot_focus: cx.focus_handle(),
            layout: None,
            scene_rem: None,
            badge_progress: None,
            scene_motion: Default::default(),
            scene_watch: None,
            header_rem: None,
            quick_compat: None,
            compat_generation: 0,
            reception: Load::Idle,
            this_pc: None,
            pc_check: None,
            steam_link,
            extra_rev,
            achievement_rev,
            achievement_request: 0,
            _achievement_interest: interest,
            launchbox_ready,
            ra_game_id: None,
            overlay: None,
            setup: None,
            mods: None,
            files_available: true,
            shortcuts_exist: None,
            measured_size: None,
            possible_copies: Vec::new(),
            tab: InfoTab::About,
            pending_tab,
            tab_chosen: false,
            pending: HashSet::new(),
            image_cache,
            was_installed,
            was_playing: false,
            was_preparing: false,
            needs_prepare: false,
            bundled_redists: Vec::new(),
            bundled_dismissed: false,
            install_display,
            install_display_gen: 0,
            scroll: ScrollHandle::new(),
            header_height: Rc::new(Cell::new(px(0.))),
            page_width: Rc::new(Cell::new(px(0.))),
            more_anchor_bottom: Rc::new(Cell::new(None)),
            about_height: Rc::new(Cell::new(None)),
            about_expanded: false,
            sticky: false,
            changelog_expanded: false,
            tags_expanded: false,
            viewer: None,
            trailer: None,
            trailer_index: 0,
            focus_trailer_expanded: false,
            viewer_focus: cx.focus_handle(),
            viewer_strip: ScrollHandle::new(),
            timeline: timeline::TimelineView::default(),
            related: related::RelatedCache::default(),
            ink: BackdropInk::of(None, cx),
            sandbox: Default::default(),
            sandbox_open: false,
            _subscriptions: subscriptions,
        };
        this.sandbox = sandbox::configured(&this.id, cx);
        this.was_playing = models(cx).statuses.read(cx).is_playing(&this.id);
        this.load_all(window, cx);
        this
    }

    /// Bottom edge of the "More actions" button last measured during prepaint.
    #[cfg(test)]
    pub(crate) fn more_anchor_bottom(&self) -> Option<Pixels> {
        self.more_anchor_bottom.get()
    }

    /// Width of the page in rem, or `None` before the first layout.
    pub(super) fn page_rem(&self, window: &Window) -> Option<f32> {
        if let Some(rem) = self.scene_rem {
            return Some(rem);
        }
        let width = self.page_width.get();
        (width > px(0.)).then(|| width / window.rem_size() - self.header_rem.unwrap_or_default())
    }

    /// Whether the header has scrolled far enough for the sticky bar.
    fn sticky_wanted(&self) -> bool {
        let header_height = self.header_height.get();
        header_height > px(0.) && -self.scroll.offset().y > header_height - px(48.)
    }

    /// The game shown.
    pub fn game_id(&self) -> &GameId {
        &self.id
    }

    /// Current title (override applied), if the game is known.
    pub fn title(&self) -> Option<SharedString> {
        self.game.as_ref().map(|g| g.title.clone().into())
    }

    /// The launch option Play uses.
    pub fn selected_launch_option(&self) -> Option<&LaunchOption> {
        self.selected_option.as_ref()
    }

    fn load_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        cx.emit(GamePageEvent::TitleChanged(game.title.clone().into()));
        self.load_extra(window, cx);
        self.load_achievements(window, cx);
        self.load_compat(window, cx);
        self.load_ext_slots(window, cx);
        self.load_reception(window, cx);
        self.load_this_pc(window, cx);
        self.load_install_state(window, cx);
        self.load_install_display_cache(window, cx);
        self.load_ra_game_id(false, window, cx);
        self.load_timeline(window, cx);
    }

    pub(super) fn set_launch_options(
        &mut self,
        options: Vec<LaunchOption>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = backend(cx).settings.game(&self.id).last_used_launch_option;
        self.selected_option = last
            .filter(|l| options.contains(l))
            .or_else(|| options.first().cloned());
        let items = options
            .iter()
            .enumerate()
            .map(|(ix, o)| Choice::new(ix.to_string(), o.label()))
            .collect();
        let selected = self
            .selected_option
            .as_ref()
            .and_then(|s| options.iter().position(|o| o == s))
            .map(|ix| ix.to_string());
        set_choices(&self.launch_select, items, selected.as_deref(), window, cx);
        self.launch_options = options;
    }

    fn choose_launch_option(&mut self, value: &str, cx: &mut Context<Self>) {
        let Some(option) = value
            .parse::<usize>()
            .ok()
            .and_then(|ix| self.launch_options.get(ix).cloned())
        else {
            return;
        };
        if let Ok(v) = serde_json::to_value(&option) {
            backend(cx)
                .settings
                .set_game_value(&self.id, "lastUsedLaunchOption", Some(v));
        }
        self.selected_option = Some(option);
        cx.notify();
    }

    /// Await `task`, run `apply` on the page, and notify observers.
    pub(super) fn spawn_task<T: 'static, F: std::future::Future<Output = T> + 'static>(
        &self,
        task: F,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let out = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                apply(this, out, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_extra(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_trailer(Some(window), cx);
        self.extra = Load::Loading;
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            if b.store(&id.runner).is_none() {
                return Err(crate::i18n::store_unavailable(id.runner));
            }
            b.metadata.extra_info(&id).await
        });
        self.spawn_task(
            task,
            |this, result, window, cx| {
                this.extra = Load::from_result(result);
                this.about_height.set(None);
                this.refresh_pc_check();
                this.sync_trailer(Some(window), cx);
            },
            window,
            cx,
        );
    }

    fn on_library_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = lookup_game(&self.id, cx);
        let first = self.game.is_none() && next.is_some();
        let title_changed = self
            .game
            .as_ref()
            .zip(next.as_ref())
            .is_some_and(|(a, b)| a.title != b.title);
        let previous = std::mem::replace(&mut self.game, next);
        let link = steam_link_of(self.game.as_ref(), cx);
        let relinked = std::mem::replace(&mut self.steam_link, link) != link;
        let lib = models(cx).library.read(cx);
        let rev = lib.extra_revision(&self.id);
        let ach_rev = lib.achievement_revision(&self.id);
        let extra_bumped = std::mem::replace(&mut self.extra_rev, rev) != rev;
        let ach_bumped = std::mem::replace(&mut self.achievement_rev, ach_rev) != ach_rev;
        let lb_ready = self.id.runner == irori_core::Runner::Emulation
            && backend(cx).metadata.launchbox_pc_ready();
        let lb_became_ready = !std::mem::replace(&mut self.launchbox_ready, lb_ready) && lb_ready;
        self.possible_copies = backend(cx).metadata.possible_copies(&self.id);
        if first {
            self.load_all(window, cx);
        } else {
            if title_changed && let Some(t) = self.title() {
                cx.emit(GamePageEvent::TitleChanged(t));
            }
            if relinked || extra_bumped || lb_became_ready {
                self.load_extra(window, cx);
            }
            if ach_bumped {
                self.refresh_achievement_answer(window, cx);
            }
            if relinked {
                self.reload_compat(window, cx);
                self.load_reception(window, cx);
                self.news = Load::Idle;
                self.news_expanded.clear();
                self.news_video
                    .update(cx, |host, cx| host.stop(Some(window), cx));
                if self.tab == InfoTab::News {
                    self.load_news(false, window, cx);
                }
            }
        }
        self.sync_install_state(previous.as_deref(), first, window, cx);
        self.load_install_display_cache(window, cx);
        self.sync_local_media(window, cx);
        cx.notify();
    }

    fn on_status_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let playing = models(cx).statuses.read(cx).is_playing(&self.id);
        let preparing =
            models(cx).statuses.read(cx).kind(&self.id) == Some(irori_core::StatusKind::Redist);
        // Achievements refresh after the final post-sync answer.
        if (self.was_playing && !playing) || (self.was_preparing && !preparing) {
            self.load_install_state(window, cx);
        }
        self.was_playing = playing;
        self.was_preparing = preparing;
        cx.notify();
    }

    pub(super) fn dismiss_bundled_redists(&mut self, cx: &mut Context<Self>) {
        self.bundled_dismissed = true;
        cx.notify();
    }

    /// Primary action as currently shown.
    pub fn primary_action(&self, cx: &App) -> Option<PrimaryAction> {
        let game = self.game.as_ref()?;
        let m = models(cx);
        let status = m.statuses.read(cx).kind(&self.id);
        let queue = &m.downloads.read(cx).queue;
        let has_update = m.library.read(cx).has_update(&self.id);
        let mut inputs = ActionInputs::from_game(game, status, queue, has_update);
        inputs.files_available = self.files_available;
        inputs.launch_pending = self.pending.contains("launch");
        let action = PrimaryAction::from_inputs(&inputs);
        if irori_ui::models::viewer_mode(cx) && !matches!(action, PrimaryAction::Stop) {
            return None;
        }
        Some(action)
    }

    /// Run the primary action (the same command as the main button).
    pub fn run_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.primary_action(cx) else {
            return;
        };
        match action {
            PrimaryAction::Install => crate::open_install_sheet(self.id.clone(), window, cx),
            PrimaryAction::Play => self.play(self.selected_option.clone(), window, cx),
            PrimaryAction::Update => ops::queue_update(&self.id, cx),
            PrimaryAction::Stop => self.run_pending("stop", ops::stop(&self.id, window, cx), cx),
            PrimaryAction::Resume => ops::resume_downloads(cx),
            PrimaryAction::Queued => ops::cancel_download(&self.id, true, cx),
            PrimaryAction::Missing => ops::change_install_location(&self.id, window, cx),
            PrimaryAction::Downloading { .. }
            | PrimaryAction::Launching
            | PrimaryAction::Busy(_)
            | PrimaryAction::NotInstallable
            | PrimaryAction::Unsupported
            | PrimaryAction::ReadOnly => {}
        }
    }

    pub(crate) fn play(
        &mut self,
        option: Option<LaunchOption>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.play_with(
            LaunchParams {
                option,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    /// Launch with one-off choices (verbose logs, no update check).
    pub(crate) fn play_with(
        &mut self,
        params: LaunchParams,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.contains("launch") || irori_ui::models::viewer_mode(cx) {
            return;
        }
        let online = models(cx).accounts.read(cx).online;
        let offline_capable = self.game.as_ref().is_some_and(|g| g.can_run_offline);
        if !online && !offline_capable {
            window.push_notification(
                gpui_kit::component::notification::Notification::warning(t(
                    "game.page.offline_warning",
                )),
                cx,
            );
        }
        let task = ops::play_with(&self.id, params, window, cx);
        self.run_pending("launch", task, cx);
    }

    /// Track a command for its loading state.
    pub(crate) fn run_pending(
        &mut self,
        key: &'static str,
        task: gpui_kit::Task<bool>,
        cx: &mut Context<Self>,
    ) {
        self.pending.insert(key);
        cx.notify();
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.pending.remove(key);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_favourite(&mut self, cx: &mut Context<Self>) {
        let fav = models(cx).library.read(cx).is_favourite(&self.id);
        ops::set_favourite(&self.id, !fav, cx);
    }

    fn open_diagnostics_if_managed(&self, window: &mut Window, cx: &mut App) {
        if self.id.runner.manages_installs() {
            crate::open_diagnostics(self.id.clone(), window, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn active_tab(&self) -> InfoTab {
        self.tab
    }

    pub(super) fn select_tab(&mut self, tab: InfoTab, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_tab = None;
        self.tab_chosen = true;
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        if self.panel.is_none() {
            window.focus(&self.focus, cx);
        }
        self.load_tab_data(tab, window, cx);
        cx.notify();
    }

    fn load_tab_data(&mut self, tab: InfoTab, window: &mut Window, cx: &mut Context<Self>) {
        if tab == InfoTab::Extras {
            self.load_extras(window, cx);
        } else if tab == InfoTab::News {
            self.load_news(false, window, cx);
        }
    }

    fn backdrop(&self, art: Option<String>, strength: f32) -> ArtBackdrop {
        ArtBackdrop::new(art)
            .panel_backed()
            .strength(strength)
            .dim(0.08)
            .image_cache(&self.image_cache)
    }

    fn step_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs(cx);
        if tabs.len() < 2 {
            cx.propagate();
            return;
        }
        let cur = tabs.iter().position(|(t, _)| *t == self.tab).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(tabs.len() as isize) as usize;
        if let Some((tab, _)) = tabs.get(next) {
            self.select_tab(*tab, window, cx);
        }
    }
}

impl Render for GamePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .image_cache(self.image_cache.clone())
            .id("game-page")
            .key_context(GAME_PAGE_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &RunPrimaryAction, w, cx| this.run_primary(w, cx)))
            .on_action(cx.listener(|this, _: &ToggleFavourite, _, cx| this.toggle_favourite(cx)))
            .on_action(cx.listener(|_, _: &crate::ToggleAmbientMute, _, cx| {
                irori_ui::ambient_media::toggle_mute(cx)
            }))
            .on_action(cx.listener(|this, _: &OpenGameLog, w, cx| {
                this.open_diagnostics_if_managed(w, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenGameSettingsAction, _, cx| {
                if let Some(section) = ops::settings_section(&this.id) {
                    ops::open_settings(&this.id, section, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TroubleshootLaunch, w, cx| {
                this.open_diagnostics_if_managed(w, cx);
            }))
            .on_action(cx.listener(|this, _: &BackToGame, w, cx| {
                if models(cx).statuses.read(cx).is_playing(&this.id) {
                    irori_ui::game_window::back_to_game(this.id.clone(), w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CancelLaunch, _, cx| {
                if this.primary_action(cx) != Some(PrimaryAction::Launching)
                    || !backend(cx).cancel_launch(&this.id)
                {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTrailer, _, cx| {
                if this.has_trailer(cx) {
                    this.toggle_trailer(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &NextInfoTab, w, cx| this.step_tab(1, w, cx)))
            .on_action(cx.listener(|this, _: &PrevInfoTab, w, cx| this.step_tab(-1, w, cx)))
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::NextTab, w, cx| {
                    this.step_tab(1, w, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &irori_ui::focus_zones::PrevTab, w, cx| {
                    this.step_tab(-1, w, cx)
                }),
            )
            .map(|el| self.bind_gamepad_actions(el, cx))
            .size_full()
            .when(self.panel.is_none(), |d| d.bg(cx.theme().background))
            .text_color(cx.theme().foreground);
        let Some(game) = self.game.clone() else {
            return base.child(
                EmptyState::new(IconName::Gamepad2, t("game.page.not_found_title"))
                    .description(t("game.page.not_found_description"))
                    .action(
                        Button::new("back-to-library")
                            .label(t("game.page.back_to_library"))
                            .on_click(|_, _, cx| navigate(Route::Library, cx)),
                    ),
            );
        };
        let reduce_t = irori_ui::theme::reduce_transparency(cx);
        let ui_prefs = models(cx).settings.read(cx).app.ui.clone();
        let art = page_backdrop_art(self.panel, &game, &ui_prefs, cx);
        self.ink = match self.panel {
            Some(GamePanel::Focus) => BackdropInk::of_library(&ui_prefs, art.as_deref(), cx),
            _ => BackdropInk::of_panel_backed(art.as_deref(), cx),
        };
        if self.panel == Some(GamePanel::Drawer) {
            let opaque_empty = art.is_none()
                && (reduce_t
                    || ui_prefs.library_info_panel_solid
                    || !irori_ui::glass::current(cx).is_translucent());
            let backdrop = art.map(|a| self.backdrop(Some(a), 0.90).radius(rems(0.85)).no_fade());
            return base
                .relative()
                .when(opaque_empty, |d| d.bg(cx.theme().background))
                .children(backdrop)
                .child(self.render_drawer(&game, window, cx));
        }
        let backdrop =
            (self.panel.is_none() && !reduce_t).then(|| self.backdrop(art.clone(), 0.95));
        self.scene_rem = None;
        let scenes = irori_ui::pack_theme::media::scenes(&ui_prefs, cx);
        if self.panel.is_none()
            && let Some(el) = irori_ui::hooks::V2SceneInput::render_desktop(
                "desktop.game",
                (
                    Arc::from([game.clone()]),
                    Some(game.clone()),
                    SharedString::new_static(""),
                ),
                None,
                window,
                cx,
            )
        {
            return base
                .relative()
                .children(backdrop)
                .child(el)
                .children(self.render_controller_hint_bar(cx))
                .children(self.render_viewer(window, cx));
        }
        let flow = scenes
            .as_ref()
            .and_then(|s| self.game_flow(s, &ui_prefs, &game, window));
        self.resolve_page(&ui_prefs, flow.as_ref(), window, cx);
        let seam_fade = (flow.is_none()
            && self.header_rem.is_none()
            && self.layout.is_none_or(|p| p.banner)
            && game.hero_art().is_some()
            && art.is_some())
        .then(|| hero_seam_fade(4.5, cx.theme().background));
        let header = self.render_header(&game, flow.as_ref(), window, cx);
        let body = flow.is_none().then(|| self.render_body(&game, window, cx));
        self.sticky = self.sticky_wanted();
        let sticky = self
            .sticky
            .then(|| self.render_sticky_bar(&game, window, cx));
        let hints = self.render_controller_hint_bar(cx);
        let viewer = self.render_viewer(window, cx);
        let page_width = self.page_width.clone();
        base.relative()
            .children(backdrop)
            .child(
                div()
                    .id("game-page-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // The sticky bar depends on how far the page scrolled. Redraw only
                    // when it should appear or go, once the scroll has been applied.
                    .on_scroll_wheel(cx.listener(|_, _, window, cx| {
                        cx.defer_in(window, |this, _, cx| {
                            if this.sticky_wanted() != this.sticky {
                                cx.notify();
                            }
                        });
                    }))
                    .child({
                        let hero = div().relative().child(header);
                        let info = div()
                            .relative()
                            .children(seam_fade)
                            .child(div().relative().w_full().children(body));
                        let columns = if let Some(w) = self.header_rem {
                            gpui_kit::component::h_flex()
                                .items_start()
                                .child(hero.w(rems(w)).flex_shrink_0())
                                .child(info.flex_1().min_w_0())
                        } else {
                            v_flex().child(hero.w_full()).child(info.w_full())
                        };
                        columns.relative().w_full().child(
                            canvas(
                                move |bounds, window, _| {
                                    // Measure the whole container, never either responsive track.
                                    if page_width.replace(bounds.size.width) != bounds.size.width {
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    }),
            )
            .vertical_scrollbar(&self.scroll)
            .children(sticky)
            .children(hints)
            .children(viewer)
    }
}
