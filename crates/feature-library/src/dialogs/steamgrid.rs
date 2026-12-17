//! "Find art online": search SteamGridDB (or, with `iroriIgdb` on, IGDB)
//! for a game and pick a cover, square or background image. Embedded in the
//! "Add game", "Edit app" and "Edit details" dialogs in place of their form
//! while open.
//!
//! Without an API key the picker explains how to get one and where to enter
//! it. Nothing is searched until the user opens the picker (Heroic looked up
//! art on a third-party server whenever the title field lost focus). IGDB
//! has covers, artworks and screenshots but no square art or logos; VNDB
//! (with `iroriVndb` on, a source of its own) has a visual novel's cover and
//! screenshots, only those its users flag safe.
//!
//! With both sources on, one search asks both, each taking the game its
//! search means, and pills show one source's pictures. Every picture says
//! its size: SteamGridDB gives it, the others' is read from their first
//! bytes ([`irori_extras::image_size`]).
//!
//! A ROM's cover opens on LaunchBox's box art instead: every region's box of
//! the game the ROM library matched, its own region first, each labelled
//! with its region; other searches look through the system's LaunchBox
//! games, and "All sources" puts its boxes first. Without LaunchBox's game
//! list yet, it offers to download it, which turns `iroriLaunchBox` on (its
//! text says so).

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
use irori_emulation::launchbox::LaunchBoxGame;
use irori_extras::igdb::IgdbGame;
use irori_extras::steamgrid::{ApiKey, SgdbGame};
#[cfg(test)]
use irori_extras::steamgrid::{ImageFilter, SgdbImage};
use irori_extras::vndb::VndbNovel;
use irori_extras::wiki::SteamArtMatch;
use irori_ui::art_picker::{ArtSlot, OnPicked};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

#[cfg(test)]
use parts::ellipsize_caption;
#[cfg(test)]
pub use sources::shown;
use sources::web_search_suffix;
pub use sources::{
    ART_PICKER_CONTEXT, ArtKind, ArtSource, Found, SearchOutcome, Step, cycle, igdb_images,
    launchbox_images, pick_game, search_outcome, source_counts, steam_images, step_cursor,
    vndb_images, web_search_query,
};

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
    /// No SteamGridDB API key in settings.
    NoKey,
    /// LaunchBox's game list isn't downloaded yet.
    NoLaunchBox,
    /// LaunchBox's game list is being downloaded.
    Downloading,
    Idle,
    Searching,
    Games,
    Loading(SharedString),
    Images(SharedString, Vec<Found>),
    Message(SharedString),
}

/// The SteamGridDB (or IGDB) search and image grid.
pub struct ArtPicker {
    kind: ArtKind,
    key: Option<ApiKey>,
    /// Keyless Steam CDN artwork applies to covers and backgrounds.
    steam_on: bool,
    /// `iroriIgdb` is on: IGDB can be searched too.
    igdb_on: bool,
    /// `iroriVndb` is on: VNDB can be searched too.
    vndb_on: bool,
    /// Place "Web" first on the left in the source switcher.
    web_first: bool,
    source: ArtSource,
    query: Entity<InputState>,
    sgdb_key_input: Entity<InputState>,
    saving_key: bool,
    key_error: Option<SharedString>,
    phase: Phase,
    /// Indices into `Phase::Images(_, found)` matching `self.filter`, kept in
    /// sync whenever `phase` or `filter` changes to avoid per-frame clones in
    /// `uniform_list`.
    filtered_indices: Vec<usize>,
    games: Vec<SgdbGame>,
    /// Steam's matches of `games`, holding CDN artwork URLs.
    steam_found: Vec<SteamArtMatch>,
    /// Explicitly linked (or native) Steam app id for the game being edited,
    /// used directly when searching its original title.
    linked_steam_app: Option<u64>,
    /// IGDB's records of `games`, which already hold their images.
    igdb_found: Vec<IgdbGame>,
    /// VNDB's novels of `games`, which already hold their images.
    vndb_found: Vec<VndbNovel>,
    /// The ROM library game whose cover is picked: LaunchBox is offered.
    rom: Option<String>,
    /// The title the picker opened with: the ROM's own match answers it.
    first_title: String,
    /// LaunchBox's records of `games`, which already hold their boxes.
    launchbox_found: Vec<LaunchBoxGame>,
    /// Labels under pictures (LaunchBox's regions), by full-size address.
    captions: HashMap<String, SharedString>,
    _task: Option<Task<()>>,
    /// The one source whose pictures show, when several found some.
    filter: Option<ArtSource>,
    /// Pictures' sizes by full-size address, from their source or read
    /// from their first bytes.
    sizes: HashMap<String, (u32, u32)>,
    _sizes_task: Option<Task<()>>,
    /// The picture the arrows reached, among those shown.
    cursor: Option<usize>,
    /// Holds the keyboard while the arrows move between pictures.
    focus: FocusHandle,
    results: UniformListScrollHandle,
    /// Width of the pictures' area as last drawn, for the arrows' rows.
    results_width: Rc<Cell<Pixels>>,
    images: Entity<irori_ui::art::LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ArtPickerEvent> for ArtPicker {}

/// Where a picker may search: keyless Steam for covers/backgrounds, SteamGridDB
/// with its key, IGDB and VNDB while they are on, LaunchBox for this ROM library
/// game's cover.
#[derive(Default)]
struct Sources {
    key: Option<ApiKey>,
    steam_on: bool,
    linked_steam_app: Option<u64>,
    igdb_on: bool,
    vndb_on: bool,
    rom: Option<String>,
    web_first: bool,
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
        let key = backend(cx).cached_steamgrid_api_key();
        let sources = Sources {
            key,
            web_first: true,
            ..Default::default()
        };
        Self::build(kind, title, sources, window, cx)
    }

    /// A picker for `game`'s `kind`: a ROM's cover starts on LaunchBox's
    /// box art.
    pub fn for_game(
        kind: ArtKind,
        game: Option<&GameId>,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let app = &models(cx).settings.read(cx).app;
        let (key, igdb_on, vndb_on) = (backend(cx).cached_steamgrid_api_key(), app.igdb, app.vndb);
        let rom = game
            .filter(|id| {
                id.runner == Runner::Emulation
                    && kind == ArtKind::Cover
                    && crate::emulation_store(cx).is_some()
            })
            .map(|id| id.app_name.to_string());
        let linked_steam_app = game.and_then(|id| {
            if id.runner == Runner::Steam {
                return id.app_name.parse::<u64>().ok().filter(|&app| app != 0);
            }
            let b = backend(cx);
            let library = b.library();
            let info = library.get(id)?;
            match b.steam_link(info) {
                irori_services::SteamLink::Chosen(app) => Some(u64::from(app)),
                _ => None,
            }
        });
        let sources = Sources {
            key,
            steam_on: matches!(kind, ArtKind::Cover | ArtKind::Wide | ArtKind::Background),
            linked_steam_app,
            igdb_on,
            vndb_on,
            rom,
            ..Default::default()
        };
        Self::build(kind, title, sources, window, cx)
    }

    /// A picker with SteamGridDB's `key` and IGDB on or off, whatever the
    /// settings say.
    #[cfg(test)]
    pub(crate) fn with_sources(
        kind: ArtKind,
        title: &str,
        key: Option<ApiKey>,
        igdb_on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sources = Sources {
            key,
            steam_on: matches!(kind, ArtKind::Cover | ArtKind::Wide | ArtKind::Background),
            igdb_on,
            ..Default::default()
        };
        Self::build(kind, title, sources, window, cx)
    }

    /// A picker with SteamGridDB's `key` and IGDB and VNDB on or off,
    /// whatever the settings say.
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
        let sources = Sources {
            key,
            steam_on: matches!(kind, ArtKind::Cover | ArtKind::Wide | ArtKind::Background),
            linked_steam_app: None,
            igdb_on,
            vndb_on,
            rom: None,
            web_first: false,
        };
        Self::build(kind, title, sources, window, cx)
    }

    fn build(
        kind: ArtKind,
        title: &str,
        sources: Sources,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Sources {
            key,
            steam_on,
            linked_steam_app,
            igdb_on,
            vndb_on,
            rom,
            web_first,
        } = sources;
        // Sideload "Find online…" starts on Web; otherwise a ROM's boxes first,
        // else all ready sources when 2+ can be searched, or the single ready
        // source (including keyless Steam for covers/heroes).
        let source = if web_first {
            ArtSource::Web
        } else {
            match (rom.is_some(), key.is_some(), igdb_on, vndb_on, steam_on) {
                (true, _, _, _, _) => ArtSource::LaunchBox,
                (_, true, true, _, _) | (_, true, false, _, true) | (_, false, true, _, true) => {
                    ArtSource::All
                }
                (_, true, false, _, false) => ArtSource::SteamGridDb,
                (_, false, true, _, false) => ArtSource::Igdb,
                (_, false, false, true, _) => ArtSource::Vndb,
                (_, false, false, false, true) => ArtSource::Steam,
                _ => ArtSource::SteamGridDb,
            }
        };
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.art.placeholder"))
                .default_value(title.trim().to_string())
        });
        let sgdb_key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(t("library.art.no_key.placeholder"))
        });
        let art = irori_ui::art::art_store(cx);
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe(&art, |_, _, cx| cx.notify()),
            cx.observe(&settings, |this, _, cx| {
                let next = backend(cx).cached_steamgrid_api_key();
                if this.key != next {
                    let was_no_key = matches!(this.phase, Phase::NoKey);
                    this.key = next;
                    if this.key.is_some() && was_no_key {
                        this.set_phase(Phase::Idle);
                        if !this.query.read(cx).value().trim().is_empty() {
                            this.search(cx);
                            return;
                        }
                    } else if this.key.is_none() && this.source == ArtSource::SteamGridDb {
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
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.key_error = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.save_sgdb_key(window, cx),
                    _ => {}
                },
            ),
        ];
        let mut this = Self {
            phase: if key.is_some() || source != ArtSource::SteamGridDb {
                Phase::Idle
            } else {
                Phase::NoKey
            },
            filtered_indices: Vec::new(),
            kind,
            key,
            steam_on,
            igdb_on,
            vndb_on,
            web_first,
            source,
            query,
            sgdb_key_input,
            saving_key: false,
            key_error: None,
            games: Vec::new(),
            steam_found: Vec::new(),
            linked_steam_app,
            igdb_found: Vec::new(),
            vndb_found: Vec::new(),
            rom,
            first_title: title.trim().to_string(),
            launchbox_found: Vec::new(),
            captions: HashMap::new(),
            _task: None,
            filter: None,
            sizes: HashMap::new(),
            _sizes_task: None,
            cursor: None,
            focus: cx.focus_handle(),
            results: UniformListScrollHandle::new(),
            results_width: Rc::default(),
            images: irori_ui::art::LruImageCache::new(48, cx),
            _subscriptions: subscriptions,
        };
        if !title.trim().is_empty() || this.source == ArtSource::LaunchBox {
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

    fn sync_filtered_indices(&mut self) {
        self.filtered_indices.clear();
        if let Phase::Images(_, found) = &self.phase {
            for (ix, item) in found.iter().enumerate() {
                if self.filter.is_none_or(|s| s == item.source) {
                    self.filtered_indices.push(ix);
                }
            }
        }
    }

    /// The sources that can be searched now: LaunchBox for a ROM's cover,
    /// keyless Steam for covers/backgrounds, SteamGridDB with its key, IGDB
    /// while it is on.
    fn searchable(&self) -> Vec<ArtSource> {
        let mut sources = Vec::new();
        if self.rom.is_some() {
            sources.push(ArtSource::LaunchBox);
        }
        if self.steam_on {
            sources.push(ArtSource::Steam);
        }
        if self.key.is_some() {
            sources.push(ArtSource::SteamGridDb);
        }
        if self.igdb_on {
            sources.push(ArtSource::Igdb);
        }
        sources
    }

    /// The sources the switcher offers: every one that applies (SteamGridDB
    /// even without its key, which it then asks for), and all of them at
    /// once when two or more can be searched.
    fn offered(&self) -> Vec<ArtSource> {
        let mut sources = Vec::new();
        if self.web_first {
            sources.push(ArtSource::Web);
        }
        if self.searchable().len() >= 2 {
            sources.push(ArtSource::All);
        }
        if self.rom.is_some() {
            sources.push(ArtSource::LaunchBox);
        }
        if self.steam_on {
            sources.push(ArtSource::Steam);
        }
        sources.push(ArtSource::SteamGridDb);
        if self.igdb_on {
            sources.push(ArtSource::Igdb);
        }
        if self.vndb_on {
            sources.push(ArtSource::Vndb);
        }
        if !self.web_first {
            // Explicit on-demand web image search; never included in searchable() or All.
            sources.push(ArtSource::Web);
        }
        sources
    }

    pub fn kind(&self) -> ArtKind {
        self.kind
    }

    /// Focus the search field.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.focus_handle(cx).focus(window, cx);
    }

    /// Show `found` as if a search had found them (tests).
    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        self.set_phase(Phase::Images("Test".into(), found));
        self.cursor = None;
        cx.notify();
    }

    /// The picture the arrows reached (tests).
    #[cfg(test)]
    pub(crate) fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    /// Whether the cursor holds the keyboard (tests).
    #[cfg(test)]
    pub(crate) fn holds_keyboard(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The search field's focus (tests).
    #[cfg(test)]
    pub(crate) fn query_focus(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }

    /// The picker grid's focus (tests).
    #[cfg(test)]
    pub(crate) fn grid_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Where it searches, and whether it asks for a SteamGridDB key (tests).
    #[cfg(test)]
    pub(crate) fn source(&self) -> (ArtSource, bool) {
        (self.source, matches!(self.phase, Phase::NoKey))
    }

    /// The sources offered in left-to-right tab order (tests).
    #[cfg(test)]
    pub(crate) fn offered_sources(&self) -> Vec<ArtSource> {
        self.offered()
    }

    /// The captions of the pictures shown, and whether it offers to
    /// download LaunchBox's game list (tests).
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
        self.games.clear();
        self.steam_found.clear();
        self.igdb_found.clear();
        self.vndb_found.clear();
        self.launchbox_found.clear();
        // SteamGridDB needs its key, and so does "All sources" when it would
        // otherwise search one source.
        let needs_key = source == ArtSource::SteamGridDb
            || (source == ArtSource::All && self.searchable().len() < 2);
        if needs_key && self.key.is_none() {
            self.set_phase(Phase::NoKey);
            cx.notify();
        } else {
            self.set_phase(Phase::Idle);
            self.search(cx);
        }
    }

    /// The pictures shown, the source filter applied.
    fn shown_count(&self) -> usize {
        self.filtered_indices.len()
    }

    /// Pictures to a row in the area as last drawn.
    fn columns(&self, window: &Window) -> usize {
        let rem = f32::from(window.rem_size());
        let (w, _) = self.kind.thumb_rem();
        // A tile is its picture plus the button's padding (`p_1` a side) and
        // the cursor ring's border (2 px a side), with `gap_1` between tiles.
        let (tile, gap) = (rem * (w + 0.5) + 4.0, rem * 0.25);
        let width = f32::from(self.results_width.get());
        (((width + gap) / (tile + gap)).floor() as usize).max(1)
    }

    /// Move the cursor among the pictures: off the first row, back to the
    /// search field. Without pictures the key goes on (a controller moves
    /// to the next control).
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

    /// Use the picture the cursor is on, while the cursor holds the keyboard
    /// (Enter on a focused button stays that button's).
    ///
    /// When focus is in the search box (`InputEvent::PressEnter` already
    /// triggered the search) or on the picker grid without a selected picture,
    /// consume Enter instead of letting it bubble to the enclosing dialog's
    /// `Confirm` action.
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

    /// Go to the search field, where a controller's system keyboard opens.
    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = None;
        self.query.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// The shoulders: the previous or next source's pictures when several
    /// sources found some, else the previous or next source to search.
    fn cycle_source(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Phase::Images(_, found) = &self.phase {
            let counts = source_counts(found);
            if !counts.is_empty() {
                let mut filters: Vec<Option<ArtSource>> = vec![None];
                filters.extend(counts.iter().map(|(s, _)| Some(*s)));
                let next = cycle(&filters, &self.filter, forward);
                self.set_filter(next);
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
        let next_phase = if self.games.len() > 1 {
            Phase::Games
        } else {
            Phase::Idle
        };
        self.set_phase(next_phase);
        cx.notify();
    }

    /// Save a SteamGridDB API key pasted inline and immediately run a search.
    pub(super) fn save_sgdb_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving_key {
            return;
        }
        let raw = self.sgdb_key_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.saving_key = true;
        self.key_error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.set_steamgrid_api_key(Some(raw)).await });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving_key = false;
                match res {
                    Ok(()) => {
                        this.sgdb_key_input.update(cx, |input, cx| {
                            input.set_value(SharedString::default(), window, cx);
                        });
                        this.key = backend(cx).cached_steamgrid_api_key();
                        if this.key.is_some() {
                            this.set_phase(Phase::Idle);
                            if !this.query.read(cx).value().trim().is_empty() {
                                this.search(cx);
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        this.key_error = Some(format!("{e:#}").into());
                    }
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
    let width = super::dialog_width(window, 40.);
    let focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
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
