//! Playnite-style "Download metadata" engine shared by `Edit details` and
//! `Add game` (sideload & emulator): searches Libretro Thumbnails (keyless,
//! cached per system), LaunchBox (when its local index is ready), Steam
//! (keyless), IGDB (when enabled), and SteamGridDB (when an API key is
//! configured), then resolves metadata and artwork in parallel so the user can
//! preview and apply everything in one step. When no structured source matches,
//! an inline Web images fallback lets the user pick Cover, Banner, and Shortcut
//! icon directly inside the dialog.

mod preview;
mod search;
#[cfg(test)]
mod tests;
mod ui;
pub(crate) mod web_fallback;
mod web_ui;

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    Task, Window,
};
use irori_emulation::LaunchBoxStatus;
use irori_emulation::launchbox::LaunchBoxGame;
use irori_extras::igdb::IgdbGame;
use irori_extras::libretro_thumbs::ThumbMatch;
use irori_extras::web_images::WebImage;
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use super::sideload::rom_systems::{RomSystemItem, RomSystemSelect, rom_system_items};
use super::steamgrid::{ArtKind, ArtPicker};
use search::{SearchParams, resolve_candidate, search_candidates};
use web_fallback::{WebSlot, search_web_slot};

/// Canonical artwork slot order shared across `Edit details` and `MetadataFetcher`.
pub(crate) const ART_SLOTS: [ArtKind; 6] = [
    ArtKind::Cover,
    ArtKind::Square,
    ArtKind::Wide,
    ArtKind::Background,
    ArtKind::Logo,
    ArtKind::Icon,
];

/// Which parent dialog hosts this fetcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetcherMode {
    /// Store game (`Edit details`): 6 art slots + developer, publisher, genres.
    EditGame,
    /// Sideloaded or emulated game (`Add game` / `Edit app`): cover, background,
    /// icon + developer, release date, genres.
    Sideload,
}

impl FetcherMode {
    pub(crate) fn slot_indices(self) -> &'static [usize] {
        match self {
            Self::EditGame => &[0, 1, 2, 3, 4, 5],
            Self::Sideload => &[0, 3, 5],
        }
    }
}

/// Context passed from the parent dialog (`Edit details` or `Add game`).
#[derive(Debug, Clone, Default)]
pub struct ExistingMetadata {
    pub linked_steam_app: Option<u32>,
    /// Local `.exe` path (when known), used to extract the game's own icon automatically.
    pub exe_path: Option<PathBuf>,
    /// True when fetching metadata for an emulated console/retro game.
    pub emulated: bool,
    /// Selected emulated system id (for example `"gb"` or `"snes"`), when known.
    pub rom_system: Option<String>,
}

/// Payload emitted when the user clicks "Apply metadata".
#[derive(Debug, Clone, Default)]
pub struct FetchedMetadata {
    pub matched_name: String,
    pub title: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Option<Vec<String>>,
    pub release_date: Option<String>,
    pub steam_app_id: Option<u32>,
    pub igdb_id: Option<u64>,
    /// Emulated system selected inside the fetcher (synced back to `Add game`).
    pub rom_system: Option<String>,
    /// Selected artwork URLs in [`ART_SLOTS`] order.
    pub art: [Option<String>; 6],
}

/// Events emitted by [`MetadataFetcher`] to its host dialog.
#[derive(Debug, Clone)]
pub enum MetadataFetchEvent {
    Applied(Box<FetchedMetadata>),
    /// Open the full art picker directly on the Web tab for custom queries.
    SearchWeb(String),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchSource {
    All,
    Libretro,
    LaunchBox,
    Steam,
    Igdb,
    SteamGridDb,
}

#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub source: FetchSource,
    pub title: String,
    pub year: Option<u32>,
    pub subtitle: Option<String>,
    pub thumb_url: Option<String>,
    pub steam_app_id: Option<u32>,
    pub igdb_game: Option<IgdbGame>,
    pub sgdb_id: Option<u64>,
    pub libretro_match: Option<ThumbMatch>,
    pub launchbox_game: Option<LaunchBoxGame>,
    pub rom_system: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct FetchedArt {
    pub url: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ResolvedBundle {
    pub title: String,
    pub year: Option<u32>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub release_date: Option<String>,
    pub steam_app_id: Option<u32>,
    pub igdb_id: Option<u64>,
    pub rom_system: Option<String>,
    pub source_label: String,
    pub art: [Option<FetchedArt>; 6],
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FieldChecks {
    pub title: bool,
    pub developer: bool,
    pub publisher: bool,
    pub genres: bool,
    pub release_date: bool,
    pub link_steam: bool,
    pub link_igdb: bool,
}

pub(crate) enum FetcherStep {
    Search,
    Resolving(String),
    Preview(Box<ResolvedBundle>),
}

/// Inline Playnite-style metadata & artwork fetcher.
pub struct MetadataFetcher {
    pub(crate) mode: FetcherMode,
    pub(crate) existing: ExistingMetadata,
    pub(crate) search: Entity<InputState>,
    pub(crate) rom_system_select: Option<Entity<RomSystemSelect>>,
    pub(crate) source: FetchSource,
    pub(crate) has_sgdb: bool,
    pub(crate) has_igdb: bool,
    pub(crate) has_launchbox: bool,
    pub(crate) searching: bool,
    pub(crate) searched_once: bool,
    pub(crate) error: Option<String>,
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) step: FetcherStep,
    pub(crate) field_checks: FieldChecks,
    pub(crate) art_checks: [bool; 6],
    pub(crate) web_slot: WebSlot,
    pub(crate) web_results: [Option<Vec<WebImage>>; 3],
    pub(crate) web_selected: [Option<String>; 3],
    pub(crate) web_loading: bool,
    pub(crate) web_error: Option<String>,
    pub(crate) slot_picker: Option<(usize, Entity<ArtPicker>)>,
    pub(crate) slot_picker_sub: Option<Subscription>,
    pub(crate) images: Entity<irori_ui::art::LruImageCache>,
    pub(crate) focus: FocusHandle,
    _task: Option<Task<()>>,
    _web_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MetadataFetchEvent> for MetadataFetcher {}

impl Focusable for MetadataFetcher {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MetadataFetcher {
    pub fn new(
        mode: FetcherMode,
        initial_query: &str,
        existing: ExistingMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.meta_fetch.search_placeholder"))
                .default_value(initial_query.to_string())
        });
        let has_sgdb = backend(cx).cached_steamgrid_api_key().is_some();
        let has_igdb = models(cx).settings.read(cx).app.igdb;
        let has_launchbox = existing.emulated
            && crate::emulation_store(cx)
                .is_some_and(|s| s.launchbox_status() == LaunchBoxStatus::Ready);

        let rom_system_select = existing.emulated.then(|| {
            let initial_sys = existing.rom_system.clone();
            let select = cx
                .new(|cx| SelectState::new(rom_system_items(), None, window, cx).searchable(true));
            if let Some(sys_id) = initial_sys {
                select.update(cx, |s, cx| s.set_selected_value(&sys_id, window, cx));
            }
            select
        });

        let store = irori_ui::art::art_store(cx);
        let mut subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.run_search(window, cx);
                }
            }),
        ];
        if let Some(sys_select) = &rom_system_select {
            subscriptions.push(cx.subscribe_in(
                sys_select,
                window,
                |this, _, e: &SelectEvent<SearchableVec<RomSystemItem>>, window, cx| {
                    let SelectEvent::Confirm(_) = e;
                    if !this.query_text(cx).is_empty() {
                        this.run_search(window, cx);
                    } else {
                        cx.notify();
                    }
                },
            ));
        }

        let mut this = Self {
            mode,
            existing,
            search,
            rom_system_select,
            source: FetchSource::All,
            has_sgdb,
            has_igdb,
            has_launchbox,
            searching: false,
            searched_once: false,
            error: None,
            candidates: Vec::new(),
            step: FetcherStep::Search,
            field_checks: FieldChecks::default(),
            art_checks: [false; 6],
            web_slot: WebSlot::Cover,
            web_results: Default::default(),
            web_selected: Default::default(),
            web_loading: false,
            web_error: None,
            slot_picker: None,
            slot_picker_sub: None,
            images: irori_ui::art::LruImageCache::new(32, cx),
            focus: cx.focus_handle(),
            _task: None,
            _web_task: None,
            _subscriptions: subscriptions,
        };
        if !initial_query.trim().is_empty() {
            this.run_search(window, cx);
        }
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.search.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn query_text(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_string()
    }

    pub(crate) fn selected_rom_system(&self, cx: &App) -> Option<String> {
        self.rom_system_select
            .as_ref()
            .and_then(|s| s.read(cx).selected_value().cloned())
            .or_else(|| self.existing.rom_system.clone())
    }

    pub(crate) fn selected_system_name(&self, cx: &App) -> Option<String> {
        self.selected_rom_system(cx)
            .and_then(|id| irori_engines::systems::get(&id))
            .map(|sys| sys.name.clone())
    }

    pub(crate) fn available_sources(&self) -> Vec<FetchSource> {
        search::available_sources_for(
            self.existing.emulated,
            self.has_launchbox,
            self.has_sgdb,
            self.has_igdb,
        )
    }

    pub(crate) fn set_source(
        &mut self,
        source: FetchSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.source == source {
            return;
        }
        self.source = source;
        self.step = FetcherStep::Search;
        self.run_search(window, cx);
    }

    fn reset_web_fallback(&mut self) {
        self.web_results = Default::default();
        self.web_selected = Default::default();
        self.web_loading = false;
        self.web_error = None;
        self._web_task = None;
    }

    pub(crate) fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query_text(cx);
        self.reset_web_fallback();
        if query.is_empty() {
            self.candidates.clear();
            self.error = None;
            self.searching = false;
            self.searched_once = false;
            cx.notify();
            return;
        }
        self.searching = true;
        self.error = None;
        self.step = FetcherStep::Search;
        cx.notify();

        let params = SearchParams {
            backend: backend(cx),
            emulation_store: crate::emulation_store(cx),
            query,
            source: self.source,
            language: irori_ui::i18n::language(),
            sgdb_key: backend(cx).cached_steamgrid_api_key(),
            igdb_on: self.has_igdb,
            emulated: self.existing.emulated,
            rom_system: self.selected_rom_system(cx),
            has_launchbox: self.has_launchbox,
            linked_app: self.existing.linked_steam_app,
        };

        let task = irori_ui::run(cx, async move { search_candidates(params).await });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.searching = false;
                this.searched_once = true;
                match result {
                    Ok(list) => {
                        let empty = list.is_empty();
                        this.candidates = list;
                        this.error = None;
                        if empty && !cfg!(test) {
                            this.load_web_slot(this.web_slot, window, cx);
                        }
                    }
                    Err(e) => {
                        this.candidates.clear();
                        this.error = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn set_web_slot(
        &mut self,
        slot: WebSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.web_slot = slot;
        self.web_error = None;
        if self.web_results[slot.index()].is_none() && !cfg!(test) {
            self.load_web_slot(slot, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn load_web_slot(
        &mut self,
        slot: WebSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.query_text(cx);
        if query.is_empty() {
            return;
        }
        let system_name = self.selected_system_name(cx);
        self.web_loading = true;
        self.web_error = None;
        cx.notify();

        let task = irori_ui::run(cx, async move {
            search_web_slot(&query, system_name.as_deref(), slot).await
        });
        self._web_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.web_slot == slot {
                    this.web_loading = false;
                }
                match result {
                    Ok(images) => {
                        this.web_results[slot.index()] = Some(images);
                        if this.web_slot == slot {
                            this.web_error = None;
                        }
                    }
                    Err(e) => {
                        if this.web_slot == slot {
                            this.web_error = Some(format!("{e:#}"));
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn toggle_web_pick(&mut self, slot: WebSlot, url: String, cx: &mut Context<Self>) {
        let entry = &mut self.web_selected[slot.index()];
        if entry.as_deref() == Some(url.as_str()) {
            *entry = None;
        } else {
            *entry = Some(url);
        }
        cx.notify();
    }

    pub(crate) fn web_selected_count(&self) -> usize {
        self.web_selected.iter().filter(|u| u.is_some()).count()
    }

    pub(crate) fn apply_web_selected(&mut self, cx: &mut Context<Self>) {
        if self.web_selected_count() == 0 {
            return;
        }
        let mut art: [Option<String>; 6] = Default::default();
        for slot in WebSlot::ALL {
            if let Some(url) = self.web_selected[slot.index()].clone() {
                art[slot.art_slot_index()] = Some(url);
            }
        }
        let payload = FetchedMetadata {
            matched_name: self.query_text(cx),
            rom_system: self.selected_rom_system(cx),
            art,
            ..Default::default()
        };
        cx.emit(MetadataFetchEvent::Applied(Box::new(payload)));
    }

    pub(crate) fn pick_candidate(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(candidate) = self.candidates.get(index).cloned() else {
            return;
        };
        let label = candidate.title.clone();
        self.step = FetcherStep::Resolving(label);
        self.error = None;
        cx.notify();

        let b = backend(cx);
        let language = irori_ui::i18n::language();
        let sgdb_key = b.cached_steamgrid_api_key();
        let exe_path = self.existing.exe_path.clone();
        let task = irori_ui::run(cx, async move {
            let mut bundle = resolve_candidate(b, candidate, language, sgdb_key).await?;
            if bundle.art[5].is_none()
                && let Some(exe) = exe_path
                    .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
                && let Ok(png) = irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
            {
                bundle.art[5] = Some(FetchedArt {
                    url: png.to_string_lossy().into_owned(),
                    source: ".exe",
                });
            }
            Ok(bundle)
        });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| match result {
                Ok(bundle) => {
                    this.init_checks(&bundle);
                    this.step = FetcherStep::Preview(Box::new(bundle));
                    cx.notify();
                }
                Err(e) => {
                    this.step = FetcherStep::Search;
                    this.error = Some(format!("{e:#}"));
                    cx.notify();
                }
            });
        }));
    }

    fn init_checks(&mut self, b: &ResolvedBundle) {
        self.field_checks = FieldChecks {
            title: !b.title.is_empty(),
            developer: b.developer.is_some(),
            publisher: self.mode == FetcherMode::EditGame && b.publisher.is_some(),
            genres: !b.genres.is_empty(),
            release_date: self.mode == FetcherMode::Sideload && b.release_date.is_some(),
            link_steam: b.steam_app_id.is_some(),
            link_igdb: b.igdb_id.is_some(),
        };
        self.art_checks = [false; 6];
        for &ix in self.mode.slot_indices() {
            self.art_checks[ix] = b.art[ix].is_some();
        }
    }

    pub(crate) fn selected_count(&self, b: &ResolvedBundle) -> usize {
        let f = &self.field_checks;
        let mut n = 0usize;
        if f.title && !b.title.is_empty() {
            n += 1;
        }
        if f.developer && b.developer.is_some() {
            n += 1;
        }
        if f.publisher && self.mode == FetcherMode::EditGame && b.publisher.is_some() {
            n += 1;
        }
        if f.genres && !b.genres.is_empty() {
            n += 1;
        }
        if f.release_date && self.mode == FetcherMode::Sideload && b.release_date.is_some() {
            n += 1;
        }
        if f.link_steam && b.steam_app_id.is_some() {
            n += 1;
        }
        if f.link_igdb && b.igdb_id.is_some() {
            n += 1;
        }
        for &ix in self.mode.slot_indices() {
            if self.art_checks[ix] && b.art[ix].is_some() {
                n += 1;
            }
        }
        n
    }

    pub(crate) fn apply_selected(&mut self, cx: &mut Context<Self>) {
        let FetcherStep::Preview(b) = &self.step else {
            return;
        };
        let f = self.field_checks;
        let mut art: [Option<String>; 6] = Default::default();
        for &ix in self.mode.slot_indices() {
            if self.art_checks[ix]
                && let Some(item) = &b.art[ix]
            {
                art[ix] = Some(item.url.clone());
            }
        }
        let payload = FetchedMetadata {
            matched_name: b.title.clone(),
            title: (f.title && !b.title.is_empty()).then(|| b.title.clone()),
            developer: f.developer.then(|| b.developer.clone()).flatten(),
            publisher: (f.publisher && self.mode == FetcherMode::EditGame)
                .then(|| b.publisher.clone())
                .flatten(),
            genres: (f.genres && !b.genres.is_empty()).then(|| b.genres.clone()),
            release_date: (f.release_date && self.mode == FetcherMode::Sideload)
                .then(|| b.release_date.clone())
                .flatten(),
            steam_app_id: f.link_steam.then_some(b.steam_app_id).flatten(),
            igdb_id: f.link_igdb.then_some(b.igdb_id).flatten(),
            rom_system: b
                .rom_system
                .clone()
                .or_else(|| self.selected_rom_system(cx)),
            art,
        };
        cx.emit(MetadataFetchEvent::Applied(Box::new(payload)));
    }
}
