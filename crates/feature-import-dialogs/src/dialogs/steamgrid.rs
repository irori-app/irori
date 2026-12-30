//! "Find art online": search SteamGridDB (or, with `iroriIgdb` on, IGDB)
//! for a game and pick a cover, square or background image. Embedded in the
//! "Add game", "Edit app" and "Edit details" dialogs in place of their form
//! while open.

mod parts;
mod render;
mod search;
mod sources;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    ParentElement as _, Pixels, ScrollStrategy, SharedString, Subscription, Task,
    UniformListScrollHandle, Window,
};
use irori_core::{GameId, Runner};
use irori_extras::gamedb::GameDbGame;
use irori_extras::igdb::IgdbGame;
use irori_extras::lutris::LutrisGame;
use irori_extras::steamgrid::{ApiKey, SgdbGame};
#[cfg(test)]
use irori_extras::steamgrid::{ImageFilter, SgdbImage};
use irori_extras::vndb::VndbNovel;
use irori_extras::wiki::SteamArtMatch;
use irori_ui::art_picker::{ArtSlot, OnPicked};
use irori_ui::components::clamped_modal_width;
use irori_ui::i18n::t;
use irori_ui::store_ports::emulation::LaunchBoxGame;
use irori_ui::{backend, models};

#[cfg(test)]
use parts::ellipsize_caption;
#[cfg(test)]
pub use sources::shown;
use sources::web_search_suffix;
pub use sources::{
    ART_PICKER_CONTEXT, ArtAnimationFilter, ArtKind, ArtSource, Found, SearchOutcome, Step, cycle,
    gamedb_images, igdb_images, launchbox_images, lutris_images, pick_game, search_outcome,
    source_counts, steam_images, step_cursor, vndb_images, web_search_query,
};
pub(crate) use sources::{ArtKindExt, ArtSourceExt, art_kind_title};

use super::{labeled_input, text};

/// Where SteamGridDB users create an API key.
const API_KEY_PAGE: &str = "https://www.steamgriddb.com/profile/preferences/api";
/// Images shown per game; the rest are rarely useful and cost downloads.
const MAX_IMAGES: usize = 60;
/// Pictures whose size is read at once.
const SIZE_READS: usize = 4;

/// Picker results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtPickerEvent {
    /// The full-size image URL the user picked.
    Picked(String),
    Cancelled,
}

enum Phase {
    NoKey,
    NoLaunchBox,
    Downloading,
    Idle,
    Searching,
    Games,
    Loading(SharedString),
    Images(SharedString, Vec<Found>),
    Message(SharedString),
}

#[derive(Default)]
struct FoundCache {
    games: Vec<SgdbGame>,
    steam: Vec<SteamArtMatch>,
    gamedb: Vec<GameDbGame>,
    igdb: Vec<IgdbGame>,
    lutris: Vec<LutrisGame>,
    vndb: Vec<VndbNovel>,
    launchbox: Vec<LaunchBoxGame>,
}

/// The SteamGridDB (or IGDB) search and image grid.
pub struct ArtPicker {
    kind: ArtKind,
    sources: Sources,
    source: ArtSource,
    pub(super) selection: Option<Entity<InputState>>,
    query: Entity<InputState>,
    sgdb_key_input: Entity<InputState>,
    saving_key: bool,
    key_error: Option<SharedString>,
    phase: Phase,
    filtered_indices: Vec<usize>,
    found: FoundCache,
    first_title: String,
    captions: HashMap<String, SharedString>,
    _task: Option<Task<()>>,
    filter: Option<ArtSource>,
    anim_filter: ArtAnimationFilter,
    active_sgdb_game: Option<SgdbGame>,
    hovered_tile: Option<usize>,
    sizes: HashMap<String, (u32, u32)>,
    _sizes_task: Option<Task<()>>,
    cursor: Option<usize>,
    focus: FocusHandle,
    results: UniformListScrollHandle,
    results_width: Rc<Cell<Pixels>>,
    images: Entity<irori_ui::art::LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ArtPickerEvent> for ArtPicker {}

#[derive(Default)]
struct Sources {
    key: Option<ApiKey>,
    steam_on: bool,
    linked_steam_app: Option<u64>,
    gamedb_on: bool,
    igdb_on: bool,
    lutris_on: bool,
    vndb_on: bool,
    rom: Option<String>,
    launchbox_pc: bool,
    web_first: bool,
    screenscraper: bool,
}

fn steam_supported(kind: ArtKind) -> bool {
    matches!(kind, ArtKind::Cover | ArtKind::Wide | ArtKind::Background)
}

impl ArtPicker {
    /// A picker for "Add game" / "Edit app": omits Steam (covered by "Fetch art")
    /// and opens directly on Web, offering only Web (first) and SteamGridDB.
    pub fn for_sideload(
        kind: ArtKind,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            kind,
            title,
            Sources {
                key: backend(cx).metadata.cached_steamgrid_api_key(),
                web_first: true,
                screenscraper: backend(cx).settings.app().screenscraper.enabled
                    && matches!(kind, ArtKind::Cover | ArtKind::Logo | ArtKind::Background),
                ..Default::default()
            },
            window,
            cx,
        )
    }

    /// A picker for `game`'s `kind`: a ROM's cover starts on LaunchBox's box art.
    pub fn for_game(
        kind: ArtKind,
        game: Option<&GameId>,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let app = &models(cx).settings.read(cx).app;
        let b = backend(cx);
        let (key, igdb_on, vndb_on, gamedb_on, lutris_on) = (
            b.metadata.cached_steamgrid_api_key(),
            app.igdb,
            app.vndb,
            app.gamedb,
            app.lutris,
        );
        let lb_kind = matches!(kind, ArtKind::Cover | ArtKind::Background | ArtKind::Logo);
        let cover_or_bg = matches!(kind, ArtKind::Cover | ArtKind::Background);
        let rom = game
            .filter(|id| {
                id.runner == Runner::Emulation && lb_kind && crate::emulation_store(cx).is_some()
            })
            .map(|id| id.app_name.to_string());
        let launchbox_pc = rom.is_none() && lb_kind && b.metadata.launchbox_pc_ready();
        let linked_steam_app = game.and_then(|id| {
            if id.runner == Runner::Steam {
                return id.app_name.parse::<u64>().ok().filter(|&app| app != 0);
            }
            let library = b.library();
            match b.metadata.steam_link(library.get(id)?) {
                irori_services::SteamLink::Chosen(app) => Some(u64::from(app)),
                _ => None,
            }
        });
        Self::build(
            kind,
            title,
            Sources {
                key,
                steam_on: steam_supported(kind),
                linked_steam_app,
                screenscraper: app.screenscraper.enabled && lb_kind,
                gamedb_on: gamedb_on && rom.is_none() && cover_or_bg,
                igdb_on,
                lutris_on: lutris_on && cover_or_bg,
                vndb_on,
                rom,
                launchbox_pc,
                ..Default::default()
            },
            window,
            cx,
        )
    }

    #[cfg(test)]
    pub(crate) fn with_sources(
        kind: ArtKind,
        title: &str,
        key: Option<ApiKey>,
        igdb_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_vndb(kind, title, key, igdb_on, false, window, cx)
    }

    #[cfg(test)]
    pub(crate) fn with_vndb(
        kind: ArtKind,
        title: &str,
        key: Option<ApiKey>,
        igdb_on: bool,
        vndb_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            kind,
            title,
            Sources {
                key,
                steam_on: steam_supported(kind),
                igdb_on,
                vndb_on,
                ..Default::default()
            },
            window,
            cx,
        )
    }

    fn build(
        kind: ArtKind,
        title: &str,
        sources: Sources,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = if sources.web_first {
            ArtSource::Web
        } else if sources.rom.is_some() && sources.screenscraper {
            ArtSource::All
        } else if sources.rom.is_some() {
            ArtSource::LaunchBox
        } else {
            let searchable_count = usize::from(sources.launchbox_pc)
                + usize::from(sources.steam_on)
                + usize::from(sources.gamedb_on)
                + usize::from(sources.key.is_some())
                + usize::from(sources.igdb_on)
                + usize::from(sources.lutris_on);
            if searchable_count >= 2 {
                ArtSource::All
            } else if sources.key.is_some() {
                ArtSource::SteamGridDb
            } else if sources.igdb_on {
                ArtSource::Igdb
            } else if sources.gamedb_on {
                ArtSource::GameDb
            } else if sources.lutris_on {
                ArtSource::Lutris
            } else if sources.vndb_on {
                ArtSource::Vndb
            } else if sources.steam_on {
                ArtSource::Steam
            } else {
                ArtSource::SteamGridDb
            }
        };
        let trimmed = title.trim().to_owned();
        let query = labeled_input(
            t("library.art.placeholder"),
            Some(trimmed.clone()),
            window,
            cx,
        );
        let sgdb_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("library.art.no_key.placeholder"))
        });
        let (art, settings) = (irori_ui::art::art_store(cx), models(cx).settings.clone());
        let subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&settings, |this, _, cx| {
                let next = backend(cx).metadata.cached_steamgrid_api_key();
                if this.sources.key != next {
                    let was_no_key = matches!(this.phase, Phase::NoKey);
                    this.sources.key = next;
                    if this.sources.key.is_some() && was_no_key {
                        this.set_phase(Phase::Idle);
                        if !text(&this.query, cx).is_empty() {
                            this.search(cx);
                            return;
                        }
                    } else if this.sources.key.is_none() && this.source == ArtSource::SteamGridDb {
                        this._task = None;
                        this.set_phase(Phase::NoKey);
                    }
                    cx.notify();
                }
            }),
            cx.subscribe_in(&query, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.search(cx);
                }
            }),
            cx.subscribe_in(
                &sgdb_key_input,
                window,
                |this, _, event, w, cx| match event {
                    InputEvent::Change => {
                        this.key_error = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save_sgdb_key(w, cx),
                    _ => {}
                },
            ),
        ];
        let mut this = Self {
            phase: if sources.key.is_some() || source != ArtSource::SteamGridDb {
                Phase::Idle
            } else {
                Phase::NoKey
            },
            filtered_indices: Vec::new(),
            kind,
            sources,
            source,
            query,
            selection: None,
            sgdb_key_input,
            saving_key: false,
            key_error: None,
            found: FoundCache::default(),
            first_title: trimmed,
            captions: HashMap::new(),
            _task: None,
            filter: None,
            anim_filter: ArtAnimationFilter::All,
            active_sgdb_game: None,
            hovered_tile: None,
            sizes: HashMap::new(),
            _sizes_task: None,
            cursor: None,
            focus: cx.focus_handle(),
            results: UniformListScrollHandle::new(),
            results_width: Rc::default(),
            images: irori_ui::art::LruImageCache::new(48, cx),
            _subscriptions: subscriptions,
        };
        if !this.first_title.is_empty() || this.source == ArtSource::LaunchBox {
            this.search(cx);
        }
        this
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.sync_filtered_indices();
    }

    fn set_filter(&mut self, filter: Option<ArtSource>) {
        self.filter = filter;
        self.cursor = None;
        self.sync_filtered_indices();
    }

    pub(super) fn set_anim_filter(
        &mut self,
        anim_filter: ArtAnimationFilter,
        cx: &mut Context<Self>,
    ) {
        if self.anim_filter == anim_filter {
            return;
        }
        self.anim_filter = anim_filter;
        self.cursor = None;
        if self.source == ArtSource::SteamGridDb
            && let Some(game) = self.active_sgdb_game.clone()
        {
            self.load_images(game, cx);
            return;
        }
        if self.source == ArtSource::All && anim_filter == ArtAnimationFilter::Animated {
            self.search(cx);
            return;
        }
        self.sync_filtered_indices();
        cx.notify();
    }

    fn sync_filtered_indices(&mut self) {
        self.filtered_indices.clear();
        if let Phase::Images(_, found) = &self.phase {
            self.filtered_indices.extend(
                found
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        self.filter.is_none_or(|s| s == item.source)
                            && self.anim_filter.matches(item)
                    })
                    .map(|(ix, _)| ix),
            );
        }
    }

    fn searchable(&self) -> Vec<ArtSource> {
        let s = &self.sources;
        [
            (s.screenscraper && s.rom.is_some(), ArtSource::ScreenScraper),
            (s.rom.is_some() || s.launchbox_pc, ArtSource::LaunchBox),
            (s.steam_on, ArtSource::Steam),
            (s.gamedb_on, ArtSource::GameDb),
            (s.key.is_some(), ArtSource::SteamGridDb),
            (s.igdb_on, ArtSource::Igdb),
            (s.lutris_on, ArtSource::Lutris),
        ]
        .into_iter()
        .filter_map(|(on, s)| on.then_some(s))
        .collect()
    }

    fn offered(&self) -> Vec<ArtSource> {
        let s = &self.sources;
        [
            (s.web_first, ArtSource::Web),
            (s.screenscraper, ArtSource::ScreenScraper),
            (self.searchable().len() >= 2, ArtSource::All),
            (s.rom.is_some() || s.launchbox_pc, ArtSource::LaunchBox),
            (s.steam_on, ArtSource::Steam),
            (s.gamedb_on, ArtSource::GameDb),
            (true, ArtSource::SteamGridDb),
            (s.igdb_on, ArtSource::Igdb),
            (s.lutris_on, ArtSource::Lutris),
            (s.vndb_on, ArtSource::Vndb),
            (!s.web_first, ArtSource::Web),
        ]
        .into_iter()
        .filter_map(|(on, s)| on.then_some(s))
        .collect()
    }

    pub(super) fn search_context(&self, cx: &App) -> (String, ArtSource) {
        (self.query.read(cx).value().to_string(), self.source)
    }

    pub(super) fn thumbnail_for(&self, url: &str) -> Option<String> {
        let Phase::Images(_, found) = &self.phase else {
            return None;
        };
        found
            .iter()
            .find(|f| f.image.url == url)
            .map(|f| &f.image.thumb)
            .filter(|thumb| !thumb.is_empty() && *thumb != url)
            .cloned()
    }

    pub fn kind(&self) -> ArtKind {
        self.kind
    }

    /// Focus the search field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.focus_handle(cx).focus(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        self.set_phase(Phase::Images("Test".into(), found));
        self.cursor = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    #[cfg(test)]
    pub(crate) fn holds_keyboard(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    #[cfg(test)]
    pub(crate) fn query_focus(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }

    #[cfg(test)]
    pub(crate) fn grid_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    #[cfg(test)]
    pub(crate) fn source(&self) -> (ArtSource, bool) {
        (self.source, matches!(self.phase, Phase::NoKey))
    }

    #[cfg(test)]
    pub(crate) fn offered_sources(&self) -> Vec<ArtSource> {
        self.offered()
    }

    #[cfg(test)]
    pub(crate) fn launchbox_view(&self) -> (Vec<SharedString>, bool) {
        let shown = match &self.phase {
            Phase::Images(_, found) => shown(found, self.filter)
                .filter_map(|f| self.captions.get(&f.image.url).cloned())
                .collect(),
            _ => Vec::new(),
        };
        (shown, matches!(self.phase, Phase::NoLaunchBox))
    }

    /// Search the other source.
    pub fn set_source(&mut self, source: ArtSource, cx: &mut Context<Self>) {
        if source == self.source {
            return;
        }
        self.source = source;
        self._task = None;
        self._sizes_task = None;
        self.filter = None;
        self.cursor = None;
        self.found = FoundCache::default();
        let needs_key = source == ArtSource::SteamGridDb
            || (source == ArtSource::All && self.searchable().len() < 2);
        if needs_key && self.sources.key.is_none() {
            self.set_phase(Phase::NoKey);
            cx.notify();
        } else {
            self.set_phase(Phase::Idle);
            self.search(cx);
        }
    }

    fn shown_count(&self) -> usize {
        self.filtered_indices.len()
    }

    fn columns(&self, window: &Window) -> usize {
        let rem = f32::from(window.rem_size());
        let (w, _) = self.kind.thumb_rem();
        let (tile, gap) = (rem * (w + 0.5) + 4.0, rem * 0.25);
        (((f32::from(self.results_width.get()) + gap) / (tile + gap)).floor() as usize).max(1)
    }

    fn move_cursor(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.shown_count();
        if len == 0 {
            cx.propagate();
            return;
        }
        let cols = self.columns(window);
        match step_cursor(self.cursor, len, cols, step) {
            Some(ix) => {
                self.cursor = Some(ix);
                self.focus.focus(window, cx);
                self.results
                    .scroll_to_item(ix / cols, ScrollStrategy::Nearest);
            }
            None => {
                self.cursor = None;
                self.query.focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    fn use_cursor(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.query.focus_handle(cx).is_focused(window) {
            return;
        }
        let url = match (&self.phase, self.cursor) {
            (Phase::Images(_, found), Some(ix)) if self.focus.is_focused(window) => self
                .filtered_indices
                .get(ix)
                .and_then(|&found_ix| found.get(found_ix))
                .map(|f| f.image.url.clone()),
            _ => None,
        };
        match url {
            Some(url) => cx.emit(ArtPickerEvent::Picked(url)),
            None if self.focus.is_focused(window) => {}
            None => cx.propagate(),
        }
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = None;
        self.query.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn cycle_source(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Phase::Images(_, found) = &self.phase {
            let counts = source_counts(found);
            if !counts.is_empty() {
                let mut filters = vec![None];
                filters.extend(counts.iter().map(|(s, _)| Some(*s)));
                self.set_filter(cycle(&filters, &self.filter, forward));
                cx.notify();
                return;
            }
        }
        let sources = self.offered();
        if sources.len() < 2 {
            cx.propagate();
            return;
        }
        let next = cycle(&sources, &self.source, forward);
        self.cursor = None;
        self.set_source(next, cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self._task = None;
        self.set_phase(if self.found.games.len() > 1 {
            Phase::Games
        } else {
            Phase::Idle
        });
        cx.notify();
    }

    /// Save a SteamGridDB API key pasted inline and immediately run a search.
    pub(super) fn save_sgdb_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = text(&self.sgdb_key_input, cx);
        if self.saving_key || raw.is_empty() {
            return;
        }
        self.saving_key = true;
        self.key_error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.metadata.set_steamgrid_api_key(Some(raw)).await
        });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_key = false;
                match res {
                    Ok(()) => {
                        this.sgdb_key_input
                            .update(cx, |i, cx| i.set_value(SharedString::default(), window, cx));
                        this.sources.key = backend(cx).metadata.cached_steamgrid_api_key();
                        if this.sources.key.is_some() {
                            this.set_phase(Phase::Idle);
                            if !text(&this.query, cx).is_empty() {
                                this.search(cx);
                                return;
                            }
                        }
                    }
                    Err(e) => this.key_error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        }));
    }
}

/// Open the picker in a dialog of its own (a game's settings, through
/// `irori_ui::art_picker`); `on_picked` gets the chosen image.
pub fn open_art_picker_dialog(
    slot: ArtSlot,
    title: &str,
    game: Option<&GameId>,
    on_picked: OnPicked,
    window: &mut Window,
    cx: &mut App,
) {
    let kind = match slot {
        ArtSlot::Cover => ArtKind::Cover,
        ArtSlot::Wide => ArtKind::Wide,
        ArtSlot::Background => ArtKind::Background,
        ArtSlot::Logo => ArtKind::Logo,
        ArtSlot::Icon => ArtKind::Icon,
    };
    let picker = cx.new(|cx| ArtPicker::for_game(kind, game, title, window, cx));
    window
        .subscribe(&picker, cx, move |_, event: &ArtPickerEvent, window, cx| {
            if let ArtPickerEvent::Picked(url) = event {
                on_picked(url.clone(), window, cx);
            }
            window.close_dialog(cx);
        })
        .detach();
    let width = clamped_modal_width(40., window);
    let focus = Cell::new(true);
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        if focus.replace(false) {
            picker.update(cx, |p, cx| p.focus(window, cx));
        }
        dialog
            .title(kind.title())
            .w(width)
            .on_ok(|_, _, _| false)
            .child(picker.clone())
    });
}

#[cfg(test)]
mod tests;
